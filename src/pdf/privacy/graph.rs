use super::{Choices, History, Stats, layers};
use crate::job::Job;
use anyhow::{Context, Result, ensure};
use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectId, StringFormat, xref::XrefType};
use std::collections::{HashMap, HashSet};

const FILE_LIMIT: usize = 256 * 1024 * 1024;
const STREAM_LIMIT: usize = 64 * 1024 * 1024;

fn container(object: &Object) -> bool {
    matches!(object.type_name(), Ok(b"ObjStm" | b"XRef"))
}

fn signed(dict: &Dictionary) -> bool {
    dict.has_type(b"Sig")
        || dict.has_type(b"DocTimeStamp")
        || (dict.has(b"ByteRange") && dict.has(b"Contents"))
}

fn visit<'a>(
    objects: impl IntoIterator<Item = &'a Object>,
    mut f: impl FnMut(&'a Dictionary) -> Result<()>,
) -> Result<()> {
    let mut work = Vec::new();
    for object in objects {
        work.push(object);
        while let Some(item) = work.pop() {
            let dict = match item {
                Object::Array(items) => {
                    work.extend(items);
                    continue;
                }
                Object::Dictionary(dict) => dict,
                Object::Stream(stream) => &stream.dict,
                _ => continue,
            };
            f(dict)?;
            work.extend(dict.iter().map(|(_, o)| o));
        }
    }
    Ok(())
}

// Walk from the trailer (including Info) and keep each referenced object once.
// A dangling reference makes complete inspection impossible. Do not guess.
fn referenced<'a>(
    pdf: &'a Document,
    mut work: Vec<&'a Object>,
    job: &Job,
) -> Result<HashSet<ObjectId>> {
    let mut seen = HashSet::new();
    while let Some(item) = work.pop() {
        match item {
            Object::Reference(id) if seen.insert(*id) => {
                job.check()?;
                let target = pdf
                    .objects
                    .get(id)
                    .context("文件有無效的物件參照，無法完整檢查")?;
                ensure!(!container(target), "無法安全重寫含有共用索引資料的 PDF");
                work.push(target);
            }
            Object::Array(items) => work.extend(items),
            Object::Dictionary(d) => work.extend(d.iter().map(|(_, o)| o)),
            Object::Stream(s) => work.extend(s.dict.iter().map(|(_, o)| o)),
            _ => {}
        }
    }
    Ok(seen)
}

fn prune(pdf: &mut Document, job: &Job) -> Result<(usize, usize)> {
    let seen = referenced(pdf, pdf.trailer.iter().map(|(_, o)| o).collect(), job)?;
    let (mut count, mut streams) = (0, 0);
    pdf.objects.retain(|id, object| {
        if seen.contains(id) {
            return true;
        }
        if !container(object) {
            count += 1;
            streams += usize::from(matches!(object, Object::Stream(_)));
        }
        false
    });
    pdf.max_id = pdf
        .objects
        .keys()
        .next_back()
        .context("PDF 沒有可用的文件內容")?
        .0;
    ensure!(pdf.max_id < 10_000_000, "PDF 物件索引過大，無法安全重寫");
    Ok((count, streams))
}

pub(super) fn inspect(bytes: &[u8], history: History, job: &Job) -> Result<(Document, Stats)> {
    job.check()?;
    ensure!(bytes.len() <= FILE_LIMIT, "檢查上限為 256 MiB");
    let mut pdf = Document::load_mem_with_options(
        bytes,
        LoadOptions {
            strict: true,
            max_decompressed_size: Some(STREAM_LIMIT),
            ..Default::default()
        },
    )
    .map_err(|_| anyhow::anyhow!("無法完整檢查物件結構，未建立副本"))?;
    job.check()?;
    ensure!(
        !pdf.is_encrypted() && pdf.encryption_state.is_none() && !pdf.trailer.has(b"Encrypt"),
        "受保護的文件不能清理"
    );
    // Refuse signatures even if the form field is absent from AcroForm.
    visit(pdf.objects.values(), |d| {
        job.check()?;
        ensure!(!signed(d), "已簽署的文件不能清理");
        Ok(())
    })?;
    pdf.trailer.remove(b"Prev");
    pdf.trailer.remove(b"XRefStm");
    if pdf.trailer.has_type(b"XRef") {
        for key in [
            "Type",
            "W",
            "Index",
            "Length",
            "Filter",
            "DecodeParms",
            "DL",
        ] {
            pdf.trailer.remove(key.as_bytes());
        }
    }
    let (unreachable, streams) = prune(&mut pdf, job)?;
    let mut stats = Stats {
        properties: pdf.trailer.has(b"Info") || pdf.trailer.has(b"ID"),
        history,
        unreachable,
        streams,
        ..Stats::default()
    };
    let mut layer_features = layers::Features::default();
    let mut attachment_specs = 0;
    let mut metadata_links = 0;
    let mut file_links = 0;
    visit(pdf.objects.values(), |d| {
        job.check()?;
        layer_features.observe(d);
        if d.has_type(b"Metadata") {
            stats.metadata += 1;
        }
        if d.has(b"Metadata") {
            metadata_links += 1;
            if !d
                .get_deref(b"Metadata", &pdf)
                .and_then(Object::as_stream)
                .is_ok_and(|s| {
                    s.dict.has_type(b"Metadata")
                        || matches!(s.dict.get(b"Subtype").and_then(Object::as_name), Ok(b"XML"))
                })
            {
                stats.metadata_issue = Some("中繼資料格式無法辨識。此項會保留。");
            }
        }
        if d.has_type(b"EmbeddedFile") {
            stats.attachments += 1;
        }
        if d.has(b"EF") {
            attachment_specs += 1;
        }
        if d.has(b"EmbeddedFiles") || d.has(b"AF") {
            file_links += 1;
        }
        if matches!(
            d.get(b"Subtype").and_then(Object::as_name),
            Ok(b"FileAttachment")
        ) {
            stats.attachment_icons += 1;
        }
        if d.has(b"Collection")
            || matches!(d.get(b"S").and_then(Object::as_name), Ok(b"GoToE"))
            || (d.has(b"AF") && d.get_deref(b"AF", &pdf).and_then(Object::as_array).is_err())
        {
            stats.attachment_issue = Some("含有檔案組合、內嵌跳轉或特殊附件關聯。此項會保留。");
        }
        Ok(())
    })?;
    stats.attachments = stats
        .attachments
        .max(attachment_specs)
        .max(usize::from(file_links != 0));
    if stats.metadata > metadata_links {
        stats.metadata_issue = Some("中繼資料有非標準的引用。此項會保留。");
    }
    stats.metadata = stats.metadata.max(metadata_links);
    stats.layers = layers::inspect(&pdf, layer_features, job)?;
    job.check()?;
    Ok((pdf, stats))
}

fn remove_icons(pdf: &mut Document, removed: &mut HashSet<ObjectId>, job: &Job) -> Result<()> {
    for page in pdf.get_pages().into_values() {
        job.check()?;
        let dict = pdf.get_dictionary(page)?;
        if !dict.has(b"Annots") {
            continue;
        }
        let annots = dict.get_deref(b"Annots", pdf)?.as_array()?;
        let mut remove = HashSet::new();
        let mut work = Vec::new();
        let mut children: HashMap<ObjectId, Vec<usize>> = HashMap::new();
        for (index, annot) in annots.iter().enumerate() {
            let d = pdf.dereference(annot)?.1.as_dict()?;
            if matches!(
                d.get(b"Subtype").and_then(Object::as_name),
                Ok(b"FileAttachment")
            ) {
                work.push(index);
            }
            if let Ok(id) = d.get(b"IRT").and_then(Object::as_reference) {
                children.entry(id).or_default().push(index);
            }
            if matches!(d.get(b"Subtype").and_then(Object::as_name), Ok(b"Popup"))
                && let Ok(id) = d.get(b"Parent").and_then(Object::as_reference)
            {
                children.entry(id).or_default().push(index);
            }
        }
        while let Some(index) = work.pop() {
            if remove.insert(index)
                && let Ok(id) = annots[index].as_reference()
            {
                removed.insert(id);
                if let Some(list) = children.remove(&id) {
                    work.extend(list);
                }
            }
        }
        if !remove.is_empty() {
            let retained: Vec<_> = annots
                .iter()
                .enumerate()
                .filter(|(i, _)| !remove.contains(i))
                .map(|(_, annot)| annot.clone())
                .collect();
            pdf.get_dictionary_mut(page)?.set("Annots", retained);
        }
    }
    Ok(())
}

fn remove_references(pdf: &mut Document, choices: Choices, job: &Job) -> Result<HashSet<ObjectId>> {
    // Remember all indirect objects in selected branches, including untyped
    // embedded streams, string objects and nested name-tree nodes. If a second
    // path still reaches one after cleanup the export must be rejected.
    let mut roots = Vec::new();
    if choices.properties {
        roots.extend(pdf.trailer.get(b"Info"));
        roots.extend(pdf.trailer.get(b"ID"));
    }
    if choices.metadata || choices.attachments {
        visit(pdf.objects.values(), |d| {
            job.check()?;
            if choices.metadata {
                roots.extend(d.get(b"Metadata"));
            }
            if choices.attachments {
                roots.extend(d.get(b"EmbeddedFiles"));
                roots.extend(d.get(b"EF"));
                roots.extend(d.get(b"AF"));
                if matches!(
                    d.get(b"Subtype").and_then(Object::as_name),
                    Ok(b"FileAttachment")
                ) {
                    roots.extend(d.get(b"FS"));
                }
            }
            Ok(())
        })?;
    }
    let mut removed = referenced(pdf, roots, job)?;
    if choices.properties {
        pdf.trailer.remove(b"Info");
        pdf.trailer.remove(b"ID");
    }
    if choices.attachments {
        remove_icons(pdf, &mut removed, job)?;
        if pdf.catalog()?.has(b"Names") {
            let mut names = pdf.catalog()?.get_deref(b"Names", pdf)?.as_dict()?.clone();
            if names.has(b"EmbeddedFiles") {
                names.remove(b"EmbeddedFiles");
                pdf.catalog_mut()?.set("Names", names);
            }
        }
    }
    if choices.attachments || choices.metadata {
        let mut work = Vec::new();
        for object in pdf.objects.values_mut() {
            job.check()?;
            work.push(object);
            while let Some(item) = work.pop() {
                let d = match item {
                    Object::Array(items) => {
                        work.extend(items);
                        continue;
                    }
                    Object::Dictionary(d) => d,
                    Object::Stream(s) => &mut s.dict,
                    _ => continue,
                };
                if choices.metadata {
                    d.remove(b"Metadata");
                }
                if choices.attachments {
                    d.remove(b"AF");
                }
                work.extend(d.iter_mut().map(|(_, o)| o));
            }
        }
    }
    Ok(removed)
}

pub(super) fn rewrite(mut pdf: Document, choices: Choices, job: &Job) -> Result<Vec<u8>> {
    job.check()?;
    let mut removed = remove_references(&mut pdf, choices, job)?;
    if choices.layers {
        layers::flatten(&mut pdf, &mut removed, job)?;
    }
    prune(&mut pdf, job)?;
    ensure!(
        removed.iter().all(|id| !pdf.objects.contains_key(id)),
        "所選內容仍由其他項目共用，無法安全移除。請取消該項或檢查來源文件。"
    );
    // Write a single fresh cross-reference table. Never copy older object
    // streams, linearization data, comments or an incremental file prefix.
    pdf.reference_table.cross_reference_type = XrefType::CrossReferenceTable;
    pdf.binary_mark = Document::new().binary_mark;
    if let Ok(Object::Array(values)) = pdf.trailer.get_mut(b"ID") {
        for item in values {
            if let Object::String(_, format) = item {
                *format = StringFormat::Hexadecimal;
            }
        }
    }
    let mut bytes = Vec::new();
    job.check()?;
    pdf.save_to(&mut bytes).context("無法重寫清理副本")?;
    ensure!(bytes.len() <= FILE_LIMIT, "輸出超過 256 MiB，未建立副本");
    job.check()?;
    Ok(bytes)
}
