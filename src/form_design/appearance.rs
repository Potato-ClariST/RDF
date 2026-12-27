//! Self-contained normal appearances for viewers which do not generate their
//! own. Keep the widget's default editing font separate from display subsets.
use super::*;
use crate::placed_text::{self, Font};
use std::fmt::Write;

pub(super) fn default_font(pdf: &mut Document, form: &mut Dictionary) -> Result<String> {
    let mut resources = subdict(pdf, form, b"DR")?;
    let mut fonts = subdict(pdf, &resources, b"Font")?;
    let mut name = "RDFHelv".to_owned();
    while fonts.has(name.as_bytes()) {
        let node = fonts.get_deref(name.as_bytes(), pdf)?.as_dict()?;
        if node.get(b"BaseFont").and_then(Object::as_name).ok() == Some(b"Helvetica")
            && node.get(b"Encoding").and_then(Object::as_name).ok() == Some(b"WinAnsiEncoding")
            && node.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Type1")
        {
            return Ok(name);
        }
        name.push('_');
    }
    let font = pdf.add_object(dictionary! {
        "Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>"WinAnsiEncoding"
    });
    fonts.set(name.as_bytes(), font);
    resources.set("Font", fonts);
    form.set("DR", resources);
    if !form.has(b"DA") {
        form.set("DA", Object::string_literal(format!("/{name} 11 Tf 0 g")));
    }
    Ok(name)
}

fn circle(x: f32, y: f32, r: f32) -> String {
    let l = x - r;
    let b = y - r;
    let h = x + r;
    let t = y + r;
    let q = r * 0.552285;
    let (x0, x1, y0, y1) = (x - q, x + q, y - q, y + q);
    format!(
        "{h} {y} m {h} {y1} {x1} {t} {x} {t} c {x0} {t} {l} {y1} {l} {y} c {l} {y0} {x0} {b} {x} {b} c {x1} {b} {h} {y0} {h} {y} c h"
    )
}

pub(super) struct Frame {
    w: f32,
    h: f32,
    rotation: i64,
}

impl Frame {
    pub fn new(rect: PdfRect, rotation: i64) -> Self {
        let (w, h) = (rect.width().value, rect.height().value);
        if matches!(rotation, 90 | 270) {
            Self {
                w: h,
                h: w,
                rotation,
            }
        } else {
            Self { w, h, rotation }
        }
    }

    fn stream(
        &self,
        pdf: &mut Document,
        body: String,
        resource: Option<ObjectId>,
    ) -> Result<ObjectId> {
        let (w, h) = (self.w, self.h);
        let matrix = match self.rotation {
            90 => [0., 1., -1., 0., h, 0.],
            180 => [-1., 0., 0., -1., w, h],
            270 => [0., -1., 1., 0., 0., w],
            _ => [1., 0., 0., 1., 0., 0.],
        };
        let mut resources = Dictionary::new();
        if let Some(font) = resource {
            resources.set("Font", dictionary! {"F0"=>font});
        }
        let dict = dictionary! {"Type"=>"XObject","Subtype"=>"Form","FormType"=>1,
        "BBox"=>vec![0.into(),0.into(),w.into(),h.into()],
        "Matrix"=>matrix.map(Object::Real).to_vec(),"Resources"=>resources};
        placed_text::add_stream(pdf, dict, body.into_bytes())
    }

    pub fn button(
        &self,
        pdf: &mut Document,
        name: &str,
        label: Option<&str>,
    ) -> Result<Dictionary> {
        let (w, h) = (self.w, self.h);
        let mut base = String::from("q 0.95 0.97 1 rg 0.29 0.42 0.61 RG 1 w\n");
        let mut mark = String::from("0.06 0.27 0.65 rg 0.06 0.27 0.65 RG 1 J 1 j\n");
        let mut font_id = None;
        if let Some(label) = label {
            let r = ((h - 4.) * 0.5).min(7.);
            let x = r + 2.;
            let y = h * 0.5;
            writeln!(base, "{} B", circle(x, y, r))?;
            writeln!(mark, "{} f", circle(x, y, r * 0.55))?;
            let (font, resource) = Font::build(pdf, label, false)?;
            font_id = Some(resource);
            let size = (h * 0.60).min(12.);
            let x = x + r + 5.;
            // Allow room for the text even on compact radio groups.
            let scale = ((w - x - 2.) / (size * font.estimated_width(label))).min(1.0);
            ensure!(scale >= 0.65, "單選按鈕標籤太長，請縮短選項或增加欄寬");
            let matrix = PdfMatrix::new(scale, 0., 0., 1., x, y - size * 0.32);
            writeln!(
                base,
                "0.08 0.16 0.27 rg {}",
                font.line(label, size, matrix)?
            )?;
        } else {
            writeln!(base, "0.5 0.5 {} {} re B", w - 1., h - 1.)?;
            writeln!(
                mark,
                "{} w {} {} m {} {} l {} {} l S",
                w.min(h) * 0.12,
                w * 0.21,
                h * 0.5,
                w * 0.43,
                h * 0.27,
                w * 0.8,
                h * 0.75
            )?;
        }
        let off = self.stream(pdf, format!("{base}Q"), font_id)?;
        let on = self.stream(pdf, format!("{base}{mark}Q"), font_id)?;
        let mut normal = dictionary! {"Off"=>off};
        normal.set(name.as_bytes(), on);
        Ok(dictionary! {"N"=>normal})
    }

    pub fn variable(
        &self,
        pdf: &mut Document,
        kind: Kind,
        lines: &[String],
        selected: &[usize],
    ) -> Result<Dictionary> {
        let (w, h) = (self.w, self.h);
        ensure!(
            w.is_finite() && h.is_finite() && w >= 16. && h >= 10.,
            UNSUPPORTED
        );
        let mut size = 11_f32.min(h - 4.);
        let mut body = format!(
            "q 0.95 0.97 1 rg 0.29 0.42 0.61 RG 1 w 0.5 0.5 {} {} re B 1 1 {} {} re W n\n",
            w - 1.,
            h - 1.,
            w - 2.,
            h - 2.
        );
        let list = matches!(kind, Kind::List | Kind::MultiList);
        let dropdown = matches!(kind, Kind::Dropdown | Kind::EditableDropdown);
        if dropdown {
            let (cx, cy) = (w - 9., h * 0.5);
            writeln!(
                body,
                "0.26 0.39 0.58 rg {} {} m {} {} l {} {} l f 1 1 {} {} re W n",
                cx - 3.5,
                cy + 1.5,
                cx + 3.5,
                cy + 1.5,
                cx,
                cy - 2.5,
                w - 18.,
                h - 2.
            )?;
        }
        let mut font_id = None;
        let count = ((h - 1.) / (size * 1.30)).floor().max(1.) as usize;
        let start = if list {
            selected
                .first()
                .copied()
                .unwrap_or(0)
                .saturating_sub(count.saturating_sub(1))
        } else {
            0
        };
        let visible = &lines[start.min(lines.len())..lines.len().min(start.saturating_add(count))];
        let sample = line_breaks(&visible.join(""));
        if !sample.trim().is_empty() {
            let (font, id) = Font::build(pdf, &sample, false)?;
            font_id = Some(id);
            let width = w - if dropdown { 22. } else { 8. };
            let wrapped;
            let rows = if list {
                visible
            } else if kind == Kind::Multiline {
                // Keep explicit breaks in /V and wrap only the appearance.
                wrapped = loop {
                    let result = placed_text::paragraph::wrap(&sample, width, |s| {
                        Ok(size * font.estimated_width(s))
                    });
                    if let Ok(rows) = result
                        && size * (1. + (rows.len() - 1) as f32 * 1.30) + 6. <= h
                    {
                        break rows;
                    }
                    size -= 0.5;
                    ensure!(size >= 7., "文字放不進欄位，請放大欄位或縮短內容");
                };
                &wrapped
            } else {
                ensure!(!sample.contains('\n'), "請在多行文字欄位內輸入換行");
                size = size.min(width / font.estimated_width(&sample));
                ensure!(size >= 7., "文字放不進欄位，請加闊欄位或縮短內容");
                visible
            };
            let spacing = size * 1.30;
            for (offset, value) in rows.iter().enumerate() {
                if value.is_empty() {
                    continue;
                }
                let y = if list || kind == Kind::Multiline {
                    h - size - 3. - offset as f32 * spacing
                } else {
                    (h - size) * 0.5 + 2.
                };
                if list && selected.contains(&(start + offset)) {
                    writeln!(
                        body,
                        "0.78 0.86 1 rg 1 {} {} {} re f",
                        y - 3.,
                        w - 2.,
                        spacing
                    )?;
                }
                let line = font.line(value, size, PdfMatrix::new(1., 0., 0., 1., 4., y))?;
                writeln!(body, "0.08 0.16 0.27 rg {line}")?;
            }
        }
        body.push('Q');
        let normal = self.stream(pdf, body, font_id)?;
        Ok(dictionary! {"N"=>normal})
    }
}
