use super::*;

type Input<'a> = (&'a [u8], &'a [Range<usize>]);

/// Rows and non-overlapping, zero-based, half-open ranges are emitted in
/// the order supplied. References are shared only within a single row.
pub(crate) fn merge(inputs: &[Input<'_>]) -> Result<Vec<u8>> {
    ensure!(!inputs.is_empty(), "請選擇至少一份 PDF");
    if let [(source, ranges)] = inputs {
        return save(select(source, ranges)?);
    }
    let mut result = Document::with_version("1.7");
    let tree = result.new_object_id();
    let mut catalog = dictionary! {"Type" => "Catalog", "Pages" => tree};
    let mut pages = Vec::new();
    let mut outlines = Vec::new();
    let mut layers = Vec::new();
    let mut fields = forms::Merged::default();
    for (index, &(source, ranges)) in inputs.iter().enumerate() {
        let mut part =
            select(source, ranges).with_context(|| format!("無法合併第 {} 份 PDF", index + 1))?;
        relocate(&mut part, result.max_id)?;
        result.max_id = part.max_id;
        if part.version > result.version {
            result.version.clone_from(&part.version);
        }
        let source_catalog = part.catalog()?;
        if let Ok(version) = source_catalog
            .get_deref(b"Version", &part)
            .and_then(Object::as_name)
            && version > result.version.as_bytes()
        {
            ensure!(version == b"2.0", "無法確認來源文件的 PDF 版本");
            result.version = String::from_utf8(version.to_vec())?;
        }
        if let Ok(groups) = source_catalog.get(b"OCProperties") {
            layers.push(groups.clone());
        }
        if !catalog.has(b"OutputIntents")
            && let Ok(profiles) = source_catalog.get(b"OutputIntents")
        {
            catalog.set("OutputIntents", profiles.clone());
        }
        if let Ok(outline) = source_catalog.get(b"Outlines") {
            outlines.push(outline.as_reference()?);
        }
        fields
            .append(&mut part)
            .with_context(|| format!("無法合併第 {} 份 PDF 的表單", index + 1))?;
        let part_pages = part.page_iter().collect::<Vec<_>>();
        for id in part_pages {
            part.get_dictionary_mut(id)?.set("Parent", tree);
            pages.push(id);
        }
        result.objects.append(&mut part.objects);
    }
    result.set_object(
        tree,
        dictionary! {
            "Type" => "Pages", "Kids" => references(&pages), "Count" => pages.len() as i64
        },
    );
    if let Some(root) = crate::bookmarks::combine_outlines(&mut result, &outlines)? {
        catalog.set("Outlines", root);
    }
    if let Some(form) = fields.finish() {
        catalog.set("AcroForm", result.add_object(form));
    }
    if let Some(groups) = combined_layers(&result, &layers)? {
        catalog.set("OCProperties", groups);
    }
    let root = result.add_object(catalog);
    result.trailer.set("Root", root);
    prune(&mut result, root, tree, &pages)?;
    save(result)
}

/// Normalize each file's layer defaults to an explicit off-list. A global
/// base state from the first file must not expose a later file's hidden layers.
fn combined_layers(pdf: &Document, sources: &[Object]) -> Result<Option<Object>> {
    match sources {
        [] => return Ok(None),
        [one] => return Ok(Some(one.clone())),
        _ => {}
    }
    let mut groups = Vec::new();
    let mut off = Vec::new();
    let mut defaults = dictionary! { "BaseState" => "ON" };
    for source in sources {
        let props = pdf.dereference(source)?.1.as_dict()?;
        let settings = pdf.get_dict_in_dict(props, b"D")?;
        let standard_intent = match settings.get_deref(b"Intent", pdf) {
            Ok(Object::Array(items)) => items
                .iter()
                .all(|item| matches!(item.as_name(), Ok(b"View"))),
            Ok(value) => matches!(value.as_name(), Ok(b"View")),
            Err(_) => !settings.has(b"Intent"),
        };
        let multiple = props.has(b"Configs")
            && !props
                .get_deref(b"Configs", pdf)
                .and_then(Object::as_array)
                .is_ok_and(Vec::is_empty);
        ensure!(
            !multiple && standard_intent,
            "無法合併含有多種顯示設定的圖層"
        );
        let row = props.get_deref(b"OCGs", pdf)?.as_array()?;
        let base = settings
            .get_deref(b"BaseState", pdf)
            .and_then(Object::as_name)
            .unwrap_or(b"ON");
        ensure!(matches!(base, b"ON" | b"OFF"), "無法判斷圖層的初始狀態");
        let mut hidden = HashSet::new();
        if base == b"OFF" {
            for group in row {
                hidden.insert(group.as_reference()?);
            }
        }
        for key in [b"ON".as_slice(), b"OFF"] {
            if let Ok(items) = settings.get_deref(key, pdf) {
                for group in items.as_array()? {
                    if key == b"ON" {
                        hidden.remove(&group.as_reference()?);
                    } else {
                        hidden.insert(group.as_reference()?);
                    }
                }
            }
        }
        for group in row {
            if hidden.contains(&group.as_reference()?) {
                off.push(group.clone());
            }
        }
        groups.extend_from_slice(row);
        for key in [b"Order".as_slice(), b"AS", b"RBGroups", b"Locked"] {
            let items = match settings.get_deref(key, pdf) {
                Ok(value) => value.as_array()?,
                Err(_) if key == b"Order" => row,
                Err(_) => continue,
            };
            if !defaults.has(key) {
                defaults.set(key, Vec::<Object>::new());
            }
            defaults
                .get_mut(key)?
                .as_array_mut()?
                .extend_from_slice(items);
        }
    }
    defaults.set("OFF", off);
    Ok(Some(Object::Dictionary(
        dictionary! { "OCGs" => groups, "D" => defaults },
    )))
}

/// Assign each row a disjoint interval of object IDs. Every reachable
/// object is already known after select(), so no secondary graph traversal
/// or order-dependent page renumbering is necessary.
fn relocate(doc: &mut Document, base: u32) -> Result<()> {
    doc.max_id = base
        .checked_add(u32::try_from(doc.objects.len())?)
        .context("合併文件的物件數量過多")?;
    let ids: HashMap<_, _> = doc
        .objects
        .keys()
        .enumerate()
        .map(|(index, &id)| (id, (base + index as u32 + 1, 0)))
        .collect();
    let mut work: Vec<_> = doc.trailer.iter_mut().map(|(_, value)| value).collect();
    work.extend(doc.objects.values_mut());
    while let Some(value) = work.pop() {
        match value {
            Object::Reference(id) => *id = *ids.get(id).context("無法對應合併後的 PDF 物件")?,
            Object::Dictionary(dict) => work.extend(dict.iter_mut().map(|(_, value)| value)),
            Object::Stream(stream) => work.extend(stream.dict.iter_mut().map(|(_, value)| value)),
            Object::Array(items) => work.extend(items),
            _ => {}
        }
    }
    doc.objects = std::mem::take(&mut doc.objects)
        .into_iter()
        .map(|(id, value)| (ids[&id], value))
        .collect();
    Ok(())
}
