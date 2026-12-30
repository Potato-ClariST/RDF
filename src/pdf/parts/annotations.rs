use super::*;

/// Process /Annots before traversing the form. A widget can legitimately
/// omit /P, and several widgets on different sheets can share one field.
pub(super) fn select(
    pdf: &mut Document,
    pages: &[ObjectId],
    targets: &destinations::Targets<'_>,
) -> Result<HashSet<ObjectId>> {
    let mut kept = HashSet::new();
    let mut widgets = HashSet::new();
    for &page in pages {
        let sheet = pdf.get_dictionary(page)?;
        if !sheet.has(b"Annots") {
            continue;
        }
        let items = match sheet.get_deref(b"Annots", pdf)? {
            Object::Null => Vec::new(),
            array => array.as_array()?.clone(),
        };
        let mut ids = Vec::new();
        for item in items {
            let (id, value) = pdf.dereference(&item)?;
            if matches!(value, Object::Null) {
                continue;
            }
            let mut annot = value.as_dict()?.clone();
            let kind = annot.get_deref(b"Subtype", pdf)?.as_name()?.to_owned();
            if !targets.retain(pdf, &mut annot) && kind == b"Link" {
                continue;
            }
            let id = id.unwrap_or_else(|| pdf.new_object_id());
            ensure!(kept.insert(id), "註解重複出現在多個位置");
            if kind == b"Widget" {
                widgets.insert(id);
            } else if kind != b"Popup" {
                annot.remove(b"Parent");
            }
            annot.remove(b"StructParent");
            annot.set("P", page);
            pdf.set_object(id, annot);
            ids.push(id);
        }
        let sheet = pdf.get_dictionary_mut(page)?;
        if ids.is_empty() {
            sheet.remove(b"Annots");
        } else {
            sheet.set("Annots", references(&ids));
        }
    }
    // Resolve reply relationships only once every selected page has been
    // seen. Replies whose parent was excluded become standalone comments.
    for &id in &kept {
        let annot = pdf.get_dictionary_mut(id)?;
        for key in [b"IRT".as_slice(), b"Popup", b"Parent"] {
            if key == b"Parent" && widgets.contains(&id) {
                continue;
            }
            if let Ok(obj) = annot.get(key)
                && !obj
                    .as_reference()
                    .is_ok_and(|target| kept.contains(&target))
            {
                annot.remove(key);
                if key == b"IRT" {
                    annot.remove(b"RT");
                }
            }
        }
    }
    Ok(widgets)
}
