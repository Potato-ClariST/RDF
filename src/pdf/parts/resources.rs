use super::*;
use crate::pdf::HISTORY_BYTES;
use lopdf::content::Content;

/// A resource dictionary is often shared by several pages. Object-graph
/// pruning alone would retain images and form streams of discarded pages.
/// Follow the actual Do operations, including nested form invocations.
pub(super) fn trim(pdf: &mut Document, pages: &[ObjectId]) -> Result<()> {
    let mut pending = pages.to_vec();
    for &page in pages {
        for annotation in pdf.get_page_annotations(page)? {
            let Ok(appearances) = pdf.get_dict_in_dict(annotation, b"AP") else {
                continue;
            };
            for (_, entry) in appearances.iter() {
                match pdf.dereference(entry)? {
                    (Some(id), Object::Stream(_)) => pending.push(id),
                    (_, Object::Dictionary(states)) => {
                        for (_, state) in states.iter() {
                            if let (Some(id), Object::Stream(_)) = pdf.dereference(state)? {
                                pending.push(id);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let mut seen = HashSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let owner = pdf.get_object(id)?;
        let dict = match owner {
            Object::Stream(stream) => &stream.dict,
            page => page.as_dict()?,
        };
        let Ok(resources) = pdf.get_dict_in_dict(dict, b"Resources") else {
            continue;
        };
        let Ok(objects) = pdf.get_dict_in_dict(resources, b"XObject") else {
            continue;
        };
        let data = match owner {
            Object::Stream(stream) => stream.decompressed_content_with_limit(HISTORY_BYTES)?,
            _ => pdf.get_page_content_with_limit(id, HISTORY_BYTES)?,
        };
        let mut used = Dictionary::new();
        let mut names = invoked(&data)?;
        while let Some(name) = names.pop() {
            if used.has(&name) {
                continue;
            }
            let object = objects.get(&name).context("找不到頁面使用的圖文資源")?;
            used.set(name, object.clone());
            let stream = pdf.dereference(object)?.1.as_stream()?;
            if stream.dict.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Form") {
                continue;
            }
            if stream.dict.has(b"Resources") {
                pending.push(object.as_reference()?);
            } else {
                // A legacy form without its own resources inherits this scope.
                names.extend(invoked(
                    &stream.decompressed_content_with_limit(HISTORY_BYTES)?,
                )?);
            }
        }
        if used.len() != objects.len() {
            let mut resources = resources.clone();
            resources.set("XObject", used);
            let dict = match pdf.get_object_mut(id)? {
                Object::Stream(stream) => &mut stream.dict,
                page => page.as_dict_mut()?,
            };
            dict.set("Resources", resources);
        }
    }
    Ok(())
}

fn invoked(data: &[u8]) -> Result<Vec<Vec<u8>>> {
    let content = Content::decode_strict(data).context("無法確認選取頁面的圖文資源，未匯出")?;
    content
        .operations
        .into_iter()
        .filter(|op| op.operator == "Do")
        .map(|op| {
            Ok(op
                .operands
                .first()
                .context("頁面圖文參照不完整")?
                .as_name()?
                .to_vec())
        })
        .collect()
}
