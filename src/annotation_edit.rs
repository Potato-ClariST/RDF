use anyhow::{Context, Result, ensure};
use lopdf::{Dictionary, Document, Object, ObjectId};
use pdfium_render::prelude::PdfRect;

use crate::review::{Rgb, device_rgb};

pub enum Geometry {
    MoveInk { dx: f32, dy: f32 },
    ResizeShape(PdfRect),
}

fn page_annotations(pdf: &Document, page: i32) -> Result<(ObjectId, Option<ObjectId>, &[Object])> {
    let page = *pdf
        .get_pages()
        .get(&(u32::try_from(page)? + 1))
        .context("找不到標記頁面")?;
    let (array_id, array) = pdf.dereference(pdf.get_dictionary(page)?.get(b"Annots")?)?;
    Ok((page, array_id, array.as_array()?))
}

pub fn annotation(pdf: &Document, page: i32, index: usize) -> Result<&Dictionary> {
    let (_, _, annotations) = page_annotations(pdf, page)?;
    Ok(pdf
        .dereference(annotations.get(index).context("找不到標記")?)?
        .1
        .as_dict()?)
}

// PDF /F is a one-based bit table. pdfium-render 0.9.7 uses 1 << 10
// for LockedContents, so also check the actual PDF bit 10 (1 << 9).
pub fn writable_flags(flags: i64) -> bool {
    const READ_ONLY: i64 = 1 << 6;
    const LOCKED: i64 = 1 << 7;
    const LOCKED_CONTENTS: i64 = 1 << 9;
    flags & (READ_ONLY | LOCKED | LOCKED_CONTENTS) == 0
}

pub fn writable(pdf: &Document, dict: &Dictionary) -> bool {
    !dict.has(b"F")
        || dict
            .get_deref(b"F", pdf)
            .and_then(Object::as_i64)
            .is_ok_and(writable_flags)
}

pub fn require_writable(bytes: &[u8], page: i32, index: usize) -> Result<()> {
    let pdf = Document::load_mem(bytes)?;
    ensure!(
        writable(&pdf, annotation(&pdf, page, index)?),
        "此標記已鎖定"
    );
    Ok(())
}

fn coordinates(pdf: &Document, array: &Object) -> Result<Vec<f32>> {
    pdf.dereference(array)?
        .1
        .as_array()?
        .iter()
        .map(|item| {
            let coordinate = pdf.dereference(item)?.1.as_float()?;
            ensure!(coordinate.is_finite(), "標記座標無效");
            Ok(coordinate)
        })
        .collect()
}

pub fn ink_strokes(pdf: &Document, annotation: &Dictionary) -> Result<Vec<Vec<[f32; 2]>>> {
    annotation
        .get_deref(b"InkList", pdf)?
        .as_array()?
        .iter()
        .map(|stroke| {
            let coordinates = coordinates(pdf, stroke)?;
            let (points, remainder) = coordinates.as_chunks::<2>();
            ensure!(remainder.is_empty(), "筆跡座標不完整");
            Ok(points.to_vec())
        })
        .collect()
}

fn change(
    bytes: &[u8],
    page: i32,
    index: usize,
    modify: impl FnOnce(&mut Document, &mut Dictionary) -> Result<()>,
) -> Result<Vec<u8>> {
    let mut pdf = Document::load_mem(bytes)?;
    let (page_id, array_id, annotations) = page_annotations(&pdf, page)?;
    let item = annotations.get(index).context("找不到標記")?;
    let (annotation_id, item) = pdf.dereference(item)?;
    let mut updated = item.as_dict()?.clone();
    ensure!(writable(&pdf, &updated), "此標記已鎖定");
    modify(&mut pdf, &mut updated)?;
    if let Some(id) = annotation_id {
        *pdf.get_dictionary_mut(id)? = updated;
    } else if let Some(id) = array_id {
        pdf.get_object_mut(id)?.as_array_mut()?[index] = updated.into();
    } else {
        pdf.get_dictionary_mut(page_id)?
            .get_mut(b"Annots")?
            .as_array_mut()?[index] = updated.into();
    }
    let mut output = Vec::new();
    pdf.save_to(&mut output)?;
    Ok(output)
}

pub fn edit(bytes: &[u8], page: i32, index: usize, geometry: Geometry) -> Result<Vec<u8>> {
    change(bytes, page, index, |pdf, updated| {
        let kind = updated.get(b"Subtype")?.as_name()?;
        let [left, bottom, right, top]: [f32; 4] = coordinates(pdf, updated.get(b"Rect")?)?
            .try_into()
            .ok()
            .context("標記範圍無效")?;
        let prior = [
            left.min(right),
            bottom.min(top),
            left.max(right),
            bottom.max(top),
        ];
        let rect = match geometry {
            Geometry::MoveInk { dx, dy } => {
                ensure!(kind == b"Ink", "此標記不是手寫筆跡");
                if updated.has(b"InkList") {
                    let strokes = ink_strokes(pdf, updated)?;
                    updated.set(
                        "InkList",
                        Object::Array(
                            strokes
                                .into_iter()
                                .map(|stroke| {
                                    Object::Array(
                                        stroke
                                            .into_iter()
                                            .flat_map(|[x, y]| {
                                                [Object::Real(x + dx), Object::Real(y + dy)]
                                            })
                                            .collect(),
                                    )
                                })
                                .collect(),
                        ),
                    );
                } else {
                    ensure!(updated.has(b"AP"), "此手寫筆跡沒有可移動的內容");
                }
                [prior[0] + dx, prior[1] + dy, prior[2] + dx, prior[3] + dy]
            }
            Geometry::ResizeShape(bounds) => {
                ensure!(
                    matches!(kind, b"Square" | b"Circle"),
                    "此標記不支援調整大小"
                );
                let width = bounds.width().value;
                let height = bounds.height().value;
                ensure!(width >= 1.0 && height >= 1.0, "圖形範圍太小");
                if let Ok(insets) = updated.get(b"RD")
                    && let Ok(offsets) = coordinates(pdf, insets)
                    && let [l, b, r, t] = offsets[..]
                    && prior[2] > prior[0]
                    && prior[3] > prior[1]
                {
                    let sx = width / (prior[2] - prior[0]);
                    let sy = height / (prior[3] - prior[1]);
                    updated.set(
                        "RD",
                        [l * sx, b * sy, r * sx, t * sy].map(Object::Real).to_vec(),
                    );
                }
                [
                    bounds.left().value,
                    bounds.bottom().value,
                    bounds.right().value,
                    bounds.top().value,
                ]
            }
        };
        ensure!(rect.iter().all(|value| value.is_finite()), "標記範圍無效");
        // Appearance streams map their own coordinate space into Rect. Keep the
        // original appearance, style, metadata, and annotation references intact.
        updated.set("Rect", rect.map(Object::Real).to_vec());
        Ok(())
    })
}

pub fn color(pdf: &Document, dict: &Dictionary) -> Option<Rgb> {
    let channels = coordinates(pdf, dict.get(b"C").ok()?).ok()?;
    let byte = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
    match channels[..] {
        [g] => Some([byte(g); 3]),
        [r, g, b] => Some([byte(r), byte(g), byte(b)]),
        _ => None,
    }
}

const COMPLEX: &str = "這個標記的外觀較複雜，無法保留原有圖案並更改顏色。";

pub fn recolor(bytes: &[u8], page: i32, index: usize, rgb: Rgb) -> Result<Vec<u8>> {
    change(bytes, page, index, |pdf, updated| {
        let kind = updated.get(b"Subtype")?.as_name()?;
        let fill = match kind {
            b"Highlight" | b"Text" => true,
            b"Square" | b"Circle" | b"Ink" | b"Underline" | b"StrikeOut" => false,
            _ => anyhow::bail!("無法更改此類標記的顏色"),
        };
        let channels = device_rgb(rgb).map(Object::Real).to_vec();
        // Changing /C alone has no effect in readers that paint /AP. Clone
        // both objects because other annotations may share their appearance.
        if updated.has(b"AP") {
            let mut ap = updated.get_deref(b"AP", pdf)?.as_dict()?.clone();
            ensure!(!ap.has(b"R") && !ap.has(b"D"), COMPLEX);
            let mut stream = ap
                .get_deref(b"N", pdf)?
                .as_stream()
                .context(COMPLEX)?
                .clone();
            let mut paint = lopdf::content::Content::decode(
                &stream.get_plain_content_with_limit(4 * 1024 * 1024)?,
            )?;
            let mut source = None;
            let mut painted = false;
            let mut color_set = false;
            let mut saved = Vec::new();
            for op in &mut paint.operations {
                let operator = op.operator.as_str();
                match operator {
                    "q" => saved.push(color_set),
                    "Q" => color_set = saved.pop().context(COMPLEX)?,
                    "gs" | "cm" | "w" | "J" | "j" | "M" | "d" | "ri" | "i" | "m" | "l" | "c"
                    | "v" | "y" | "h" | "re" | "W" | "W*" | "n" => (),
                    "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" => {
                        let affected = match operator {
                            "S" | "s" => !fill,
                            "f" | "F" | "f*" => fill,
                            _ => true,
                        };
                        if affected {
                            // Do not report success for an implicit colour or a
                            // colour operator that occurs only after the path.
                            ensure!(color_set, COMPLEX);
                            painted = true;
                        }
                    }
                    "rg" | "g" | "k" | "RG" | "G" | "K" => {
                        if operator.as_bytes()[0].is_ascii_lowercase() != fill {
                            continue;
                        }
                        let count = match operator {
                            "g" | "G" => 1,
                            "rg" | "RG" => 3,
                            _ => 4,
                        };
                        ensure!(op.operands.len() == count, COMPLEX);
                        color_set = true;
                        let values = op
                            .operands
                            .iter()
                            .map(Object::as_float)
                            .collect::<lopdf::Result<Vec<_>>>()?;
                        if let Some(existing) = &source {
                            ensure!(*existing == values, COMPLEX);
                        } else {
                            source = Some(values);
                        }
                        op.operator = if fill { "rg" } else { "RG" }.into();
                        op.operands = channels.clone();
                    }
                    _ => anyhow::bail!(COMPLEX),
                }
            }
            ensure!(painted && saved.is_empty(), COMPLEX);
            stream.set_plain_content(paint.encode()?);
            ap.set("N", pdf.add_object(stream));
            updated.set("AP", ap);
        }
        updated.set("C", channels);
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{Stream, dictionary};

    fn shared_appearance(content: &[u8], rollover: bool) -> Result<Vec<u8>> {
        let mut pdf = Document::with_version("1.7");
        let pages = pdf.new_object_id();
        let stream = pdf.add_object(Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), 120.into(), 60.into()] },
            content.to_vec(),
        ));
        let mut appearance = dictionary! { "N" => stream };
        if rollover {
            appearance.set("R", stream);
        }
        let shared = pdf.add_object(appearance);
        let square = dictionary! {
            "Type" => "Annot", "Subtype" => "Square",
            "Rect" => vec![0.into(), 0.into(), 120.into(), 60.into()],
            "C" => vec![1.into(), 0.into(), 0.into()],
            "AP" => shared,
        };
        let first = pdf.add_object(square.clone());
        let second = pdf.add_object(square);
        let page = pdf.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages,
            "MediaBox" => vec![0.into(), 0.into(), 240.into(), 120.into()],
            "Annots" => vec![first.into(), second.into()],
        });
        pdf.objects.insert(
            pages,
            dictionary! {
                "Type" => "Pages", "Count" => 1, "Kids" => vec![page.into()],
            }
            .into(),
        );
        let catalog = pdf.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        pdf.trailer.set("Root", catalog);
        let mut bytes = Vec::new();
        pdf.save_to(&mut bytes)?;
        Ok(bytes)
    }

    #[test]
    fn recoloring_detaches_a_shared_normal_appearance() -> Result<()> {
        let source = b"q 1 0 0 RG 2 w 1 1 118 58 re S Q";
        let bytes = shared_appearance(source, false)?;
        let pdf = Document::load_mem(&recolor(&bytes, 0, 0, [0, 255, 0])?)?;
        let first = annotation(&pdf, 0, 0)?;
        let other = annotation(&pdf, 0, 1)?;
        assert_eq!(color(&pdf, first), Some([0, 255, 0]));
        assert_eq!(color(&pdf, other), Some([255, 0, 0]));
        let read = |mark: &Dictionary| -> Result<Vec<u8>> {
            Ok(mark
                .get_deref(b"AP", &pdf)?
                .as_dict()?
                .get_deref(b"N", &pdf)?
                .as_stream()?
                .get_plain_content()?)
        };
        assert_eq!(read(other)?, source);
        let ops = lopdf::content::Content::decode(&read(first)?)?.operations;
        assert_eq!(ops[1].operator, "RG");
        assert_eq!(
            ops[1]
                .operands
                .iter()
                .map(Object::as_float)
                .collect::<lopdf::Result<Vec<_>>>()?,
            vec![0., 1., 0.]
        );
        Ok(())
    }

    #[test]
    fn recoloring_declines_unrecognized_or_multicolor_artwork() -> Result<()> {
        for (drawing, rollover) in [
            ("1 0 0 RG 0 0 30 40 re S", true),
            ("1 0 0 RG 0 0 30 40 re S /Logo Do", false),
            ("1 0 0 RG 0 0 30 40 re S 0 1 0 RG 0 0 10 10 re S", false),
            ("0 0 30 40 re S 1 0 0 RG", false),
            ("q 1 0 0 RG Q 0 0 30 40 re S", false),
        ] {
            let bytes = shared_appearance(drawing.as_bytes(), rollover)?;
            assert!(recolor(&bytes, 0, 0, [40, 96, 34]).is_err(), "{drawing}");
        }
        Ok(())
    }
}
