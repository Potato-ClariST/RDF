use anyhow::{Context, Result, ensure};
use lopdf::{Dictionary, Document, Object, ObjectId};
use pdfium_render::prelude::PdfRect;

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

pub fn edit(bytes: &[u8], page: i32, index: usize, geometry: Geometry) -> Result<Vec<u8>> {
    let mut pdf = Document::load_mem(bytes)?;
    let (page_id, array_id, annotations) = page_annotations(&pdf, page)?;
    let item = annotations.get(index).context("找不到標記")?;
    let (annotation_id, item) = pdf.dereference(item)?;
    let mut updated = item.as_dict()?.clone();
    ensure!(writable(&pdf, &updated), "此標記已鎖定");
    let kind = updated.get(b"Subtype")?.as_name()?;
    let [left, bottom, right, top]: [f32; 4] = coordinates(&pdf, updated.get(b"Rect")?)?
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
                let strokes = ink_strokes(&pdf, &updated)?;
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
                && let Ok(offsets) = coordinates(&pdf, insets)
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
