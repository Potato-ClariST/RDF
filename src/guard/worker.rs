//! Child-only code. No ordinary RDF startup, profile, settings, JavaScript,
//! save, search, shell, URL, printer, UI or document path handling.
use super::{
    platform,
    protocol::{self, EDGE, PIXELS, Raster, View},
};
use anyhow::{Context, Result, ensure};
use eframe::egui::{Color32, ColorImage, Vec2, vec2};
use pdfium_render::prelude::*;

pub(super) fn run() -> Result<()> {
    let (mut input, mut output) = platform::child_pipes().context("boundary")?;
    let library = std::env::current_exe()
        .context("path")?
        .with_file_name("pdfium.dll");
    let engine = Pdfium::new(Pdfium::bind_to_library(library).context("library")?);
    // No document bytes arrive before independent verification and READY.
    let bytes = protocol::receive_document(&mut input, &mut output)?;
    let result = (|| -> Result<()> {
        let pdf = engine.load_pdf_from_byte_slice(&bytes, None)?;
        ensure!(
            pdf.permissions().security_handler_revision()?
                == PdfSecurityHandlerRevision::Unprotected,
            "protected PDF"
        );
        let count = u32::try_from(pdf.pages().len())?;
        protocol::serve(&mut input, &mut output, count, |view| render(&pdf, view))
    })();
    if result.is_err() {
        protocol::fail(&mut output);
    }
    result
}

fn dimensions(size: Vec2, view: View) -> Result<[usize; 2]> {
    ensure!(
        size.is_finite() && size.min_elem() >= 0.1 && size.max_elem() <= 200_000.,
        "invalid page"
    );
    let scale = if view.zoom == 0 {
        (vec2(view.width as f32, view.height as f32) / size).min_elem()
    } else {
        view.zoom as f32 / 100. * (96. / 72.)
    };
    let scale = scale
        .min(EDGE as f32 / size.max_elem())
        .min((PIXELS as f32 / (size.x * size.y)).sqrt());
    let pixels = (size * scale).floor().max(Vec2::splat(1.));
    let (w, h) = (pixels.x as u32, pixels.y as u32);
    ensure!(w <= EDGE && h <= EDGE && w * h <= PIXELS, "invalid size");
    Ok([w as usize, h as usize])
}

fn raster_density(size: Vec2, pixels: [usize; 2], view: View) -> u32 {
    let edge = pixels[0].max(pixels[1]) as f32;
    let density = ((edge / size.max_elem()) * 7500.).round().max(1.) as u32;
    if view.zoom == 0 {
        density
    } else {
        density.min(view.zoom * 100)
    }
}

fn render(pdf: &PdfDocument<'_>, view: View) -> Result<Raster> {
    let page = pdf.pages().get(i32::try_from(view.page)?)?;
    let size = vec2(page.width().value, page.height().value);
    let [w, h] = dimensions(size, view)?;
    let mut image = ColorImage::filled([w, h], Color32::WHITE);
    {
        let mut bitmap = PdfBitmap::from_bytes(
            w as i32,
            h as i32,
            PdfBitmapFormat::BGRA,
            image.as_raw_mut(),
        )?;
        let options = PdfRenderConfig::new()
            // The matrix path for a non-interactive page needs both scale
            // factors. Fixed dimensions alone leave the content at 1:1.
            .set_target_size(w as i32, h as i32)
            .set_format(PdfBitmapFormat::BGRA)
            .set_reverse_byte_order(true)
            .clear_before_rendering(false)
            .render_annotations(true)
            .render_form_data(false);
        page.render_into_bitmap_with_config(&mut bitmap, &options)?;
    }
    Ok(Raster {
        image,
        density: raster_density(size, [w, h], view),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn render_limits_fit_rotation_percent_and_unusual_pages() -> Result<()> {
        let view = View {
            page: 0,
            width: 800,
            height: 600,
            zoom: 0,
        };
        assert_eq!(dimensions(vec2(300., 600.), view)?, [300, 600]);
        assert_eq!(raster_density(vec2(300., 600.), [300, 600], view), 7500);
        assert_eq!(raster_density(vec2(600., 300.), [800, 400], view), 10000);
        assert_eq!(dimensions(vec2(600., 300.), view)?, [800, 400]);
        assert_eq!(
            dimensions(vec2(600., 300.), View { zoom: 150, ..view })?,
            [1200, 600]
        );
        for page in [vec2(12000., 300.), vec2(15000., 13000.), vec2(1., 90000.)] {
            let [w, h] = dimensions(page, View { zoom: 400, ..view })?;
            assert!(w > 0 && h > 0 && w.max(h) <= EDGE as usize && w * h <= PIXELS as usize);
        }
        assert!(dimensions(vec2(0., 1.), view).is_err());
        assert!(dimensions(vec2(1., f32::NAN), view).is_err());
        Ok(())
    }
}
