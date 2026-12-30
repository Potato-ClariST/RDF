//! Render the visible image or snapshot directly from the PDF. A bitmap is
//! allocated only for the requested rectangle, independent of viewer zoom.
use super::*;
use crate::{job::Job, page_text::Picture};
use eframe::egui::Color32;

const MAX_EDGE: i32 = 4096;
const SNAPSHOT_SCALE: f32 = 300. / 72.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ImageSource {
    Picture(Picture),
    Snapshot(Rect),
}

impl ImageSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Picture(_) => "圖片",
            Self::Snapshot(_) => "快照",
        }
    }

    pub(super) fn render(
        self,
        engine: &Pdfium,
        pdf: &PdfDocument<'_>,
        index: i32,
        job: &Job,
    ) -> Result<ColorImage> {
        match self {
            Self::Snapshot(area) => {
                render_area(&pdf.pages().get(index)?, area, SNAPSHOT_SCALE, true)
            }
            Self::Picture(picture) => {
                ensure!(
                    (0..pdf.pages().len()).contains(&index),
                    "找不到圖片所在的頁面"
                );
                // Change visibility only in a disposable copy. This keeps the original
                // page untouched, including any clipping paths, masks and rotations.
                let mut isolated = engine.create_new_pdf()?;
                isolated
                    .pages_mut()
                    .copy_page_from_document(pdf, index, 0)?;
                let mut page = isolated.pages().get(0)?;
                page.set_content_regeneration_strategy(PdfPageContentRegenerationStrategy::Manual);
                let item = page.objects().get(picture.index)?;
                let image = item.as_image_object().context("找不到圖片，請重新選取")?;
                let bounds =
                    viewport_bounds(&page, item.bounds()?.to_rect())?.intersect(unit_page());
                ensure!(
                    item.is_active()? && bounds == picture.bounds,
                    "圖片已變更，請重新選取"
                );
                let m = item.matrix()?;
                let scale = (image.width()? as f32 / m.a().hypot(m.b()))
                    .max(image.height()? as f32 / m.c().hypot(m.d()));
                for (i, mut other) in page.objects().iter().enumerate() {
                    if i != picture.index {
                        job.check()?;
                        other.set_inactive()?;
                    }
                }
                render_area(&page, bounds, scale, false)
            }
        }
    }
}

fn unit_page() -> Rect {
    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.))
}

// Limit the output to 64 MiB, and keep PDFium's virtual viewport dimensions
// bounded even for a tiny selection on a very large engineering drawing.
fn layout(size: Vec2, area: Rect, scale: f32) -> Result<([i32; 2], [i32; 2], [i32; 2])> {
    ensure!(
        area.is_finite() && area.is_positive() && unit_page().contains_rect(area),
        "選取範圍超出頁面"
    );
    ensure!(
        size.is_finite() && size.min_elem() > 0. && scale.is_finite() && scale > 0.,
        "無法讀取圖片尺寸"
    );
    let scale = scale
        .min(MAX_EDGE as f32 / (size * area.size()).max_elem())
        .min(1_000_000. / size.max_elem());
    let target = (size * scale).round();
    let origin = (target * area.min.to_vec2()).round();
    let extent = (target * area.max.to_vec2()).round() - origin;
    ensure!(extent.min_elem() >= 1., "範圍太小，請重新框選");
    let pair = |v: Vec2| [v.x as i32, v.y as i32];
    Ok((
        pair(target),
        pair(origin),
        pair(extent.min(Vec2::splat(MAX_EDGE as f32))),
    ))
}

fn render_area(page: &PdfPage<'_>, area: Rect, scale: f32, snapshot: bool) -> Result<ColorImage> {
    let points = vec2(page.width().value, page.height().value);
    let ([w, h], [x, y], [width, height]) = layout(points, area, scale)?;
    let background = if snapshot {
        Color32::WHITE
    } else {
        Color32::TRANSPARENT
    };
    let mut output = ColorImage::filled([width as usize, height as usize], background);
    {
        let mut bitmap =
            PdfBitmap::from_bytes(width, height, PdfBitmapFormat::BGRA, output.as_raw_mut())?;
        page.render_into_bitmap_with_config(
            &mut bitmap,
            &PdfRenderConfig::new()
                .set_target_size(w, h)
                .set_origin(-x, -y)
                .set_format(PdfBitmapFormat::BGRA)
                .set_reverse_byte_order(true)
                .clear_before_rendering(false)
                .render_annotations(snapshot),
        )?;
    }
    if !snapshot {
        ensure!(
            output.pixels.iter().any(|p| p.a() != 0),
            "此圖片沒有可見內容，請改用框選快照"
        );
        for pixel in &mut output.pixels {
            if pixel.a() != 255 {
                let [r, g, b, a] = pixel.to_array();
                *pixel = Color32::from_rgba_unmultiplied(r, g, b, a);
            }
        }
    }
    Ok(output)
}

#[cfg(test)]
#[test]
fn image_copy_bounds_are_limited_before_allocation() {
    let (_, _, [w, h]) = layout(vec2(100_000., 50_000.), unit_page(), SNAPSHOT_SCALE).unwrap();
    assert_eq!((w, h), (4096, 2048));
    for area in [
        Rect::NOTHING,
        unit_page().expand(0.01),
        Rect::from_min_size(Pos2::ZERO, Vec2::ZERO),
    ] {
        assert!(layout(vec2(600., 800.), area, SNAPSHOT_SCALE).is_err());
    }
    assert!(layout(Vec2::splat(f32::NAN), unit_page(), SNAPSHOT_SCALE).is_err());
}

#[cfg(test)]
pub(super) fn verify(engine: &Engine) -> Result<()> {
    use lopdf::{Stream, dictionary};
    // Left 24 points of the image are hidden by CropBox. The black square on
    // top belongs only to the snapshot. Red and blue indicate page orientation.
    for rotation in [0, 90, 180, 270] {
        let mut file = lopdf::Document::with_version("1.7");
        let pages = file.new_object_id();
        let original = image::RgbImage::from_fn(288, 144, |x, y| {
            image::Rgb(if x < 48 {
                [255u8, 255, 0]
            } else if y < 72 {
                [255, 0, 0]
            } else {
                [0, 0, 255]
            })
        });
        let visible = image::imageops::crop_imm(&original, 48, 0, 240, 144).to_image();
        let rotate = |image: &image::RgbImage| match rotation {
            90 => image::imageops::rotate90(image),
            180 => image::imageops::rotate180(image),
            270 => image::imageops::rotate270(image),
            _ => image.clone(),
        };
        let expected_picture = rotate(&visible);
        let pixels = original.into_raw();
        let image = file.add_object(Stream::new(
            dictionary! {
                "Type"=>"XObject","Subtype"=>"Image","Width"=>288,"Height"=>144,
                "ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8,
            },
            pixels,
        ));
        let contents = file.add_object(Stream::new(
            dictionary! {},
            b"q 144 0 0 72 48 60 cm /Photo Do Q 0 g 108 84 48 24 re f".to_vec(),
        ));
        let page = file.add_object(dictionary!{
            "Type"=>"Page","Parent"=>pages,"MediaBox"=>vec![0.into(),0.into(),240.into(),192.into()],
            "CropBox"=>vec![72.into(),48.into(),192.into(),144.into()],"Rotate"=>rotation,
            "Contents"=>contents,"Resources"=>dictionary!{"XObject"=>dictionary!{"Photo"=>image}},
        });
        file.objects.insert(
            pages,
            dictionary! {"Type"=>"Pages","Kids"=>vec![page.into()],"Count"=>1}.into(),
        );
        let root = file.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
        file.trailer.set("Root", root);
        let mut bytes = Vec::new();
        file.save_to(&mut bytes)?;
        if let Some(path) = std::env::var_os("RDF_PICTURE_FIXTURES") {
            let path = std::path::PathBuf::from(path);
            std::fs::create_dir_all(&path)?;
            std::fs::write(path.join(format!("photo-{rotation}.pdf")), &bytes)?;
            expected_picture.save(path.join(format!("expected-photo-{rotation}.png")))?;
            let snapshot = image::RgbImage::from_fn(250, 200, |x, y| {
                image::Rgb(if (25..225).contains(&x) && (50..150).contains(&y) {
                    [0u8, 0, 0]
                } else if y < 100 {
                    [255, 0, 0]
                } else {
                    [0, 0, 255]
                })
            });
            rotate(&snapshot).save(path.join(format!("expected-snapshot-{rotation}.png")))?;
        }
        let mut doc = Document::new(engine.load_pdf_from_byte_vec(bytes, None)?, None);
        let picture = text_layer(&doc.pdf, 0)?.pictures[0];
        let image = ImageSource::Picture(picture);
        let snapshot =
            ImageSource::Snapshot(Rect::from_min_max(pos2(0.25, 0.25), pos2(0.75, 0.75)));
        let key = Render {
            page: 0,
            width: 480,
        };
        let before = draw(&doc.pdf, key)?;
        doc.access.edit = false;
        doc.access.fill = false;
        for source in [image, snapshot] {
            let request = || Request::CopyImage(0, source, Job::default());
            doc.access.copy = false;
            assert!(doc.handle(engine, request()).is_err());
            doc.access.copy = true;
            let cancelled = Job::default();
            cancelled.cancel();
            assert!(
                doc.handle(engine, Request::CopyImage(0, source, cancelled))
                    .is_err()
            );
            let Event::CopiedImage(kind, output) = doc.handle(engine, request())? else {
                panic!("missing image")
            };
            assert_eq!(kind, source);
            let [w, h] = output.size;
            let mut expected = if source == image {
                [240, 144]
            } else {
                [250, 200]
            };
            if rotation % 180 != 0 {
                expected.reverse();
            }
            assert_eq!(output.size, expected, "rotation {rotation}, {kind:?}");
            if source == image {
                let mismatches = output
                    .pixels
                    .iter()
                    .zip(expected_picture.pixels())
                    .filter(|(actual, expected)| {
                        actual.to_array()[..3] != expected.0 || actual.a() != 255
                    })
                    .count();
                assert_eq!(mismatches, 0, "native pixel fidelity at {rotation} degrees");
            } else {
                assert_eq!(output[(w / 2, h / 2)], Color32::BLACK);
            }
            let corner = output[(w / 8, h / 8)];
            assert_eq!(
                corner,
                if matches!(rotation, 0 | 270) {
                    Color32::RED
                } else {
                    Color32::BLUE
                },
                "rotation {rotation}, {kind:?}"
            );
        }
        let after = draw(&doc.pdf, key)?;
        assert_eq!(before.pixels, after.pixels);
    }
    Ok(())
}
