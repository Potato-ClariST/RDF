use super::*;
use crate::job::Job;
use lopdf::{Stream, dictionary};

#[test]
fn overlapping_photos_and_full_page_scans_keep_original_pixels() {
    let mut image = ColorImage::filled([20, 10], Color32::WHITE);
    image[(1, 1)] = Color32::BLACK;
    image[(2, 1)] = Color32::from_rgb(0, 30, 255);
    image[(18, 1)] = Color32::RED;
    let photos = [
        Rect::from_min_max(pos2(0., 0.2), pos2(0.5, 0.8)),
        Rect::from_min_max(pos2(0.3, 0.4), pos2(1., 0.9)),
    ];
    for colors in [PaperColors::Dark, PaperColors::HighContrast] {
        let mut out = image.clone();
        recolor(
            &mut out,
            colors,
            &[Rect::from_min_max(Pos2::ZERO, pos2(1., 1.))],
        );
        assert_eq!(out, image);
        recolor(&mut out, colors, &photos);
        assert_eq!(out[(1, 1)], colors.ink());
        assert_eq!(out[(0, 0)], colors.paper());
        assert!(out[(2, 1)].b() > out[(2, 1)].r());
        assert!(out[(18, 1)].r() > out[(18, 1)].b());
        for y in 2..10 {
            for x in 0..20 {
                let protected = (x < 10 && y < 8) || (x >= 6 && (4..9).contains(&y));
                assert_eq!(
                    out[(x, y)],
                    if protected {
                        Color32::WHITE
                    } else {
                        colors.paper()
                    }
                );
            }
        }
        assert!(
            colors
                .ramp()
                .windows(2)
                .all(|pair| pair[0].r() >= pair[1].r())
        );
    }
}

// A cropped image and the same picture in two nested forms on a rotated
// page. Colored pixels belong to the photos, neutral pixels to the page.
fn sample(rotation: i32) -> Result<Vec<u8>> {
    let mut pdf = lopdf::Document::with_version("1.7");
    let pages = pdf.new_object_id();
    let photo = image::RgbImage::from_fn(492, 280, |x, y| {
        let (u, v) = (x as f32 / 492., y as f32 / 280.);
        let color = if v > 0.84 + 0.06 * (u * 9.).sin() {
            [13, 53, 60]
        } else if v > 0.72 + 0.09 * (u * 6.1 + 2.).sin() {
            [19, 102, 109]
        } else if v > 0.61 + 0.08 * (u * 8.4).sin() {
            [76, 156, 159]
        } else if (u - 0.68).powi(2) + ((v - 0.4) * 0.57).powi(2) < 0.086_f32.powi(2) {
            [255, 173, 88]
        } else {
            [
                157 + (v * 120.) as u8,
                211 + (v * 28.) as u8,
                227 - (v * 21.) as u8,
            ]
        };
        image::Rgb(color)
    });
    let image = pdf.add_object(Stream::new(
        dictionary! {
            "Type"=>"XObject","Subtype"=>"Image","Width"=>492,"Height"=>280,
            "ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8,
        },
        photo.into_raw(),
    ));
    let form = |target, content: &[u8]| {
        Stream::new(
            dictionary! {
                "Type"=>"XObject","Subtype"=>"Form","BBox"=>vec![0.into(),0.into(),110.into(),90.into()],
                "Resources"=>dictionary!{"XObject"=>dictionary!{"Target"=>target}},
            },
            content.to_vec(),
        )
    };
    let inner = pdf.add_object(form(image, b"q 96 0 0 70 2 6 cm /Target Do Q"));
    let outer = pdf.add_object(form(inner, b"q 1 0 0 1 2 0 cm /Target Do Q"));
    let font =
        pdf.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"});
    let bold = pdf
        .add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica-Bold"});
    let contents=pdf.add_object(Stream::new(dictionary!{},b"
        0 g BT /Bold 9 Tf 44 340 Td (FIELD NOTES    /    01) Tj ET
        0.3 g BT /Sans 9 Tf 355 340 Td (VISUAL REFERENCE) Tj ET
        0.5 g 44 327 408 0.6 re f
        0 g BT /Bold 29 Tf 44 284 Td (Light over the inlet) Tj ET
        0.28 g BT /Sans 12 Tf 44 259 Td (The same photograph is cropped on the left and nested on the right.) Tj ET
        q 246 0 0 140 14 96 cm /Photo Do Q
        q 2 0 0 2 270 84 cm /Inset Do Q
        0 g BT /Bold 11 Tf 44 70 Td (A   /   Cropped image) Tj ET
        0 g BT /Bold 11 Tf 280 70 Td (B   /   Nested image) Tj ET
        0.36 g BT /Sans 10 Tf 44 46 Td (Compare paper colors, then copy a snapshot to check the original.) Tj ET
    ".to_vec()));
    let page = pdf.add_object(dictionary! {
        "Type"=>"Page","Parent"=>pages,"MediaBox"=>vec![0.into(),0.into(),500.into(),390.into()],
        "CropBox"=>vec![20.into(),20.into(),480.into(),370.into()],"Rotate"=>rotation,
        "Contents"=>contents,"Resources"=>dictionary!{
            "Font"=>dictionary!{"Sans"=>font,"Bold"=>bold},
            "XObject"=>dictionary!{"Photo"=>image,"Inset"=>outer}
        },
    });
    pdf.objects.insert(
        pages,
        dictionary! {"Type"=>"Pages","Kids"=>vec![page.into()],"Count"=>1}.into(),
    );
    let root = pdf.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    pdf.trailer.set("Root", root);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes)?;
    Ok(bytes)
}

pub(in crate::pdf) fn verify(engine: &Engine) -> Result<()> {
    for rotation in [0, 90, 180, 270] {
        let bytes = sample(rotation)?;
        let mut doc = Document::new(engine.load_pdf_from_byte_vec(bytes.clone(), None)?, None);
        let key = Render {
            page: 0,
            width: if rotation % 180 == 0 { 920 } else { 700 },
        };
        // A fit-to-window image often spans a fractional number of pixels.
        // Check every coloured sample, including both edges, at uneven sizes.
        for width in [333, 877, 1492] {
            let key = Render { page: 0, width };
            let raw = super::super::draw(&doc.pdf, key)?;
            let night = draw(&doc.pdf, key, PaperColors::Dark)?;
            let mut changed = 0;
            for (source, shown) in raw.pixels.iter().zip(&night.pixels) {
                if source.r() != source.g() || source.r() != source.b() {
                    changed += usize::from(source != shown);
                }
            }
            assert_eq!(changed, 0, "{rotation} degrees, width {width}");
        }
        let before = super::super::draw(&doc.pdf, key)?;
        let snapshot = ImageSource::Snapshot(Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)));
        let copied = snapshot.render(engine, &doc.pdf, 0, &Job::default())?;
        for (paper, name) in [
            (PaperColors::Original, "original"),
            (PaperColors::Dark, "dark"),
            (PaperColors::HighContrast, "contrast"),
        ] {
            let Event::ViewDrawn(_, actual, Ok(view)) =
                doc.handle(engine, Request::DrawView(key, paper))?
            else {
                panic!("missing view")
            };
            assert_eq!(actual, paper);
            assert_eq!(view.size, before.size);
            let mut photos = 0;
            let mut ink = 0;
            for (i, (source, shown)) in before.pixels.iter().zip(&view.pixels).enumerate() {
                if source.r() != source.g() || source.r() != source.b() {
                    photos += 1;
                    assert_eq!(
                        source,
                        shown,
                        "image at {rotation} degrees, pixel {},{}",
                        i % view.size[0],
                        i / view.size[0]
                    );
                } else if *source == Color32::BLACK {
                    ink += 1;
                    assert_eq!(*shown, paper.ink());
                } else if *source == Color32::WHITE {
                    assert_eq!(
                        *shown,
                        paper.paper(),
                        "paper at {rotation} degrees, pixel {},{}",
                        i % view.size[0],
                        i / view.size[0]
                    );
                }
            }
            assert!(photos > 230_000 && ink > 2000);
            assert_eq!(
                copied,
                snapshot.render(engine, &doc.pdf, 0, &Job::default())?
            );
            assert_eq!(before, super::super::draw(&doc.pdf, key)?);
            if let Some(path) = std::env::var_os("RDF_DISPLAY_FIXTURES") {
                let path = PathBuf::from(path);
                std::fs::create_dir_all(&path)?;
                if paper == PaperColors::Original {
                    std::fs::write(path.join(format!("paper-{rotation}.pdf")), &bytes)?;
                }
                image::save_buffer(
                    path.join(format!("paper-{rotation}-{name}.png")),
                    view.as_raw(),
                    view.size[0] as u32,
                    view.size[1] as u32,
                    image::ColorType::Rgba8,
                )?;
            }
        }
    }
    Ok(())
}
