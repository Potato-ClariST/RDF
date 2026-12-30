use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, ensure};
use lopdf::{Dictionary, Document, Object, ObjectId, decode_text_string, dictionary, text_string};

pub enum BookmarkEdit {
    Add(String),
    Rename {
        index: usize,
        original: String,
        title: String,
    },
    Update {
        index: usize,
        original: String,
        operation: BookmarkOperation,
    },
}

#[derive(Clone, Copy)]
pub enum BookmarkOperation {
    Remove,
    Up,
    Down,
    Indent,
    Outdent,
    SetDestination,
}

pub fn edit(bytes: &[u8], page: i32, edit: BookmarkEdit) -> Result<Vec<u8>> {
    let mut pdf = Document::load_mem(bytes).context("無法載入 PDF 目錄")?;
    let root = root(&mut pdf)?;
    match edit {
        BookmarkEdit::Add(title) => {
            let title = validate_title(&title)?;
            let dest = destination(&pdf, page)?;
            let mut tree = OutlineTree::read(&pdf, root)?;
            let id = pdf.add_object(dictionary! { "Title" => text_string(title), "Dest" => dest });
            tree.children.get_mut(&root).unwrap().push(id);
            tree.children.insert(id, Vec::new());
            tree.write(&mut pdf, root)?;
        }
        BookmarkEdit::Rename {
            index,
            original,
            title,
        } => {
            let title = validate_title(&title)?;
            let id = find(&pdf, root, index)?;
            let bookmark = pdf.get_dictionary_mut(id)?;
            ensure!(
                decode_text_string(bookmark.get(b"Title")?)? == original,
                "書籤已變更，請重新選擇"
            );
            bookmark.set("Title", text_string(title));
        }
        BookmarkEdit::Update {
            index,
            original,
            operation,
        } => {
            let id = find(&pdf, root, index)?;
            ensure!(
                decode_text_string(pdf.get_dictionary(id)?.get(b"Title")?)? == original,
                "書籤已變更，請重新選擇"
            );
            if matches!(operation, BookmarkOperation::SetDestination) {
                let dest = destination(&pdf, page)?;
                let node = pdf.get_dictionary_mut(id)?;
                node.remove(b"A");
                node.set("Dest", dest);
            } else {
                let mut tree = OutlineTree::read(&pdf, root)?;
                tree.update(&mut pdf, root, id, operation)?;
                tree.write(&mut pdf, root)?;
            }
        }
    }
    let mut output = Vec::new();
    pdf.save_to(&mut output).context("無法儲存 PDF 目錄")?;
    Ok(output)
}

/// Rebuild outline links after selecting pages. Promote children whose
/// parent pointed outside the selection, and prune empty section headings.
pub(crate) fn filter_outline(
    pdf: &mut Document,
    keep: impl Fn(&Document, &mut Dictionary) -> bool,
) -> Result<Option<ObjectId>> {
    if !pdf.catalog()?.has(b"Outlines") {
        return Ok(None);
    }
    let root = root(pdf)?;
    let mut tree = OutlineTree::read(pdf, root)?;
    let mut work = vec![(root, root)];
    let mut order = vec![root];
    while let Some((id, parent)) = work.pop() {
        let children = std::mem::take(tree.children.get_mut(&id).unwrap());
        let target = if id == root {
            root
        } else {
            let mut node = pdf.get_dictionary(id)?.clone();
            node.remove(b"SE");
            if keep(pdf, &mut node) {
                pdf.set_object(id, node);
                tree.children.get_mut(&parent).unwrap().push(id);
                order.push(id);
                id
            } else {
                parent
            }
        };
        work.extend(children.into_iter().rev().map(|child| (child, target)));
    }
    let mut empty = HashSet::new();
    for parent in order.into_iter().rev() {
        let children = tree.children.get_mut(&parent).unwrap();
        children.retain(|id| !empty.contains(id));
        let node = pdf.get_dictionary(parent)?;
        if children.is_empty() && !node.has(b"Dest") && !node.has(b"A") {
            empty.insert(parent);
        }
    }
    if empty.contains(&root) {
        return Ok(None);
    }
    pdf.set_object(root, dictionary! {"Type" => "Outlines"});
    tree.write(pdf, root)?;
    Ok(Some(root))
}

/// Join disjoint source trees in input order without flattening their
/// children or losing the expanded/collapsed state of a section.
pub(crate) fn combine_outlines(pdf: &mut Document, roots: &[ObjectId]) -> Result<Option<ObjectId>> {
    let Some((&first, rest)) = roots.split_first() else {
        return Ok(None);
    };
    let mut combined = OutlineTree::read(pdf, first)?;
    for &root in rest {
        let mut next = OutlineTree::read(pdf, root)?;
        combined
            .children
            .get_mut(&first)
            .unwrap()
            .extend(next.children.remove(&root).unwrap());
        combined.children.extend(next.children);
        combined.closed.extend(next.closed);
    }
    combined.write(pdf, first)?;
    Ok(Some(first))
}

/// Assign one local, direct destination per page of a newly generated document.
pub(crate) fn index_pages(pdf: &mut Document, titles: &[&str]) -> Result<()> {
    let pages = pdf.get_pages();
    ensure!(
        !titles.is_empty() && titles.len() == pages.len() && !pdf.catalog()?.has(b"Outlines"),
        "無法建立報告目錄"
    );
    let root = root(pdf)?;
    let mut tree = OutlineTree::read(pdf, root)?;
    for (page, title) in pages.into_values().zip(titles) {
        let dest = vec![Object::Reference(page), Object::Name(b"Fit".to_vec())];
        let title = validate_title(title)?;
        let node = pdf.add_object(dictionary! { "Title" => text_string(title), "Dest" => dest });
        tree.children.entry(root).or_default().push(node);
        tree.children.insert(node, Vec::new());
    }
    tree.write(pdf, root)
}

fn validate_title(title: &str) -> Result<&str> {
    let title = title.trim();
    ensure!(
        !title.is_empty() && !title.contains('\0'),
        "請輸入有效的書籤名稱"
    );
    Ok(title)
}

fn root(pdf: &mut Document) -> Result<ObjectId> {
    let outlines = pdf.catalog()?.get(b"Outlines").ok().cloned();
    let outline = match outlines {
        Some(Object::Reference(root)) => return Ok(root),
        Some(Object::Dictionary(root)) => root,
        None | Some(Object::Null) => dictionary! { "Type" => "Outlines", "Count" => 0 },
        _ => anyhow::bail!("PDF 目錄格式無效"),
    };
    let id = pdf.add_object(outline);
    pdf.catalog_mut()?.set("Outlines", id);
    Ok(id)
}

fn reference(node: &Dictionary, key: &[u8]) -> Result<Option<ObjectId>> {
    match node.get(key).ok() {
        None | Some(Object::Null) => Ok(None),
        Some(value) => Ok(Some(value.as_reference()?)),
    }
}

fn destination(pdf: &Document, page: i32) -> Result<Vec<Object>> {
    let number = u32::try_from(page)?.checked_add(1).context("頁碼無效")?;
    let id = *pdf.get_pages().get(&number).context("找不到書籤的頁面")?;
    Ok(vec![Object::Reference(id), Object::Name(b"Fit".to_vec())])
}

struct OutlineTree {
    children: HashMap<ObjectId, Vec<ObjectId>>,
    closed: HashSet<ObjectId>,
}

impl OutlineTree {
    fn read(pdf: &Document, root: ObjectId) -> Result<Self> {
        let mut tree = Self {
            children: HashMap::new(),
            closed: HashSet::new(),
        };
        let mut pending = vec![root];
        let mut seen = HashSet::from([root]);
        while let Some(parent) = pending.pop() {
            let node = pdf.get_dictionary(parent)?;
            if parent != root && node.get(b"Count").and_then(Object::as_i64).unwrap_or(0) < 0 {
                tree.closed.insert(parent);
            }
            let mut child = reference(node, b"First")?;
            let mut children = Vec::new();
            while let Some(id) = child {
                ensure!(seen.insert(id), "PDF 目錄包含循環或重複項目");
                children.push(id);
                pending.push(id);
                child = reference(pdf.get_dictionary(id)?, b"Next")?;
            }
            tree.children.insert(parent, children);
        }
        Ok(tree)
    }

    fn parent(&self, id: ObjectId) -> Result<(ObjectId, usize)> {
        self.children
            .iter()
            .find_map(|(&parent, children)| {
                children
                    .iter()
                    .position(|&child| child == id)
                    .map(|position| (parent, position))
            })
            .context("找不到書籤的上層項目")
    }

    fn update(
        &mut self,
        pdf: &mut Document,
        root: ObjectId,
        id: ObjectId,
        operation: BookmarkOperation,
    ) -> Result<()> {
        let (parent, index) = self.parent(id)?;
        let siblings = &mut self.children.get_mut(&parent).unwrap();
        match operation {
            BookmarkOperation::Up if index > 0 => siblings.swap(index, index - 1),
            BookmarkOperation::Down if index + 1 < siblings.len() => {
                siblings.swap(index, index + 1)
            }
            BookmarkOperation::Indent if index > 0 => {
                let new_parent = siblings[index - 1];
                siblings.remove(index);
                self.children.get_mut(&new_parent).unwrap().push(id);
            }
            BookmarkOperation::Outdent if parent != root => {
                siblings.remove(index);
                let (ancestor, position) = self.parent(parent)?;
                self.children
                    .get_mut(&ancestor)
                    .unwrap()
                    .insert(position + 1, id);
            }
            BookmarkOperation::Remove => {
                siblings.remove(index);
                let mut remove = vec![id];
                while let Some(id) = remove.pop() {
                    remove.extend(self.children.remove(&id).unwrap());
                    pdf.objects.remove(&id);
                }
            }
            _ => anyhow::bail!("書籤無法移至指定位置"),
        }
        Ok(())
    }

    fn write(&self, pdf: &mut Document, root: ObjectId) -> Result<()> {
        let mut order = vec![root];
        let mut index = 0;
        while index < order.len() {
            order.extend_from_slice(&self.children[&order[index]]);
            index += 1;
        }
        let mut visible = HashMap::<ObjectId, i64>::new();
        for parent in order.into_iter().rev() {
            let children = &self.children[&parent];
            let mut count = children.len() as i64;
            for (index, child) in children.iter().copied().enumerate() {
                count += visible[&child].max(0);
                let node = pdf.get_dictionary_mut(child)?;
                node.set("Parent", parent);
                set_link(
                    node,
                    "Prev",
                    index.checked_sub(1).map(|index| children[index]),
                );
                set_link(node, "Next", children.get(index + 1).copied());
            }
            let node = pdf.get_dictionary_mut(parent)?;
            set_link(node, "First", children.first().copied());
            set_link(node, "Last", children.last().copied());
            if self.closed.contains(&parent) {
                count = -count;
            }
            if count != 0 || parent == root {
                node.set("Count", count);
            } else {
                node.remove(b"Count");
            }
            visible.insert(parent, count);
        }
        Ok(())
    }
}

fn set_link(node: &mut Dictionary, key: &str, target: Option<ObjectId>) {
    if let Some(target) = target {
        node.set(key, target);
    } else {
        node.remove(key.as_bytes());
    }
}

fn find(pdf: &Document, root: ObjectId, index: usize) -> Result<ObjectId> {
    let mut pending = Vec::new();
    pending.extend(reference(pdf.get_dictionary(root)?, b"First")?);
    let mut visited = HashSet::new();
    while let Some(id) = pending.pop() {
        if !visited.insert(id) {
            continue;
        }
        if visited.len() - 1 == index {
            return Ok(id);
        }
        let item = pdf.get_dictionary(id)?;
        pending.extend(reference(item, b"Next")?);
        pending.extend(reference(item, b"First")?);
    }
    anyhow::bail!("找不到此書籤")
}
