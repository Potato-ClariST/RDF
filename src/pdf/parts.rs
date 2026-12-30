//! Compose PDF page ranges using the original page objects. Only the
//! selected pages and their live dependencies enter the output document.
mod annotations;
mod destinations;
mod forms;
mod merge;
mod resources;
use anyhow::{Context, Result, ensure};
use lopdf::{Dictionary, Document, Object, ObjectId, dictionary};
pub(crate) use merge::merge;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Both endpoints are inclusive and zero based. The caller supplies the
/// current working snapshot after checking document permissions.
pub(crate) fn extract(source: &[u8], first: i32, last: i32) -> Result<Vec<u8>> {
    ensure!(first >= 0 && first <= last, "請選擇有效的頁碼");
    let range = first as usize..last as usize + 1;
    save(select(source, std::slice::from_ref(&range))?)
}

fn save(mut doc: Document) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    doc.save_to(&mut output)
        .context("無法寫入選取的 PDF 頁面")?;
    Ok(output)
}

fn select(source: &[u8], ranges: &[Range<usize>]) -> Result<Document> {
    let pdf = load(source)?;
    let pages = pdf.page_iter().collect::<Vec<_>>();
    let streams = content_ids(&pdf, &pages);
    select_pages(pdf, &pages, ranges, &streams)
}

/// Parse once for a batch of outputs. The selector only reads the dictionaries
/// of image XObjects. Keep their payloads outside the per-piece working copy
/// and reattach only the images that remain reachable after pruning.
pub(super) struct Split {
    template: Document,
    pages: Vec<ObjectId>,
    content_ids: HashSet<ObjectId>,
    images: HashMap<ObjectId, Vec<u8>>,
}

impl Split {
    pub(super) fn new(source: &[u8]) -> Result<Self> {
        let mut template = load(source)?;
        let pages: Vec<_> = template.page_iter().collect();
        let content_ids = content_ids(&template, &pages);
        let mut images = HashMap::new();
        for (&id, object) in &mut template.objects {
            if let Object::Stream(stream) = object
                && stream.dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Image")
            {
                images.insert(id, std::mem::take(&mut stream.content));
            }
        }
        Ok(Self {
            template,
            pages,
            content_ids,
            images,
        })
    }

    // A scan with thousands of pages should not clone the whole page tree for
    // each output. Interactive PDFs need the original navigation and field
    // trees. For a plain document start from the selected leaves only.
    fn workspace(&self, range: Range<usize>) -> Result<Document> {
        let selected = self.pages.get(range).context("請選擇有效的頁碼")?;
        let source = &self.template;
        let catalog = source.catalog()?;
        if [b"Outlines".as_slice(), b"AcroForm", b"Names", b"Dests"]
            .iter()
            .any(|key| catalog.has(key))
            || selected
                .iter()
                .any(|id| source.get_dictionary(*id).is_ok_and(|p| p.has(b"Annots")))
        {
            return Ok(source.clone());
        }

        let mut doc = Document::with_version(source.version.clone());
        doc.reference_table.cross_reference_type = source.reference_table.cross_reference_type;
        doc.max_id = source.max_id;
        let root = source.trailer.get(b"Root")?.as_reference()?;
        doc.trailer = dictionary! { "Root" => root };
        doc.set_object(root, page_catalog(catalog));
        for &id in selected {
            doc.set_object(id, leaf(source, id)?);
        }

        // Follow only indirect dependencies of these leaves. The final prune
        // checks dangling or cross-page references after resource trimming.
        let mut refs = Vec::new();
        for object in doc.objects.values() {
            collect_refs(object, &mut refs);
        }
        while let Some(id) = refs.pop() {
            if let std::collections::btree_map::Entry::Vacant(slot) = doc.objects.entry(id)
                && let Some(object) = source.objects.get(&id)
            {
                collect_refs(object, &mut refs);
                slot.insert(object.clone());
            }
        }
        Ok(doc)
    }

    pub(super) fn extract(&self, range: Range<usize>) -> Result<Vec<u8>> {
        let mut part = select_pages(
            self.workspace(range.clone())?,
            &self.pages,
            std::slice::from_ref(&range),
            &self.content_ids,
        )?;
        for (id, object) in &mut part.objects {
            if let Some(data) = self.images.get(id) {
                object.as_stream_mut()?.content.clone_from(data);
            }
        }
        save(part)
    }
}

fn collect_refs(object: &Object, refs: &mut Vec<ObjectId>) {
    let mut stack = vec![object];
    while let Some(item) = stack.pop() {
        match item {
            Object::Reference(id) => refs.push(*id),
            Object::Array(items) => stack.extend(items),
            Object::Dictionary(dict) => stack.extend(dict.iter().map(|(_, value)| value)),
            Object::Stream(stream) => stack.extend(stream.dict.iter().map(|(_, value)| value)),
            _ => {}
        }
    }
}

fn content_ids(pdf: &Document, pages: &[ObjectId]) -> HashSet<ObjectId> {
    pages
        .iter()
        .flat_map(|&id| pdf.get_page_contents(id))
        .collect()
}

fn page_catalog(source: &Dictionary) -> Dictionary {
    let mut catalog = copy_keys(
        source,
        &[b"Version", b"Lang", b"OCProperties", b"OutputIntents"],
    );
    catalog.set("Type", "Catalog");
    catalog
}

fn load(source: &[u8]) -> Result<Document> {
    let pdf = Document::load_mem(source).context("無法讀取來源 PDF")?;
    ensure!(
        !pdf.is_encrypted() && pdf.encryption_state.is_none(),
        "無法擷取受保護文件的頁面"
    );
    ensure!(
        !pdf.objects
            .values()
            .any(|obj| matches!(obj, Object::Dictionary(d)
            if d.has(b"ByteRange") && d.has(b"Contents"))),
        "無法擷取已簽署文件的頁面"
    );
    Ok(pdf)
}

fn select_pages(
    mut pdf: Document,
    pages: &[ObjectId],
    ranges: &[Range<usize>],
    streams: &HashSet<ObjectId>,
) -> Result<Document> {
    ensure!(!ranges.is_empty(), "請選擇至少一頁");
    let mut selected = Vec::new();
    let mut seen = HashSet::new();
    for range in ranges {
        ensure!(!range.is_empty(), "請選擇有效的頁碼");
        for &page in pages.get(range.clone()).context("請選擇有效的頁碼")? {
            ensure!(seen.insert(page), "同一份文件的選取範圍不能重疊");
            selected.push(page);
        }
    }
    let selected = selected.as_slice();
    let targets = destinations::Targets::read(&pdf, pages, selected)?;
    let mut catalog = page_catalog(pdf.catalog()?);
    if let Some(outlines) =
        crate::bookmarks::filter_outline(&mut pdf, |doc, node| targets.retain(doc, node))?
    {
        catalog.set("Outlines", outlines);
    }
    let widgets = annotations::select(&mut pdf, selected, &targets)?;
    if let Some(form) = forms::select(&mut pdf, widgets)? {
        catalog.set("AcroForm", form);
    }

    let tree = pdf.add_object(dictionary! {
        "Type" => "Pages", "Kids" => references(selected), "Count" => selected.len() as i64
    });
    for &id in selected {
        let mut page = leaf(&pdf, id)?;
        page.set("Parent", tree);
        pdf.set_object(id, page);
    }
    let subset = selected.len() < pages.len();
    if subset {
        resources::trim(&mut pdf, selected)?;
    }
    catalog.set("Pages", tree);
    let root = pdf.add_object(catalog);
    // A new trailer drops stale /Prev, XMP, attachments, structure trees
    // and old object streams. Do not serialize orphaned content streams.
    let mut result = Document::with_version(pdf.version.clone());
    result.reference_table.cross_reference_type = pdf.reference_table.cross_reference_type;
    result.trailer = dictionary! { "Root" => root };
    result.objects = pdf.objects;
    prune(&mut result, root, tree, selected)?;
    if subset {
        // A single stream can legitimately be shared by several pages.
        let keep = content_ids(&result, selected);
        ensure!(
            result
                .objects
                .keys()
                .all(|id| !streams.contains(id) || keep.contains(id)),
            "選取範圍以外的內容仍被其他物件引用，已停止匯出"
        );
    }
    Ok(result)
}

fn references(ids: &[ObjectId]) -> Vec<Object> {
    ids.iter().copied().map(Object::Reference).collect()
}

fn copy_keys(source: &Dictionary, keys: &[&[u8]]) -> Dictionary {
    let mut result = Dictionary::new();
    for &key in keys {
        if let Ok(value) = source.get(key) {
            result.set(key, value.clone());
        }
    }
    result
}

/// Flattening /Pages must preserve the nearest inherited value of each
/// inheritable key, even if different keys live on different ancestors.
fn leaf(pdf: &Document, id: ObjectId) -> Result<Dictionary> {
    let mut source = pdf.get_dictionary(id)?;
    let mut page = copy_keys(
        source,
        &[
            b"Contents",
            b"Annots",
            b"BleedBox",
            b"TrimBox",
            b"ArtBox",
            b"Group",
            b"UserUnit",
            b"Tabs",
            b"Dur",
            b"Trans",
        ],
    );
    page.set("Type", "Page");
    let mut seen = HashSet::from([id]);
    loop {
        for key in [b"MediaBox".as_slice(), b"CropBox", b"Rotate", b"Resources"] {
            if !page.has(key)
                && let Ok(value) = source.get(key)
                && !matches!(value, Object::Null)
            {
                page.set(key, value.clone());
            }
        }
        let Ok(parent) = source.get(b"Parent") else {
            break;
        };
        let parent = parent.as_reference()?;
        ensure!(seen.insert(parent), "PDF 頁面樹包含循環");
        source = pdf.get_dictionary(parent)?;
    }
    Ok(page)
}

/// Traverse iteratively in linear time and refuse stale references to
/// excluded pages. Dropping only their /Kids entries can leave entire
/// pages reachable via /P, /IRT, a field /Parent or a link destination.
fn prune(pdf: &mut Document, root: ObjectId, tree: ObjectId, selected: &[ObjectId]) -> Result<()> {
    let selected: HashSet<_> = selected.iter().copied().collect();
    let mut reachable = HashSet::new();
    let mut work = vec![root];
    while let Some(id) = work.pop() {
        if !reachable.insert(id) {
            continue;
        }
        let value = pdf.objects.get(&id).context("選取頁面含有無效的物件參照")?;
        let valid = match value.type_name() {
            Ok(b"Page") => selected.contains(&id),
            Ok(b"Pages") => id == tree,
            Ok(b"Catalog") => id == root,
            Ok(b"ObjStm" | b"XRef") => false,
            _ => true,
        };
        ensure!(valid, "仍有參照連到選取範圍以外的頁面，已停止匯出");
        collect_refs(value, &mut work);
    }
    pdf.objects.retain(|id, _| reachable.contains(id));
    pdf.max_id = pdf.objects.keys().next_back().context("無法建立頁面")?.0;
    Ok(())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) fn verify(engine: &super::Engine) -> Result<()> {
    use super::{Render, draw, links::Target, text_layer, visible_text};
    let bytes = tests::example()?;
    let source = engine.load_pdf_from_byte_slice(&bytes, None)?;
    let output = std::env::var_os("RDF_VERIFY_PARTS").map(std::path::PathBuf::from);
    if let Some(dir) = &output {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join("Source.pdf"), &bytes)?;
    }
    for first in 0..3 {
        for last in first..3 {
            let part = extract(&bytes, first, last)?;
            if let Some(dir) = &output {
                std::fs::write(
                    dir.join(format!("Pages-{}-{}.pdf", first + 1, last + 1)),
                    &part,
                )?;
            }
            let opened = engine.load_pdf_from_byte_slice(&part, None)?;
            assert_eq!(opened.pages().len(), last - first + 1);
            for old in first..=last {
                let new = old - first;
                let src = source.pages().get(old)?;
                let dst = opened.pages().get(new)?;
                assert_eq!(src.width(), dst.width());
                assert_eq!(src.height(), dst.height());
                assert_eq!(visible_text(&src)?, visible_text(&dst)?);
                let before = draw(
                    &source,
                    Render {
                        page: old,
                        width: 400,
                    },
                )?;
                let after = draw(
                    &opened,
                    Render {
                        page: new,
                        width: 400,
                    },
                )?;
                assert!(
                    before == after,
                    "Different rendering after extracting {first}..={last}, page {old}"
                );
                let layer = text_layer(&opened, new)?;
                match old {
                    0 => assert_eq!(layer.fields.len(), 6),
                    1 => {
                        let mut targets = layer
                            .links
                            .iter()
                            .filter_map(|link| match link.target {
                                Target::Page { page, .. } => Some(page),
                                _ => None,
                            })
                            .collect::<Vec<_>>();
                        targets.sort_unstable();
                        assert_eq!(targets, (0..=last - first).collect::<Vec<_>>());
                        assert!(
                            layer
                                .links
                                .iter()
                                .any(|link| matches!(link.target, Target::Web(_)))
                        );
                    }
                    2 => assert_eq!(layer.fields.len(), 2),
                    _ => unreachable!(),
                }
            }
        }
    }
    tests::verify_merged(engine, &bytes, output.as_deref())
}
