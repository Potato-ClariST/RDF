use super::*;

/// Resolve local targets to original page references before replacing the
/// catalog. Named destinations can then never collide across merged files.
pub(super) struct Targets<'a> {
    pages: &'a [ObjectId],
    selected: HashSet<ObjectId>,
    named: HashMap<Vec<u8>, Object>,
    legacy: HashMap<Vec<u8>, Object>,
}

impl<'a> Targets<'a> {
    pub(super) fn read(
        pdf: &Document,
        pages: &'a [ObjectId],
        selected: &[ObjectId],
    ) -> Result<Self> {
        let mut targets = Self {
            pages,
            selected: selected.iter().copied().collect(),
            named: HashMap::new(),
            legacy: HashMap::new(),
        };
        let catalog = pdf.catalog()?;
        if let Ok(legacy) = pdf.get_dict_in_dict(catalog, b"Dests") {
            for (name, value) in legacy.iter() {
                targets.legacy.insert(name.clone(), value.clone());
            }
        }
        let mut stack = Vec::new();
        if let Ok(names) = pdf.get_dict_in_dict(catalog, b"Names")
            && let Ok(tree) = names.get(b"Dests")
        {
            stack.push(tree);
        }
        let mut seen = HashSet::new();
        while let Some(node) = stack.pop() {
            let (id, value) = pdf.dereference(node)?;
            if let Some(id) = id {
                ensure!(seen.insert(id), "指定目的地包含循環或重複項目");
            }
            let dict = value.as_dict()?;
            if let Ok(kids) = dict.get_deref(b"Kids", pdf) {
                stack.extend(kids.as_array()?);
            }
            if let Ok(pairs) = dict.get_deref(b"Names", pdf) {
                let (pairs, rest) = pairs.as_array()?.as_chunks::<2>();
                ensure!(rest.is_empty(), "指定目的地清單不完整");
                for [name, destination] in pairs {
                    let key = pdf.dereference(name)?.1.as_str()?;
                    targets.named.insert(key.to_vec(), destination.clone());
                }
            }
        }
        Ok(targets)
    }

    fn resolve(&self, pdf: &Document, raw: &Object) -> Option<Vec<Object>> {
        let value = match pdf.dereference(raw).ok()?.1 {
            Object::String(name, _) => self.named.get(name)?,
            Object::Name(name) => self.legacy.get(name)?,
            direct => direct,
        };
        let value = match pdf.dereference(value).ok()?.1 {
            Object::Dictionary(dict) => dict.get_deref(b"D", pdf).ok()?,
            direct => direct,
        };
        let mut dest = value.as_array().ok()?.clone();
        let page = match dest.first()? {
            Object::Reference(id) => *id,
            Object::Integer(n) => *self.pages.get(usize::try_from(*n).ok()?)?,
            _ => return None,
        };
        if dest.len() < 2 || !self.selected.contains(&page) {
            return None;
        }
        dest[0] = Object::Reference(page);
        Some(dest)
    }

    /// Keep explicit page jumps and web links. Never leave an old /Next
    /// chain or /AA pointing back to pages outside the selected range.
    pub(super) fn retain(&self, pdf: &Document, node: &mut Dictionary) -> bool {
        node.remove(b"AA");
        let action = node.remove(b"A");
        let dest = if let Some(dest) = node.remove(b"Dest") {
            self.resolve(pdf, &dest)
        } else if let Some(action) = action {
            let Ok((_, Object::Dictionary(action))) = pdf.dereference(&action) else {
                return false;
            };
            match action.get_deref(b"S", pdf).and_then(Object::as_name) {
                Ok(b"GoTo") => action.get(b"D").ok().and_then(|d| self.resolve(pdf, d)),
                Ok(b"URI") if action.has(b"URI") => {
                    let mut link = copy_keys(action, &[b"URI", b"IsMap"]);
                    link.set("S", "URI");
                    node.set("A", link);
                    return true;
                }
                _ => None,
            }
        } else {
            return true;
        };
        if let Some(dest) = dest {
            node.set("Dest", dest);
            true
        } else {
            false
        }
    }
}
