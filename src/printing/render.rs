use super::layout::{Mode, Piece, Plan, Settings, UNIT};
use crate::job::Job;
use anyhow::{Result, ensure};
use eframe::egui::{Color32, ColorImage, Pos2, Rect, Vec2, pos2, vec2};
use pdfium_render::prelude::*;

pub struct Preview {
    pub image: ColorImage,
    pub index: usize,
    pub count: usize,
    pub pages: Vec<Option<i32>>,
    pub description: String,
    /// The unrotated source page within a full-region preview, in unit
    /// sheet coordinates. Used to map a drag back to the source viewport.
    pub page_frame: Option<Rect>,
}

pub(super) fn page_size(pdf: &PdfDocument<'_>, index: i32) -> Result<Vec2> {
    let rect = pdf.pages().page_size(index)?;
    Ok(vec2(rect.width().value, rect.height().value))
}

pub(crate) fn preview(
    pdf: &PdfDocument<'_>,
    options: &Settings,
    index: usize,
    edge: usize,
    job: &Job,
) -> Result<Preview> {
    let size = |page| page_size(pdf, page);
    let plan = Plan::new(*options, pdf.pages().len(), job, size)?;
    let index = index.min(plan.count - 1);
    job.start_page(index as i32)?;
    let side = plan.side(index, size)?;
    ensure!((1..=2048).contains(&edge), "預覽尺寸無效");
    let pixels = (plan.sheet * (edge as f32 / plan.sheet.max_elem()))
        .round()
        .max(Vec2::splat(1.));
    let frame = Frame {
        paper: Rect::from_min_size(Pos2::ZERO, pixels),
        rotated: false,
    };
    let mut image = ColorImage::filled([pixels.x as usize, pixels.y as usize], Color32::WHITE);
    let mut page_frame = None;
    for piece in &side.items {
        job.check()?;
        let block = frame.render(pdf, &plan, *piece)?;
        if matches!(options.mode, Mode::Region { .. }) && piece.turns == 0 && piece.area == UNIT {
            page_frame = Some(normalize(block.destination, pixels));
        }
        block.paint(&mut image)?;
    }
    job.check()?;
    Ok(Preview {
        image,
        index,
        count: plan.count,
        pages: side.pages,
        description: side.description,
        page_frame,
    })
}

fn normalize(rect: Rect, size: Vec2) -> Rect {
    Rect::from_min_max(
        (rect.min.to_vec2() / size).to_pos2(),
        (rect.max.to_vec2() / size).to_pos2(),
    )
}

fn turn(mut rect: Rect, turns: u8) -> Rect {
    for _ in 0..turns % 4 {
        rect = Rect::from_min_max(
            pos2(1. - rect.max.y, rect.min.x),
            pos2(1. - rect.min.y, rect.max.x),
        );
    }
    rect
}

pub(super) struct Frame {
    /// The logical sheet in target pixels, relative to the printable origin.
    pub paper: Rect,
    pub rotated: bool,
}

pub(super) struct Block {
    pub destination: Rect,
    pub image: ColorImage,
}

impl Block {
    fn paint(&self, canvas: &mut ColorImage) -> Result<()> {
        let (left, top) = (
            self.destination.min.x as usize,
            self.destination.min.y as usize,
        );
        let (w, h) = (
            self.destination.width() as usize,
            self.destination.height() as usize,
        );
        ensure!(
            left + w <= canvas.width() && top + h <= canvas.height(),
            "預覽範圍超出紙張"
        );
        let stride = canvas.width();
        let [sw, sh] = self.image.size;
        for y in 0..h {
            let start = (top + y) * stride + left;
            let row = &mut canvas.pixels[start..start + w];
            let pos = y * sh / h * sw;
            let source = &self.image.pixels[pos..pos + sw];
            if sw == w {
                row.copy_from_slice(source);
            } else {
                for (x, pixel) in row.iter_mut().enumerate() {
                    *pixel = source[x * sw / w];
                }
            }
        }
        Ok(())
    }
}

impl Frame {
    pub fn destination(&self, plan: &Plan, piece: Piece) -> Rect {
        let area = turn(normalize(piece.dest, plan.sheet), u8::from(self.rotated));
        let map = |p: Pos2| (self.paper.min.to_vec2() + self.paper.size() * p.to_vec2()).round();
        let first = map(area.min).min(self.paper.max.to_vec2().round() - Vec2::splat(1.));
        let last = map(area.max).max(first + Vec2::splat(1.));
        Rect::from_min_max(first.to_pos2(), last.to_pos2())
    }

    pub fn render(&self, pdf: &PdfDocument<'_>, plan: &Plan, piece: Piece) -> Result<Block> {
        let turns = (piece.turns + u8::from(self.rotated)) % 4;
        let area = turn(piece.area, turns);
        let destination = self.destination(plan, piece);
        let strict = matches!(plan.mode, Mode::Region { .. });
        let (target, origin, extent) = viewport(destination.size(), area, strict)?;
        let mut image = ColorImage::filled([extent.x as usize, extent.y as usize], Color32::WHITE);
        let page = pdf.pages().get(piece.page)?;
        {
            let mut bitmap = PdfBitmap::from_bytes(
                extent.x as i32,
                extent.y as i32,
                PdfBitmapFormat::BGRA,
                image.as_raw_mut(),
            )?;
            let rotation = match turns {
                1 => PdfPageRenderRotation::Degrees90,
                2 => PdfPageRenderRotation::Degrees180,
                3 => PdfPageRenderRotation::Degrees270,
                _ => PdfPageRenderRotation::None,
            };
            page.render_into_bitmap_with_config(
                &mut bitmap,
                &PdfRenderConfig::new()
                    .set_fixed_size(target.x as i32, target.y as i32)
                    .set_origin(-(origin.x as i32), -(origin.y as i32))
                    .rotate(rotation, false)
                    .set_format(PdfBitmapFormat::BGRA)
                    .set_reverse_byte_order(true)
                    .clear_before_rendering(false)
                    .render_annotations(true)
                    .render_form_data(true)
                    .use_print_quality(true),
            )?;
        }
        Ok(Block { destination, image })
    }
}

/// Render only pixels inside the selected rectangle, even if the original
/// page would be much larger than memory. Region edges round inward so an
/// adjacent pixel cannot accidentally be printed. Poster edges round to
/// the nearest shared boundary instead, avoiding a seam between tiles.
fn viewport(size: Vec2, area: Rect, strict: bool) -> Result<(Vec2, Vec2, Vec2)> {
    ensure!(
        area.is_positive()
            && area.is_finite()
            && UNIT.contains_rect(area)
            && size.is_finite()
            && size.min_elem() >= 1.,
        "列印範圍無效"
    );
    let virtual_size = size / area.size();
    let limit = (3600. / size.x)
        .min(4800. / size.y)
        .min(1_000_000. / virtual_size.max_elem())
        .min(1.);
    let target = (virtual_size * limit).round();
    let start = target * area.min.to_vec2();
    let end = target * area.max.to_vec2();
    let (origin, end) = if strict {
        (start.ceil(), end.floor())
    } else {
        (start.round(), end.round())
    };
    let extent = end - origin;
    ensure!(
        target.is_finite() && extent.min_elem() >= 1. && extent.x <= 3601. && extent.y <= 4801.,
        "選取範圍太小，請重新框選"
    );
    Ok((target, origin, extent))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_rounds_inward_for_all_rotations_and_is_memory_bounded() -> Result<()> {
        for rect in [
            Rect::from_min_max(pos2(0.015, 0.042), pos2(0.1331, 0.7023)),
            Rect::from_min_max(pos2(0.211, 0.515), pos2(1., 1.)),
            Rect::from_min_max(Pos2::ZERO, pos2(0.001, 0.001)),
            UNIT,
        ] {
            for n in 0..4 {
                let area = turn(rect, n);
                let (target, origin, extent) = viewport(vec2(11_000., 13_000.), area, true)?;
                assert!(target.max_elem() <= 1_000_000.);
                assert!(extent.x <= 3600. && extent.y <= 4800.);
                let min = target * area.min.to_vec2();
                let max = target * area.max.to_vec2();
                assert!((origin - min).min_elem() >= 0.);
                assert!((max - origin - extent).min_elem() >= -0.0001);
            }
        }
        let tiny = Rect::from_min_size(Pos2::ZERO, Vec2::splat(0.00000001));
        assert!(viewport(vec2(300., 400.), tiny, true).is_err());
        Ok(())
    }
}
