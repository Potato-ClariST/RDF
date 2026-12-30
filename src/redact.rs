//! Both modes build a fresh document from redacted display pixels. The
//! selective mode may reconstruct independently verified visible content.
//! Neither mode imports PDF objects or streams from the source file.
use anyhow::{Result, ensure};
use eframe::egui::{Pos2, Rect, Vec2, vec2};
use lopdf::{Document, Object, Stream, dictionary};
use pdfium_render::prelude::{PdfDocument, PdfPage, PdfPageObjectsCommon, PdfRenderConfig, Pdfium};

use crate::job::Job;

pub(crate) mod selective;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) enum Mode {
    #[default]
    Image,
    Selective,
}

#[derive(Clone, Copy, Debug)]
pub struct Mark {
    pub page: i32,
    pub bounds: Rect,
}

fn pixel_rect(bounds: Rect, size: Vec2, pad: f32) -> Rect {
    // Round outwards and cover one extra pixel on each edge for antialiasing.
    let min = (bounds.min.to_vec2() * size - Vec2::splat(pad))
        .floor()
        .max(Vec2::ZERO);
    let max = (bounds.max.to_vec2() * size + Vec2::splat(pad))
        .ceil()
        .min(size);
    Rect::from_min_max(min.to_pos2(), max.to_pos2())
}

fn blacken(pixels: &mut image::RgbImage, bounds: Rect) {
    let size = vec2(pixels.width() as f32, pixels.height() as f32);
    let Rect { min, max } = pixel_rect(bounds, size, 1.);
    let stride = pixels.width() as usize * 3;
    for y in min.y as usize..max.y as usize {
        let left = y * stride + min.x as usize * 3;
        let right = y * stride + max.x as usize * 3;
        pixels.as_mut()[left..right].fill(0);
    }
}

fn validate(source: &PdfDocument<'_>, marks: &[Mark]) -> Result<()> {
    let pages = source.pages();
    let unit = Rect::from_min_size(Pos2::ZERO, Vec2::splat(1.0));
    ensure!(!marks.is_empty(), "請先框選需要遮蔽的內容");
    for mark in marks {
        ensure!(
            pages.as_range().contains(&mark.page)
                && mark.bounds.is_finite()
                && mark.bounds.is_positive()
                && unit.contains_rect(mark.bounds),
            "遮蔽範圍超出頁面"
        );
    }
    Ok(())
}

fn render(page: &PdfPage<'_>) -> Result<(Vec2, image::RgbImage)> {
    let size = vec2(page.width().value, page.height().value);
    ensure!(size.is_finite() && size.min_elem() > 0., "頁面尺寸無效");
    let pixels = size * (3.0_f32.min(4200.0 / size.max_elem()));
    ensure!(pixels.min_elem() >= 1.0, "頁面比例不支援影像輸出");
    let image = page
        .render_with_config(
            &PdfRenderConfig::new()
                .set_target_size(pixels.x.round() as i32, pixels.y.round() as i32)
                .render_annotations(true)
                .render_form_data(true),
        )?
        .as_image()?
        .into_rgb8();
    Ok((size, image))
}

fn raster(image: image::RgbImage) -> Result<Stream> {
    let mut raster = Stream::new(
        dictionary! {
            "Type"=>"XObject","Subtype"=>"Image",
            "Width"=>i64::from(image.width()),"Height"=>i64::from(image.height()),
            "ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8,
        },
        image.into_raw(),
    );
    raster.compress()?;
    Ok(raster)
}

pub fn export(
    engine: &Pdfium,
    source: &PdfDocument<'_>,
    marks: &[Mark],
    job: &Job,
) -> Result<Vec<u8>> {
    validate(source, marks)?;
    let pages = source.pages();
    let mut clean = Document::with_version("1.7");
    let tree = clean.new_object_id();
    let mut kids = Vec::new();
    let mut total = 0usize;
    for index in pages.as_range() {
        job.start_page(index)?;
        let page = pages.get(index)?;
        let (size, mut rgb) = render(&page)?;
        for mark in marks.iter().filter(|mark| mark.page == index) {
            job.check()?;
            blacken(&mut rgb, mark.bounds);
        }
        job.check()?;
        let raster = raster(rgb)?;
        total = total.saturating_add(raster.content.len());
        ensure!(
            total <= 512 * 1024 * 1024,
            "輸出超過 512 MiB，請先分割文件後重試"
        );
        let image = clean.add_object(raster);
        let content = format!(
            "q\n{:.5} 0 0 {:.5} 0 0 cm\n/PageImage Do\nQ\n",
            size.x, size.y
        );
        let contents = clean.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        let id = clean.add_object(dictionary! {
            "Type" => "Page", "Parent" => tree,
            "MediaBox" => vec![0.into(), 0.into(), size.x.into(), size.y.into()],
            "Resources" => dictionary! { "XObject" => dictionary! { "PageImage" => image } },
            "Contents" => contents,
        });
        kids.push(Object::Reference(id));
    }
    clean.objects.insert(
        tree,
        dictionary! {
            "Type"=>"Pages", "Count"=>pages.len(), "Kids"=>kids,
        }
        .into(),
    );
    let catalog = clean.add_object(dictionary! { "Type"=>"Catalog", "Pages"=>tree });
    clean.trailer.set("Root", catalog);
    let mut data = Vec::new();
    clean.save_to(&mut data)?;
    drop(clean);
    job.check()?;
    let check = engine.load_pdf_from_byte_slice(&data, None)?;
    ensure!(check.pages().len() == pages.len(), "遮蔽副本頁數不符");
    for index in pages.as_range() {
        job.check()?;
        let page = check.pages().get(index)?;
        ensure!(
            page.text()?.is_empty()
                && page.annotations().is_empty()
                && page.objects().len() == 1
                && page.objects().get(0)?.as_image_object().is_some(),
            "未能確認遮蔽結果，未輸出副本"
        );
    }
    drop(check);
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    #[test]
    fn covers_partial_pixels_and_clamps_page_boundaries() {
        let mut raster = image::RgbImage::from_pixel(100, 100, image::Rgb([250, 200, 50]));
        blacken(
            &mut raster,
            Rect::from_min_max(pos2(0.123, 0.0), pos2(1.0, 0.546)),
        );
        assert_eq!(raster.get_pixel(11, 55).0, [0; 3]);
        assert_eq!(raster.get_pixel(99, 0).0, [0; 3]);
        assert_eq!(raster.get_pixel(10, 54).0, [250, 200, 50]);
        assert_eq!(raster.get_pixel(12, 56).0, [250, 200, 50]);
    }
}
