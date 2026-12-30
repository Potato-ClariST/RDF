//! Display-only paper colors. The PDF, print and export paths never see this
//! buffer. Change the rendered pixels in place on the PDF worker.
use super::*;
use eframe::egui::Color32;

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum PaperColors {
    #[default]
    Original,
    Dark,
    HighContrast,
}

impl PaperColors {
    pub fn paper(self) -> Color32 {
        match self {
            Self::Original => Color32::WHITE,
            Self::Dark => Color32::from_rgb(30, 35, 44),
            Self::HighContrast => Color32::BLACK,
        }
    }

    pub fn ink(self) -> Color32 {
        match self {
            Self::Original => Color32::BLACK,
            Self::Dark => Color32::from_rgb(232, 236, 244),
            Self::HighContrast => Color32::from_rgb(255, 247, 151),
        }
    }

    fn ramp(self) -> [Color32; 256] {
        let paper = self.paper();
        let ink = self.ink();
        std::array::from_fn(|i| {
            let level = if self == Self::HighContrast {
                (i as u32).saturating_sub(32).min(191) * 255 / 191
            } else {
                i as u32
            };
            let blend = |p: u8, t: u8| {
                ((u32::from(p) * level + u32::from(t) * (255 - level) + 127) / 255) as u8
            };
            Color32::from_rgb(
                blend(paper.r(), ink.r()),
                blend(paper.g(), ink.g()),
                blend(paper.b(), ink.b()),
            )
        })
    }
}

pub(super) fn draw(pdf: &PdfDocument<'_>, key: Render, colors: PaperColors) -> Result<ColorImage> {
    let page = pdf.pages().get(key.page)?;
    let mut image = render_page(&page, key.width)?;
    if colors != PaperColors::Original {
        let mut photos = Vec::new();
        let Some(transform) = GlyphTransform::from_page(&page) else {
            return Ok(image);
        };
        let mut remaining = 100_000;
        for object in page.objects().iter() {
            if !photo_bounds(
                &transform,
                &object,
                PdfMatrix::IDENTITY,
                0,
                &mut remaining,
                &mut photos,
            ) {
                // Preserve a complex photo or scan rather than corrupt its colors.
                return Ok(image);
            }
        }
        recolor(&mut image, colors, &photos);
    }
    Ok(image)
}

// Image bounds are in the enclosing form's coordinates. Resolve all form
// transforms before applying the same rotation/crop conversion as text hits.
fn photo_bounds(
    transform: &GlyphTransform,
    object: &PdfPageObject<'_>,
    parent: PdfMatrix,
    depth: u8,
    remaining: &mut usize,
    photos: &mut Vec<Rect>,
) -> bool {
    if *remaining == 0 || depth > 24 || photos.len() >= 8192 {
        return false;
    }
    *remaining -= 1;
    if object.as_image_object().is_some() {
        if !object.is_active().unwrap_or(true) {
            return true;
        }
        let Ok(bounds) = object.bounds() else {
            return false;
        };
        // The 10,000-unit selection grid can move an edge into an adjacent
        // pixel at fit-page zoom. Keep the continuous crop/rotation transform.
        let mapped = bounds.to_rect().transform(parent);
        let point = |x: PdfPoints, y: PdfPoints| {
            let delta = pos2(x.value, y.value) - transform.origin;
            pos2(delta.dot(transform.right), delta.dot(transform.down))
        };
        let rect = Rect::from_two_pos(
            point(mapped.left(), mapped.bottom()),
            point(mapped.right(), mapped.top()),
        );
        if !rect.is_finite() {
            return false;
        }
        let visible = rect.intersect(Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)));
        if visible.is_positive() {
            photos.push(visible);
        }
    } else if let Some(group) = object.as_x_object_form_object() {
        let Ok(matrix) = object.matrix() else {
            return false;
        };
        let matrix = matrix.multiply(parent);
        for child in group.iter() {
            if !photo_bounds(transform, &child, matrix, depth + 1, remaining, photos) {
                return false;
            }
        }
    }
    true
}

fn recolor(image: &mut ColorImage, colors: PaperColors, photos: &[Rect]) {
    if colors == PaperColors::Original {
        return;
    }
    let [width, height] = image.size;
    let ramp = colors.ramp();
    let remap = |pixel: &mut Color32| {
        let [r, g, b, a] = pixel.to_array();
        if a != 255 {
            return;
        }
        if r == g && g == b {
            *pixel = ramp[r as usize];
            return;
        }
        // Reverse brightness while retaining hue cues in charts and marks.
        // Keep antialiased edges on the same continuous ramp as solid text.
        let luma = (54 * i32::from(r) + 183 * i32::from(g) + 19 * i32::from(b) + 128) >> 8;
        let base = ramp[luma as usize];
        let channel = |v: u8, background: u8| {
            (i32::from(background) + (i32::from(v) - luma) * 3 / 4).clamp(0, 255) as u8
        };
        *pixel = Color32::from_rgb(
            channel(r, base.r()),
            channel(g, base.g()),
            channel(b, base.b()),
        );
    };
    if photos.is_empty() {
        image.pixels.iter_mut().for_each(remap);
        return;
    }
    // A sweep over rectangle edges skips overlapping images with a single
    // line of coverage counters. No second full-resolution bitmap is needed.
    let mut events = Vec::with_capacity(photos.len() * 2);
    for rect in photos {
        // PDFium paints partially covered border pixels too. Snap sub-pixel
        // floating point noise only when the edge is essentially integral.
        let edge = |position: f32, span: usize, end: bool| {
            let x = position * span as f32;
            let nearest = x.round();
            if (x - nearest).abs() < 0.001 {
                nearest as usize
            } else if end {
                x.ceil() as usize
            } else {
                x.floor() as usize
            }
        };
        let left = edge(rect.left(), width, false);
        let right = edge(rect.right(), width, true);
        let top = edge(rect.top(), height, false);
        let bottom = edge(rect.bottom(), height, true);
        if (left, right, top, bottom) == (0, width, 0, height) {
            return;
        }
        events.push((top, left, right, 1i32));
        events.push((bottom, left, right, -1));
    }
    events.sort_unstable();
    let mut events = events.into_iter().peekable();
    let mut edges = vec![0i32; width + 1];
    for (y, row) in image.pixels.chunks_exact_mut(width).enumerate() {
        while let Some((_, left, right, delta)) = events.next_if(|e| e.0 == y) {
            edges[left] += delta;
            edges[right] -= delta;
        }
        let mut coverage = 0;
        for (pixel, delta) in row.iter_mut().zip(&edges) {
            coverage += delta;
            if coverage == 0 {
                remap(pixel);
            }
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) use tests::verify;
