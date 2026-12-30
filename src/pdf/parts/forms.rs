use super::*;

fn ids(pdf: &Document, dict: &Dictionary, key: &[u8]) -> Result<Vec<ObjectId>> {
    let Ok(value) = dict.get(key) else {
        return Ok(Vec::new());
    };
    match pdf.dereference(value)?.1 {
        Object::Null => Ok(Vec::new()),
        array => Ok(array
            .as_array()?
            .iter()
            .map(Object::as_reference)
            .collect::<lopdf::Result<_>>()?),
    }
}

/// Rebuild /Fields and /Kids from the surviving widget leaves, preserving
/// the original ordering, shared parents, inherited values and appearances.
pub(super) fn select(pdf: &mut Document, widgets: HashSet<ObjectId>) -> Result<Option<ObjectId>> {
    let catalog = pdf.catalog()?;
    let Ok(form) = pdf.get_dict_in_dict(catalog, b"AcroForm") else {
        ensure!(widgets.is_empty(), "找不到表單欄位清單");
        return Ok(None);
    };
    ensure!(!form.has(b"XFA"), "無法分割含有 XFA 動態表單的文件");
    if widgets.is_empty() {
        return Ok(None);
    }
    let mut result = copy_keys(form, &[b"NeedAppearances", b"DR", b"DA", b"Q"]);
    let mut roots = ids(pdf, form, b"Fields")?;
    let mut calculations = ids(pdf, form, b"CO")?;
    let mut nodes = Vec::new();
    let mut seen = HashSet::new();
    let mut work: Vec<_> = roots.iter().map(|&id| (id, None)).collect();
    while let Some((id, parent)) = work.pop() {
        ensure!(seen.insert(id), "PDF 表單包含循環或重複欄位");
        let children = ids(pdf, pdf.get_dictionary(id)?, b"Kids")?;
        work.extend(children.iter().map(|&child| (child, Some(id))));
        nodes.push((id, parent, children));
    }
    ensure!(widgets.is_subset(&seen), "無法確認所有選取欄位的表單結構");
    let mut kept = widgets;
    for (id, parent, original) in nodes.into_iter().rev() {
        let children: Vec<_> = original
            .iter()
            .copied()
            .filter(|child| kept.contains(child))
            .collect();
        if children.is_empty() && !kept.contains(&id) {
            continue;
        }
        if children.len() < original.len()
            && matches!(
                pdf.get_dictionary(id)?
                    .get_deref(b"FT", pdf)
                    .and_then(Object::as_name),
                Ok(b"Btn")
            )
        {
            trim_buttons(pdf, id, &original, &kept)?;
        }
        let node = pdf.get_dictionary_mut(id)?;
        node.remove(b"AA");
        node.remove(b"Parent");
        if let Some(parent) = parent {
            node.set("Parent", parent);
        }
        if !kept.contains(&id) {
            node.remove(b"P");
            node.remove(b"A");
        }
        if children.is_empty() {
            node.remove(b"Kids");
        } else {
            node.set("Kids", references(&children));
        }
        kept.insert(id);
    }
    roots.retain(|id| kept.contains(id));
    result.set("Fields", references(&roots));
    calculations.retain(|id| kept.contains(id));
    if !calculations.is_empty() {
        result.set("CO", references(&calculations));
    }
    Ok(Some(pdf.add_object(result)))
}

// Button /Opt entries correspond to widget order. A removed widget may
// also be the only one with the current or default on-state.
fn trim_buttons(
    pdf: &mut Document,
    id: ObjectId,
    original: &[ObjectId],
    kept: &HashSet<ObjectId>,
) -> Result<()> {
    let mut field = pdf.get_dictionary(id)?.clone();
    if let Ok(options) = field.get_deref(b"Opt", pdf) {
        let items = options.as_array()?;
        ensure!(
            items.len() == original.len(),
            "無法確認按鈕與選項的對應關係"
        );
        let kept_options = original
            .iter()
            .zip(items)
            .filter(|(child, _)| kept.contains(*child))
            .map(|(_, item)| item.clone())
            .collect::<Vec<_>>();
        field.set("Opt", kept_options);
    }
    for key in [b"V".as_slice(), b"DV"] {
        let Ok(value) = field.get_deref(key, pdf).and_then(Object::as_name) else {
            continue;
        };
        let supports_value = |child: &ObjectId| {
            let Ok(widget) = pdf.get_dictionary(*child) else {
                return false;
            };
            widget.get_deref(b"AS", pdf).and_then(Object::as_name).ok() == Some(value)
                || pdf
                    .get_dict_in_dict(widget, b"AP")
                    .and_then(|ap| pdf.get_dict_in_dict(ap, b"N"))
                    .is_ok_and(|normal| normal.has(value))
        };
        if value != b"Off"
            && !original
                .iter()
                .filter(|child| kept.contains(*child))
                .any(supports_value)
        {
            field.set(key, "Off");
        }
    }
    pdf.set_object(id, field);
    Ok(())
}

#[derive(Default)]
pub(super) struct Merged {
    fields: Vec<ObjectId>,
    calculations: Vec<ObjectId>,
    names: HashSet<String>,
    resources: Dictionary,
    appearance: Option<Object>,
    need_appearances: bool,
}

impl Merged {
    pub(super) fn append(&mut self, pdf: &mut Document) -> Result<()> {
        let Ok(form) = pdf.get_dict_in_dict(pdf.catalog()?, b"AcroForm") else {
            return Ok(());
        };
        let fields = ids(pdf, form, b"Fields")?;
        self.calculations.extend(ids(pdf, form, b"CO")?);
        self.need_appearances |= matches!(
            form.get_deref(b"NeedAppearances", pdf),
            Ok(Object::Boolean(true))
        );
        let renamed = merge_resources(pdf, form, &mut self.resources)?;
        let default = form.get_deref(b"DA", pdf).ok().cloned();
        let alignment = form.get_deref(b"Q", pdf).ok().cloned();
        for &id in &fields {
            let field = pdf.get_dictionary(id)?;
            let original = field
                .get_deref(b"T", pdf)
                .ok()
                .map(lopdf::decode_text_string)
                .transpose()?;
            let base = original
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("Field");
            let mut name = base.to_owned();
            let mut number = 2;
            while !self.names.insert(name.clone()) {
                name = format!("{base} ({number})");
                number += 1;
            }
            let field = pdf.get_dictionary_mut(id)?;
            if original.as_ref() != Some(&name) {
                field.set("T", lopdf::text_string(&name));
            }
            // A merged PDF has only one /AcroForm. Materialize each source's
            // inherited defaults before moving the fields under the new root.
            if !field.has(b"DA")
                && let Some(value) = &default
            {
                field.set("DA", value.clone());
            }
            if !field.has(b"Q")
                && let Some(value) = &alignment
            {
                field.set("Q", value.clone());
            }
        }
        if !renamed.is_empty() {
            let mut updates = Vec::new();
            for (&id, obj) in &pdf.objects {
                if let Ok(dict) = obj.as_dict()
                    && let Ok(value) = dict.get_deref(b"DA", pdf)
                {
                    updates.push((id, rewrite(value, &renamed)?));
                }
            }
            for (id, value) in updates {
                pdf.get_dictionary_mut(id)?.set("DA", value);
            }
        }
        if self.appearance.is_none() {
            self.appearance = pdf
                .get_dict_in_dict(pdf.catalog()?, b"AcroForm")?
                .get(b"DA")
                .ok()
                .cloned();
        }
        self.fields.extend(fields);
        Ok(())
    }

    pub(super) fn finish(self) -> Option<Dictionary> {
        if self.fields.is_empty() {
            return None;
        }
        let mut form = dictionary! { "Fields" => references(&self.fields) };
        if !self.calculations.is_empty() {
            form.set("CO", references(&self.calculations));
        }
        if self.need_appearances {
            form.set("NeedAppearances", true);
        }
        if !self.resources.is_empty() {
            form.set("DR", self.resources);
        }
        if let Some(da) = self.appearance {
            form.set("DA", da);
        }
        Some(form)
    }
}

type Renames = HashMap<Vec<u8>, HashMap<Vec<u8>, Vec<u8>>>;

/// Resource names are local to the source form, unlike names inside an
/// appearance XObject's own resource dictionary. Rename collisions only in
/// the document-wide /DR and the /DA programs that reference it.
fn merge_resources(
    pdf: &Document,
    form: &Dictionary,
    resources: &mut Dictionary,
) -> Result<Renames> {
    let mut renamed = Renames::new();
    let Ok(source) = pdf.get_dict_in_dict(form, b"DR") else {
        return Ok(renamed);
    };
    for (category, group) in source.iter() {
        let group = pdf.dereference(group)?.1;
        if category == b"ProcSet" {
            if !resources.has(category) {
                resources.set(category.clone(), Vec::<Object>::new());
            }
            let items = resources.get_mut(category)?.as_array_mut()?;
            for item in group.as_array()? {
                if !items.contains(item) {
                    items.push(item.clone());
                }
            }
            continue;
        }
        if !resources.has(category) {
            resources.set(category.clone(), Dictionary::new());
        }
        let merged = resources.get_mut(category)?.as_dict_mut()?;
        let entries = group.as_dict()?;
        for (source_name, value) in entries.iter() {
            let mut name = source_name.clone();
            if merged.has(&name) {
                let mut suffix = 2;
                loop {
                    name = [source_name.as_slice(), format!("_{suffix}").as_bytes()].concat();
                    if !merged.has(&name) && !entries.has(&name) {
                        break;
                    }
                    suffix += 1;
                }
                renamed
                    .entry(category.clone())
                    .or_default()
                    .insert(source_name.clone(), name.clone());
            }
            merged.set(name, value.clone());
        }
    }
    Ok(renamed)
}

fn rewrite(value: &Object, renamed: &Renames) -> Result<Object> {
    let mut content = lopdf::content::Content::decode_strict(value.as_str()?)
        .context("無法辨認欄位的字型或外觀設定")?;
    for operation in &mut content.operations {
        let category: &[u8] = match operation.operator.as_str() {
            "Tf" => b"Font",
            "gs" => b"ExtGState",
            "cs" | "CS" => b"ColorSpace",
            "scn" | "SCN" => b"Pattern",
            "sh" => b"Shading",
            "Do" => b"XObject",
            _ => continue,
        };
        if let Some(map) = renamed.get(category) {
            for operand in &mut operation.operands {
                if let Object::Name(name) = operand
                    && let Some(new_name) = map.get(name)
                {
                    name.clone_from(new_name);
                }
            }
        }
    }
    Ok(Object::string_literal(content.encode()?))
}
