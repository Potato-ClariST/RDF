//! Standard PDF review annotations, including explicit print and screen appearances.
use std::fmt::Write;

use anyhow::{Context, Result, ensure};
use eframe::egui::{Pos2, Rect, emath::Rot2, pos2, vec2};
use lopdf::{Document, Object, Stream, dictionary};
use pdfium_render::prelude::*;

use crate::page_text::Selection;
use crate::pdf::document_rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Markup {
    Highlight,
    Underline,
    Strikeout,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outline {
    Rectangle,
    Ellipse,
}

#[derive(Clone, Copy)]
pub enum Review {
    Text(Markup, Selection),
    Shape(Outline, Rect),
}

impl Review {
    pub fn kind(self) -> PdfPageAnnotationType {
        match self {
            Self::Text(Markup::Highlight, _) => PdfPageAnnotationType::Highlight,
            Self::Text(Markup::Underline, _) => PdfPageAnnotationType::Underline,
            Self::Text(Markup::Strikeout, _) => PdfPageAnnotationType::Strikeout,
            Self::Shape(Outline::Rectangle, _) => PdfPageAnnotationType::Square,
            Self::Shape(Outline::Ellipse, _) => PdfPageAnnotationType::Circle,
        }
    }
}

// Work in PDF coordinates (positive y up). The page's /Rotate is only a view
// transform. Individual text objects can have an independent writing direction.
fn turn(p: Pos2, quarters: i32) -> Pos2 {
    match quarters.rem_euclid(4) {
        1 => pos2(-p.y, p.x),
        2 => pos2(-p.x, -p.y),
        3 => pos2(p.y, -p.x),
        _ => p,
    }
}

#[derive(Clone, Copy)]
struct Row {
    // Bounds in the text object's reading direction, with y growing upwards.
    bounds: Rect,
    quarters: i32,
    // Residual angle of scanned text after removing the quarter turns.
    tilt: f32,
    // Crop in quarter-turn coordinates, only for an OCR underline.
    underline_crop: Option<Rect>,
}

impl Row {
    fn from_pdf(rect: PdfRect, quarters: i32) -> Self {
        Self {
            bounds: Rect::from_two_pos(
                turn(pos2(rect.left().value, rect.bottom().value), -quarters),
                turn(pos2(rect.right().value, rect.top().value), -quarters),
            ),
            quarters,
            tilt: 0.0,
            underline_crop: None,
        }
    }

    // PDFium gives an axis-aligned box even on a tilted scan. Undo its
    // projection so adjacent letters share a baseline in reading coordinates.
    fn deskew(&mut self, tilt: f32) {
        if tilt.abs() < 0.00001 {
            return;
        }
        let rotation = Rot2::from_angle(-tilt);
        let (s, c) = tilt.abs().sin_cos();
        let size = self.bounds.size();
        let swapped = vec2(size.y, size.x);
        // Projected dimensions are (c*w + s*h, s*w + c*h). Near a
        // diagonal the inverse is ambiguous, so keep a conservative box.
        let det = c * c - s * s;
        let mut local = size * c + swapped * s;
        if det > 0.05 {
            let recovered = (size * c - swapped * s) / det;
            if recovered.x > 0.0 && recovered.y > 0.0 {
                local = recovered;
            }
        }
        let center = rotation * self.bounds.center().to_vec2();
        self.bounds = Rect::from_center_size(center.to_pos2(), local);
        self.tilt = tilt;
    }

    fn merge(&mut self, other: Self) -> bool {
        let a = self.bounds;
        let b = other.bounds;
        let overlap = a.intersect(b);
        // Split on a line change or a column gap. Interior word spaces
        // belong to the same quad even when PDFium inferred them.
        if self.quarters != other.quarters
            || (self.tilt - other.tilt).abs() > 0.00001
            || self.underline_crop != other.underline_crop
            || overlap.height() < a.height().min(b.height()) * 0.55
            || overlap.width() < -a.height().max(b.height()) * 0.85
        {
            return false;
        }
        self.bounds = a.union(b);
        true
    }

    fn stroke_width(self) -> f32 {
        (self.bounds.height() * 0.075).clamp(0.65, 4.0)
    }

    // An OCR box is tight against the printed ink and has no margin for
    // descenders. Leave a small gap below the ink when the crop permits it.
    // Only the appearance grows. QuadPoints still identify the selected text.
    fn appearance(mut self) -> Self {
        if let Some(crop) = self.underline_crop {
            // Moving down the row can reach a side of the page as well
            // as its bottom. Stop when either end of the stroke hits it.
            let (s, c) = self.tilt.sin_cos();
            let a = self.bounds.min.x;
            let b = self.bounds.max.x;
            let mut edge = (crop.min.y - (s * a).min(s * b)) / c;
            if s > 0.0 {
                edge = edge.max((c * b - crop.max.x) / s);
            } else if s < 0.0 {
                edge = edge.max((c * a - crop.min.x) / s);
            }
            let padding = self.stroke_width() + self.bounds.height() * 0.055;
            self.bounds.min.y -= (self.bounds.min.y - edge).clamp(0.0, padding);
        }
        self
    }

    fn corners(self) -> [Pos2; 4] {
        let a = self.bounds.min;
        let b = self.bounds.max;
        // Common PDF text-markup order: upper pair, then lower pair.
        let rotation = Rot2::from_angle(self.tilt);
        [pos2(a.x, b.y), b, a, pos2(b.x, a.y)]
            .map(|p| turn((rotation * p.to_vec2()).to_pos2(), self.quarters))
    }

    fn extent(self) -> Rect {
        Rect::from_points(&self.corners())
    }
}

fn direction(m: PdfMatrix) -> (i32, f32) {
    let quarter = std::f32::consts::FRAC_PI_2;
    let angle = m.b().atan2(m.a());
    let turns = (angle / quarter).round() as i32;
    (turns, angle - turns as f32 * quarter)
}

// Use the same corners for temporary search/selection paint and saved markup.
pub(crate) fn tilted_quad(bounds: PdfRect, matrix: PdfMatrix) -> Option<[Pos2; 4]> {
    let (turns, tilt) = direction(matrix);
    if tilt.abs() < 0.00001 {
        return None;
    }
    let mut row = Row::from_pdf(bounds, turns);
    row.deskew(tilt);
    (row.bounds.is_positive() && row.bounds.is_finite()).then(|| row.corners())
}

fn selected_rows(page: &PdfPage<'_>, selection: Selection, markup: Markup) -> Result<Vec<Row>> {
    let crop = (markup == Markup::Underline)
        .then(|| document_rect(page, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))))
        .transpose()?;
    let text = page.text()?;
    let mut rows: Vec<Row> = Vec::new();
    let mut newline = true;
    // Use the same Unicode filtering as text_layer. The original PDF
    // coordinates avoid rounding small characters through the display grid.
    let range = selection.range();
    for (ch, glyph) in crate::pdf::characters(page, &text.chars())
        .skip(*range.start())
        .take(range.count())
    {
        if matches!(ch, '\n' | '\r') {
            newline = true;
        }
        if ch.is_control() || ch.is_whitespace() {
            continue;
        }
        let Ok(bounds) = glyph.loose_bounds() else {
            continue;
        };
        let (turns, tilt) = direction(glyph.matrix()?);
        let mut row = Row::from_pdf(bounds, turns);
        if glyph.render_mode().ok() == Some(PdfPageTextRenderMode::Invisible) {
            row.deskew(tilt);
            row.underline_crop = crop.map(|r| Row::from_pdf(r, turns).bounds);
        } else {
            ensure!(
                tilt.abs() < std::f32::consts::FRAC_PI_2 * 0.02,
                "無法標記斜向排列的文字"
            );
        }
        if !row.bounds.is_positive() || !row.bounds.is_finite() {
            continue;
        }
        if newline || !rows.last_mut().is_some_and(|last| last.merge(row)) {
            rows.push(row);
        }
        newline = false;
    }
    ensure!(!rows.is_empty(), "請先選取文字");
    Ok(rows)
}

fn draw_ellipse(output: &mut String, w: f32, h: f32, inset: f32) -> Result<()> {
    let center = pos2(w * 0.5, h * 0.5);
    let rx = center.x - inset;
    let ry = center.y - inset;
    let k = 0.552_284_8;
    let point = |x: f32, y: f32| (center.x + x * rx, center.y + y * ry);
    let (x, y) = point(1.0, 0.0);
    writeln!(output, "{x} {y} m")?;
    for i in 0..4 {
        for p in [pos2(1.0, k), pos2(k, 1.0), pos2(0.0, 1.0)] {
            let p = turn(p, i);
            let (x, y) = point(p.x, p.y);
            write!(output, "{x} {y} ")?;
        }
        output.push_str("c\n");
    }
    output.push_str("h S\n");
    Ok(())
}

fn numbers<const N: usize>(values: [f32; N]) -> Vec<Object> {
    values.map(Object::Real).to_vec()
}

pub fn add(bytes: &[u8], page: &PdfPage<'_>, index: i32, review: Review) -> Result<Vec<u8>> {
    let rows = match review {
        Review::Text(markup, selection) => selected_rows(page, selection, markup)?,
        Review::Shape(_, area) => vec![Row::from_pdf(document_rect(page, area)?, 0)],
    };
    let bbox = rows
        .iter()
        .map(|r| r.appearance().extent())
        .reduce(Rect::union)
        .context("無法取得標記範圍")?;
    let w = bbox.width();
    let h = bbox.height();
    ensure!(bbox.is_finite() && w > 0.0 && h > 0.0, "標記範圍無效");
    let blue = [0.04, 0.30, 0.78];
    let (name, color) = match review {
        Review::Text(Markup::Highlight, _) => ("Highlight", [1.0, 0.83, 0.12]),
        Review::Text(Markup::Underline, _) => ("Underline", blue),
        Review::Text(Markup::Strikeout, _) => ("StrikeOut", [0.85, 0.09, 0.18]),
        Review::Shape(Outline::Rectangle, _) => ("Square", blue),
        Review::Shape(Outline::Ellipse, _) => ("Circle", blue),
    };
    let [red, green, blue] = color;
    let mut pdf = Document::load_mem(bytes)?;
    let page_id = *pdf
        .get_pages()
        .get(&(u32::try_from(index)? + 1))
        .context("找不到標記頁面")?;
    let mut annotation = dictionary! {
        "Type" => "Annot", "Subtype" => name, "P" => page_id,
        "C" => numbers(color), "F" => 4,
        "Rect" => numbers([bbox.min.x, bbox.min.y, bbox.max.x, bbox.max.y]),
    };
    let mut resources = dictionary! {};
    let mut output = format!("q\n{red} {green} {blue} RG\n");
    match review {
        Review::Text(markup, _) => {
            let mut quads = Vec::with_capacity(rows.len() * 8);
            if markup == Markup::Highlight {
                annotation.set("CA", 0.52);
                resources.set(
                    "ExtGState",
                    dictionary! {
                        "Tint" => dictionary! {"Type"=>"ExtGState", "BM"=>"Multiply", "ca"=>0.52},
                    },
                );
                writeln!(output, "/Tint gs\n{red} {green} {blue} rg")?;
            }
            for row in rows {
                let corners = row.corners();
                for point in corners {
                    quads.extend(numbers([point.x, point.y]));
                }
                if markup == Markup::Highlight {
                    let [a, b, c, d] = corners.map(|p| p - bbox.min);
                    writeln!(
                        output,
                        "{} {} m {} {} l {} {} l {} {} l h",
                        a.x, a.y, b.x, b.y, d.x, d.y, c.x, c.y
                    )?;
                } else {
                    let thickness = row.stroke_width();
                    let paint = row.appearance();
                    let [top, _, a, b] = paint.corners();
                    let offset = if row.underline_crop.is_some() {
                        thickness * 0.5 / paint.bounds.height()
                    } else if markup == Markup::Underline {
                        0.10
                    } else {
                        0.48
                    };
                    let shift = (top - a) * offset - bbox.min.to_vec2();
                    let (a, b) = (a + shift, b + shift);
                    writeln!(
                        output,
                        "{thickness} w {} {} m {} {} l S",
                        a.x, a.y, b.x, b.y
                    )?;
                }
            }
            if markup == Markup::Highlight {
                output.push_str("f\n");
            }
            annotation.set("QuadPoints", quads);
        }
        Review::Shape(shape, _) => {
            ensure!(w >= 1.0 && h >= 1.0, "圖形範圍太小");
            let stroke = 2.0_f32.min(w.min(h) * 0.4);
            annotation.set("BS", dictionary! {"Type"=>"Border","W"=>stroke,"S"=>"S"});
            let inset = stroke * 0.5;
            writeln!(output, "{stroke} w")?;
            match shape {
                Outline::Rectangle => {
                    writeln!(output, "{inset} {inset} {} {} re S", w - stroke, h - stroke)?
                }
                Outline::Ellipse => draw_ellipse(&mut output, w, h, inset)?,
            }
        }
    }
    output.push_str("Q\n");
    let appearance = pdf.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Form", "FormType" => 1,
            "BBox" => numbers([0.0, 0.0, w, h]), "Resources" => resources,
        },
        output.into_bytes(),
    ));
    annotation.set("AP", dictionary! {"N"=>appearance});
    let id = pdf.add_object(annotation);
    let page = pdf.get_dictionary(page_id)?;
    let mut items = if page.has(b"Annots") {
        page.get_deref(b"Annots", &pdf)?.as_array()?.clone()
    } else {
        Vec::new()
    };
    items.push(Object::Reference(id));
    pdf.get_dictionary_mut(page_id)?.set("Annots", items);
    let mut result = Vec::new();
    pdf.save_to(&mut result)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn underline_leaves_the_text_quad_intact_and_respects_the_crop() {
        for quarters in 0..4 {
            let mut row = Row {
                bounds: Rect::from_min_max(pos2(12.0, 20.0), pos2(75.0, 30.0)),
                quarters,
                tilt: 0.0,
                underline_crop: None,
            };
            let original = row.corners();
            assert_eq!(row.appearance().corners(), original);
            for (limit, bottom) in [(7.0, 18.7), (19.5, 19.5), (20.0, 20.0), (21.0, 20.0)] {
                row.underline_crop = Some(Rect::from_min_max(pos2(0.0, limit), pos2(100.0, 100.0)));
                let paint = row.appearance();
                assert!((paint.bounds.min.y - bottom).abs() < 0.0001);
                assert!(paint.extent().contains_rect(row.extent()));
                assert_eq!(row.corners(), original);
            }
        }
    }

    #[test]
    fn tilted_underlines_stop_at_the_side_of_the_page() {
        for tilt in [-0.12_f32, 0.12] {
            let mut row = Row {
                bounds: Rect::from_min_max(pos2(12.0, 20.0), pos2(75.0, 30.0)),
                quarters: 0,
                tilt,
                underline_crop: None,
            };
            let mut crop = row.extent().expand2(vec2(0.07, 10.0));
            row.underline_crop = Some(crop);
            let painted = row.appearance();
            assert!(painted.bounds.min.y < 20.0);
            assert!(crop.expand(0.0001).contains_rect(painted.extent()));
            crop.min.y = row.extent().min.y;
            row.underline_crop = Some(crop);
            assert!((row.appearance().bounds.min.y - 20.0).abs() < 0.0001);
        }
    }

    #[test]
    fn keep_columns_and_baselines_separate_in_all_orientations() {
        let row = |x, y, quarters| Row {
            bounds: Rect::from_min_max(pos2(x, y), pos2(x + 6.0, y + 12.0)),
            quarters,
            tilt: 0.0,
            underline_crop: None,
        };
        for angle in 0..4 {
            let mut first = row(10.0, 20.0, angle);
            assert!(first.merge(row(18.0, 20.0, angle)));
            assert!(!first.merge(row(58.0, 20.0, angle)));
            assert!(!first.merge(row(10.0, 10.0, angle)));
            assert!(!first.merge(row(18.0, 20.0, (angle + 1) % 4)));
            let [ul, ur, ll, lr] = first.corners();
            assert_eq!(ul.distance(ll), 12.0);
            assert_eq!(ll.distance(lr), 14.0);
            assert_eq!(ur - ul, lr - ll);
        }
    }
}
