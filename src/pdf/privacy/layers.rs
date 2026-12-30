//! Support the simple, deterministic page-level OCG subset. In particular,
//! never delete OCProperties alone: doing so can expose the hidden operators.
use super::Layers;
use crate::job::Job;
use anyhow::{Context, Result, ensure};
use lopdf::{
    Dictionary, Document, Object, ObjectId, Stream,
    content::{Content, Operation},
};
use std::collections::{HashMap, HashSet};

type Groups = HashMap<ObjectId, bool>;
const COMPLEX: &str = "含有條件式、共用或巢狀圖層，無法確認顯示狀態。此項會保留。";
const CONTENT: &str = "頁面有不支援的圖層內容或資源。此項會保留。";
const PAGE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Features {
    groups: usize,
    observed: bool,
    complex: bool,
}

impl Features {
    pub(super) fn observe(&mut self, d: &Dictionary) {
        self.groups += usize::from(d.has_type(b"OCG"));
        let condition = d.has_type(b"OCMD")
            || d.has(b"OC")
            || matches!(d.get(b"S").and_then(Object::as_name), Ok(b"SetOCGState"));
        self.observed |= condition || d.has(b"OCProperties") || d.has_type(b"OCG");
        self.complex |= condition || (d.has_type(b"Pages") && d.has(b"Resources"));
    }
}

fn groups(pdf: &Document) -> Result<Groups> {
    let properties = pdf.catalog()?.get_deref(b"OCProperties", pdf)?.as_dict()?;
    let config = properties.get_deref(b"D", pdf)?.as_dict()?;
    ensure!(
        !config.has(b"AS") && !config.has(b"Intent") && !properties.has(b"Configs"),
        COMPLEX
    );
    let default = match config.get(b"BaseState") {
        Err(_) => true,
        Ok(value) => match value.as_name()? {
            b"ON" => true,
            b"OFF" => false,
            _ => anyhow::bail!(COMPLEX),
        },
    };
    let mut groups = Groups::new();
    for item in properties.get_deref(b"OCGs", pdf)?.as_array()? {
        let id = item.as_reference()?;
        let group = pdf.get_dictionary(id)?;
        ensure!(
            group.has_type(b"OCG")
                && !group.has(b"Usage")
                && (!group.has(b"Intent") || group.get(b"Intent")?.as_name()? == b"View")
                && groups.insert(id, default).is_none(),
            COMPLEX
        );
    }
    ensure!(!groups.is_empty(), COMPLEX);
    let mut overridden = HashSet::new();
    for (key, visible) in [("ON", true), ("OFF", false)] {
        if config.has(key.as_bytes()) {
            for item in config.get_deref(key.as_bytes(), pdf)?.as_array()? {
                let id = item.as_reference()?;
                ensure!(overridden.insert(id), COMPLEX);
                *groups.get_mut(&id).context(COMPLEX)? = visible;
            }
        }
    }
    Ok(groups)
}

pub(super) fn inspect(pdf: &Document, features: Features, job: &Job) -> Result<Layers> {
    if !features.observed {
        return Ok(Layers::default());
    }
    let mut result = Layers {
        total: features.groups,
        hidden: 0,
        unsupported: Some(COMPLEX),
    };
    let Ok(groups) = groups(pdf) else {
        return Ok(result);
    };
    result.hidden = groups.values().filter(|&&visible| !visible).count();
    if features.complex || groups.len() != features.groups {
        return Ok(result);
    }
    result.unsupported = None;
    if result.hidden != 0 {
        for id in pdf.get_pages().into_values() {
            job.check()?;
            if page(pdf, id, &groups, job).is_err() {
                job.check()?;
                result.unsupported = Some(CONTENT);
                break;
            }
        }
    }
    Ok(result)
}

fn optional_dict(parent: &Dictionary, key: &[u8], pdf: &Document) -> Result<Dictionary> {
    if parent.has(key) {
        Ok(parent.get_deref(key, pdf)?.as_dict()?.clone())
    } else {
        Ok(Dictionary::new())
    }
}

struct CleanPage {
    resources: Dictionary,
    removed_images: Vec<ObjectId>,
    changed: Option<Vec<u8>>,
}

type Resource = (&'static str, Vec<u8>);

fn track(op: &Operation, resources: &mut HashSet<Resource>) -> Result<()> {
    let key = match op.operator.as_str() {
        "Do" => "XObject",
        "Tf" => "Font",
        "gs" => "ExtGState",
        "sh" => "Shading",
        "cs" | "CS" => "ColorSpace",
        "scn" | "SCN" => {
            if let Some(Object::Name(name)) = op.operands.last() {
                resources.insert(("Pattern", name.clone()));
            }
            return Ok(());
        }
        "BDC" | "DP" => {
            if let Some(Object::Name(name)) = op.operands.get(1) {
                resources.insert(("Properties", name.clone()));
            }
            return Ok(());
        }
        _ => return Ok(()),
    };
    let name = op.operands.first().context(CONTENT)?.as_name()?;
    if key != "ColorSpace"
        || !matches!(
            name,
            b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK" | b"Pattern"
        )
    {
        resources.insert((key, name.to_vec()));
    }
    Ok(())
}

fn page(pdf: &Document, id: ObjectId, groups: &Groups, job: &Job) -> Result<CleanPage> {
    let dict = pdf.get_dictionary(id)?;
    let mut resources = optional_dict(dict, b"Resources", pdf)?;
    let mut properties = optional_dict(&resources, b"Properties", pdf)?;
    let mut names = HashMap::new();
    for (name, item) in properties.iter() {
        if let Ok(id) = item.as_reference()
            && let Some(&visible) = groups.get(&id)
        {
            names.insert(name.clone(), visible);
        }
    }
    for name in names.keys() {
        properties.remove(name);
    }
    if !names.is_empty() {
        resources.set("Properties", properties);
    }
    for (_, item) in optional_dict(&resources, b"XObject", pdf)?.iter() {
        let stream = pdf.dereference(item)?.1.as_stream()?;
        ensure!(
            matches!(
                stream.dict.get(b"Subtype").and_then(Object::as_name),
                Ok(b"Image")
            ),
            CONTENT
        );
    }
    // Use strict decoding: falling back to compressed bytes would hide errors.
    let mut bytes = Vec::new();
    let ids = pdf.get_page_contents(id);
    if dict.has(b"Contents") && ids.is_empty() {
        ensure!(
            dict.get_deref(b"Contents", pdf)?.as_array()?.is_empty(),
            CONTENT
        );
    }
    for stream in ids {
        job.check()?;
        let stream = pdf.get_object(stream)?.as_stream()?;
        let remaining = PAGE_BYTES.saturating_sub(bytes.len());
        let part = stream.get_plain_content_with_limit(remaining)?;
        ensure!(part.len() < remaining, CONTENT);
        bytes.extend(part);
        bytes.push(b'\n');
    }
    let mut stack = Vec::new();
    let mut keep = true;
    let mut changed = false;
    let mut output = Vec::new();
    let mut hidden = HashSet::new();
    let mut visible = HashSet::new();
    let operations = Content::decode_strict(&bytes)?.operations;
    ensure!(operations.len() <= 300_000, CONTENT);
    for op in operations {
        job.check()?;
        match op.operator.as_str() {
            "BDC" | "BMC" => {
                let is_layer = op.operands.first().context(CONTENT)?.as_name()? == b"OC";
                stack.push((keep, is_layer));
                if is_layer {
                    ensure!(op.operator == "BDC" && op.operands.len() == 2, CONTENT);
                    let name = op.operands[1].as_name()?;
                    keep &= *names.get(name).context(CONTENT)?;
                    changed = true;
                    continue;
                }
            }
            "EMC" => {
                let (outer, is_layer) = stack.pop().context(CONTENT)?;
                keep = outer;
                if is_layer {
                    continue;
                }
            }
            "BI" | "ID" | "EI" => anyhow::bail!(CONTENT),
            _ => {}
        }
        if keep {
            track(&op, &mut visible)?;
            output.push(op);
        } else {
            track(&op, &mut hidden)?;
        }
    }
    ensure!(stack.is_empty(), CONTENT);
    // Never leave a removed image available through an unused resource name.
    let mut erase: HashMap<_, Vec<_>> = HashMap::new();
    for (key, name) in hidden.difference(&visible) {
        erase.entry(*key).or_default().push(name);
    }
    let mut removed_images = Vec::new();
    for (key, names) in erase {
        let mut entries = optional_dict(&resources, key.as_bytes(), pdf)?;
        for name in names {
            let target = entries.remove(name).context(CONTENT)?;
            if key == "XObject" {
                removed_images.push(target.as_reference()?);
            }
        }
        resources.set(key, entries);
    }
    Ok(CleanPage {
        resources,
        removed_images,
        changed: if changed {
            Some(Content { operations: output }.encode()?)
        } else {
            None
        },
    })
}

pub(super) fn flatten(
    pdf: &mut Document,
    removed: &mut HashSet<ObjectId>,
    job: &Job,
) -> Result<()> {
    let groups = groups(pdf)?;
    for id in pdf.get_pages().into_values() {
        job.check()?;
        let clean = page(pdf, id, &groups, job)?;
        removed.extend(clean.removed_images);
        if let Some(bytes) = clean.changed {
            removed.extend(pdf.get_page_contents(id));
            let mut stream = Stream::new(Dictionary::new(), bytes);
            stream.compress()?;
            let content = pdf.add_object(stream);
            pdf.get_dictionary_mut(id)?.set("Contents", content);
        }
        pdf.get_dictionary_mut(id)?
            .set("Resources", clean.resources);
    }
    removed.extend(groups.into_keys());
    pdf.catalog_mut()?.remove(b"OCProperties");
    Ok(())
}
