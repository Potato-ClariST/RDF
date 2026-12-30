//! Load threaded annotations on demand from the active document snapshot.
use super::*;
use crate::review::Rgb;
use lopdf::{Dictionary, Document as RawPdf, Object, ObjectId, decode_text_string, dictionary};
use std::collections::HashMap;

mod summary;

#[derive(Debug)]
pub struct Row {
    pub page: i32,
    pub index: usize,
    pub kind: &'static str,
    pub author: String,
    pub body: String,
    pub color: Option<Rgb>,
    pub reply: bool,
    pub anchor: Option<Rect>,
    pub writable: bool,
}

#[derive(Debug)]
pub struct Thread {
    pub root: Row,
    pub replies: Vec<Row>,
}

pub struct List {
    pub revision: u64,
    pub threads: Vec<Thread>,
}

#[derive(Debug)]
pub struct Reply {
    pub revision: u64,
    pub parent: usize,
    pub body: String,
    pub author: String,
}

fn kind(dict: &Dictionary) -> Option<&'static str> {
    Some(match dict.get(b"Subtype").ok()?.as_name().ok()? {
        b"Text" => "文字註解",
        b"FreeText" => "文字方塊",
        b"Highlight" => "螢光筆",
        b"Underline" => "底線",
        b"StrikeOut" => "刪除線",
        b"Squiggly" => "波浪線",
        b"Ink" => "手寫",
        b"Square" => "方框",
        b"Circle" => "橢圓",
        b"Polygon" => "多邊形",
        b"PolyLine" => "折線",
        b"Line" => "直線",
        b"Stamp" => "圖章",
        b"Caret" => "插入符號",
        b"FileAttachment" => "附件註解",
        b"Sound" => "聲音註解",
        b"Redact" => "遮蔽標記",
        _ => return None,
    })
}

fn text(raw: &RawPdf, dict: &Dictionary, key: &[u8]) -> String {
    dict.get_deref(key, raw)
        .ok()
        .and_then(|value| decode_text_string(value).ok())
        .unwrap_or_default()
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .trim()
        .to_owned()
}

fn bounds(raw: &RawPdf, dict: &Dictionary, page: &PdfPage<'_>) -> Option<Rect> {
    let coords = dict.get_deref(b"Rect", raw).ok()?.as_array().ok()?;
    let [x1, y1, x2, y2] = coords.as_slice() else {
        return None;
    };
    let value = |n: &Object| {
        let f = raw.dereference(n).ok()?.1.as_float().ok()?;
        f.is_finite().then(|| PdfPoints::new(f))
    };
    let rect = PdfRect::new(value(y1)?, value(x1)?, value(y2)?, value(x2)?);
    let area = viewport_bounds(page, rect)
        .ok()?
        .intersect(Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)));
    area.is_positive().then_some(area)
}

fn parent(dict: &Dictionary) -> Option<ObjectId> {
    if dict
        .get(b"RT")
        .and_then(Object::as_name)
        .is_ok_and(|x| x == b"Group")
    {
        return None;
    }
    dict.get(b"IRT").and_then(Object::as_reference).ok()
}

fn page_threads(raw: &RawPdf, page: &PdfPage<'_>, index: i32, items: &[Object]) -> Vec<Thread> {
    let mut ids = HashMap::new();
    let mut parents = HashMap::new();
    let mut threads = Vec::new();
    let mut replies = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let Ok((id, object)) = raw.dereference(item) else {
            continue;
        };
        let Ok(dict) = object.as_dict() else { continue };
        let Some(kind) = kind(dict) else { continue };
        let parent = parent(dict);
        let flags = dict
            .get_deref(b"F", raw)
            .and_then(Object::as_i64)
            .unwrap_or(0);
        // Do not surface hidden/NoView marks. A reply can have no visual
        // representation of its own and is read with its visible parent.
        if flags & 2 != 0 || (flags & 32 != 0 && parent.is_none()) {
            continue;
        }
        let row = Row {
            page: index,
            index: i,
            kind,
            author: text(raw, dict, b"T"),
            body: text(raw, dict, b"Contents"),
            color: annotation_edit::color(raw, dict),
            reply: parent.is_some(),
            anchor: bounds(raw, dict, page),
            writable: annotation_edit::writable(raw, dict),
        };
        if let Some(to) = parent {
            if let Some(id) = id {
                parents.insert(id, to);
            }
            replies.push((to, row));
        } else {
            if let Some(id) = id {
                ids.insert(id, threads.len());
            }
            threads.push(Thread {
                root: row,
                replies: Vec::new(),
            });
        }
    }
    for (mut target, mut row) in replies {
        // Resolve replies-to-replies even if they precede the root in /Annots.
        // A cycle or a broken reference must not attach text to another note.
        for _ in 0..64 {
            let Some(next) = parents.get(&target) else {
                break;
            };
            target = *next;
        }
        if let Some(&n) = ids.get(&target) {
            row.anchor = threads[n].root.anchor;
            threads[n].replies.push(row);
        }
    }
    threads
}

impl<'a> Document<'a> {
    pub(super) fn comments(&self) -> Result<List> {
        ensure!(self.access.copy, "此文件禁止擷取註解文字");
        let bytes = match self
            .source
            .as_ref()
            .or(self.original.as_ref().filter(|_| !self.access.protected))
        {
            Some(bytes) => bytes.clone(),
            None => self.snapshot()?.bytes,
        };
        let raw = RawPdf::load_mem(&bytes).context("無法讀取 PDF 註解")?;
        ensure!(!raw.is_encrypted(), "無法讀取受保護文件的註解");
        let mut threads = Vec::new();
        for (num, id) in raw.get_pages() {
            let dict = raw.get_dictionary(id)?;
            if !dict.has(b"Annots") {
                continue;
            }
            let items = dict.get_deref(b"Annots", &raw)?.as_array()?;
            if items.is_empty() {
                continue;
            }
            let index = i32::try_from(num)? - 1;
            let page = self.pdf.pages().get(index)?;
            threads.extend(page_threads(&raw, &page, index, items));
        }
        Ok(List {
            revision: self.revision,
            threads,
        })
    }

    pub(super) fn reply(
        &mut self,
        engine: &'a Pdfium,
        index: i32,
        reply: Reply,
        before: Revision,
    ) -> Result<()> {
        ensure!(self.access.copy && self.access.edit, "此文件不允許回覆");
        ensure!(
            self.revision == reply.revision,
            "文件已變更，請重新選取註解"
        );
        let author = reply.author.trim();
        let body = reply.body.trim().replace("\r\n", "\n").replace('\r', "\n");
        ensure!(
            !body.is_empty() && !body.contains('\0') && body.chars().count() <= 8000,
            "請輸入 1 至 8000 個字元"
        );
        ensure!(
            author.chars().count() <= 100 && !author.contains(char::is_control),
            "請縮短或更改署名"
        );
        let mut raw = RawPdf::load_mem(&before.bytes)?;
        let page_id = *raw
            .get_pages()
            .get(&(u32::try_from(index)? + 1))
            .context("找不到頁面")?;
        let mut items = raw
            .get_dictionary(page_id)?
            .get_deref(b"Annots", &raw)?
            .as_array()?
            .clone();
        let entry = items.get_mut(reply.parent).context("找不到註解")?;
        let (id, obj) = raw.dereference(entry)?;
        let root = obj.as_dict()?;
        ensure!(
            kind(root).is_some() && parent(root).is_none() && annotation_edit::writable(&raw, root),
            "此註解已鎖定或無法回覆"
        );
        let color = annotation_edit::color(&raw, root);
        let to = if let Some(id) = id {
            id
        } else {
            let id = raw.add_object(root.clone());
            *entry = Object::Reference(id);
            id
        };
        let mut response = dictionary! {
            "Type"=>"Annot","Subtype"=>"Text","P"=>page_id,"IRT"=>to,"RT"=>"R",
            "Contents"=>lopdf::text_string(&body),"F"=>32,
            "Rect"=>vec![0.into(),0.into(),0.into(),0.into()],
        };
        if !author.is_empty() {
            response.set("T", lopdf::text_string(author));
        }
        if let Some(rgb) = color {
            response.set("C", review::device_rgb(rgb).map(Object::Real).to_vec());
        }
        items.push(Object::Reference(raw.add_object(response)));
        raw.get_dictionary_mut(page_id)?.set("Annots", items);
        let mut bytes = Vec::new();
        raw.save_to(&mut bytes)?;
        ensure!(bytes.len() <= HISTORY_BYTES, "編輯結果超過 128 MiB");
        let bytes = Source::new(bytes);
        let reopened = bytes.open(engine, None)?;
        let checked = RawPdf::load_mem(&bytes)?;
        let entries = checked
            .get_dictionary(page_id)?
            .get_deref(b"Annots", &checked)?
            .as_array()?;
        let page = reopened.pages().get(index)?;
        ensure!(
            page_threads(&checked, &page, index, entries)
                .iter()
                .any(|parent| {
                    parent.root.index == reply.parent
                        && parent.replies.last().is_some_and(|row| {
                            row.index + 1 == entries.len()
                                && row.body == body
                                && row.author == author
                        })
                }),
            "無法驗證回覆，原始註解已保留"
        );
        drop(page);
        self.commit(reopened, bytes, before);
        Ok(())
    }

    pub(super) fn summary(
        &self,
        revision: u64,
        selected: &[usize],
        path: PathBuf,
    ) -> Result<Event> {
        ensure!(self.revision == revision, "文件已變更，請重新匯出");
        ensure!(can_export(self.access), "此文件不允許匯出註解摘要");
        ensure!(
            !selected.is_empty() && selected.windows(2).all(|w| w[0] < w[1]),
            "請選擇要列出的註解"
        );
        let list = self.comments()?;
        let mut rows = Vec::new();
        for &n in selected {
            let thread = list.threads.get(n).context("請重新選擇註解")?;
            rows.push(&thread.root);
            rows.extend(&thread.replies);
        }
        let name = self
            .path
            .as_deref()
            .and_then(Path::file_name)
            .and_then(|n| n.to_str())
            .unwrap_or("RDF");
        ensure!(!path.try_exists()?, "檔案已存在，請為註解摘要選擇新檔名");
        let bytes = summary::generate(name, &rows)?;
        write_new_file(&path, &bytes)?;
        Ok(Event::Exported("已匯出註解摘要", path))
    }
}

pub fn can_export(access: Access) -> bool {
    #[cfg(windows)]
    if !access.print {
        return false;
    }
    access.copy && !access.protected
}

pub(super) fn require_removable(bytes: &[u8], page: i32, index: usize) -> Result<()> {
    let raw = RawPdf::load_mem(bytes)?;
    let dict = annotation_edit::annotation(&raw, page, index)?;
    ensure!(annotation_edit::writable(&raw, dict), "此標記已鎖定");
    let id = *raw
        .get_pages()
        .get(&(u32::try_from(page)? + 1))
        .context("找不到頁面")?;
    let items = raw
        .get_dictionary(id)?
        .get_deref(b"Annots", &raw)?
        .as_array()?;
    if let Ok(id) = items[index].as_reference() {
        ensure!(
            !items
                .iter()
                .filter_map(|item| raw.dereference(item).ok()?.1.as_dict().ok())
                .any(|a| parent(a) == Some(id)),
            "此註解仍有回覆，請先移除回覆"
        );
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn verify(engine: &Engine) -> Result<()> {
    let mut doc = Document::new(example(engine)?, None);
    assert!(doc.comments()?.threads.is_empty());
    let output = tempfile::tempdir()?;
    let edit = |x: f32, y: f32, body: &str, color| Edit::Comment {
        position: PagePosition { x, y },
        color,
        text: body.to_owned(),
    };
    doc.edit(
        engine,
        0,
        edit(0.35, 0.43, "Confirm paper size", review::YELLOW),
    )?;
    doc.edit(engine, 1, edit(0.72, 0.24, "請核對顏色與備註", review::RED))?;
    doc.edit(
        engine,
        2,
        Edit::Review(
            Review::Shape(
                review::Outline::Rectangle,
                Rect::from_min_max(pos2(0.15, 0.28), pos2(0.69, 0.4)),
            ),
            review::BLUE,
        ),
    )?;
    // Simulate imported author names and a locked annotation from another reader.
    let mut raw = RawPdf::load_mem(&doc.snapshot()?.bytes)?;
    for (i, name) in ["Chris", "阿明", "Chris"].iter().enumerate() {
        let mut mark = annotation_edit::annotation(&raw, i as i32, 0)?.clone();
        mark.set("T", lopdf::text_string(name));
        if i == 2 {
            mark.set("F", 132);
        }
        let id = raw.add_object(mark);
        let page = raw.get_pages()[&(i as u32 + 1)];
        raw.get_dictionary_mut(page)?
            .set("Annots", vec![Object::Reference(id)]);
    }
    let mut bytes = Vec::new();
    raw.save_to(&mut bytes)?;
    let source = Source::new(bytes);
    let mut doc = Document::new(
        source.open(engine, None)?,
        Some(output.path().join("Comments.pdf")),
    );
    doc.source = Some(source);
    let previous = doc.comments()?;
    assert_eq!(previous.threads.len(), 3);
    let root = &previous.threads[0].root;
    assert_eq!(
        (root.page, root.kind, root.color),
        (0, "文字註解", Some(review::YELLOW))
    );
    assert!(root.anchor.is_some() && root.writable);
    assert!(!previous.threads[2].root.writable);
    assert_eq!(previous.threads[1].root.author, "阿明");
    let reply = |revision, body: &str| {
        Edit::Reply(Reply {
            revision,
            parent: root.index,
            body: body.into(),
            author: "小文".into(),
        })
    };
    assert!(
        doc.edit(engine, 2, reply(previous.revision, "locked"))
            .is_err()
    );
    for bad in ["", " \n", "\0", "a\0b", &"a".repeat(8001)] {
        assert!(doc.edit(engine, 0, reply(previous.revision, bad)).is_err());
    }
    assert!(!doc.info().dirty);
    let render = Render {
        page: 0,
        width: 760,
    };
    let old = draw(&doc.pdf, render)?;
    doc.handle(
        engine,
        Request::Edit(0, reply(previous.revision, "確認使用 A4\r\nPaper approved")),
    )?;
    assert_eq!(draw(&doc.pdf, render)?.pixels, old.pixels);
    assert_eq!(text_layer(&doc.pdf, 0)?.annotations.len(), 1);
    let result = doc.comments()?;
    let r = &result.threads[0].replies[0];
    assert_eq!(
        (&*r.author, &*r.body, r.reply),
        ("小文", "確認使用 A4\nPaper approved", true)
    );
    assert_eq!(r.anchor, root.anchor);
    assert!(
        doc.edit(engine, 0, reply(previous.revision, "incorrect revision"))
            .is_err()
    );
    assert!(
        doc.edit(engine, 0, Edit::RemoveAnnotation(root.index))
            .is_err()
    );
    doc.restore(engine, true)?;
    assert!(!doc.info().dirty && doc.comments()?.threads[0].replies.is_empty());
    doc.restore(engine, false)?;
    assert_eq!(doc.comments()?.threads[0].replies.len(), 1);
    let path = output.path().join("Comments.pdf");
    doc.save(&path)?;
    let mut reopened = open(engine, path.clone())?;
    let saved = reopened.comments()?;
    assert_eq!(saved.threads[0].replies[0].body, r.body);
    assert_eq!(saved.threads[0].replies[0].author, r.author);
    let summary = output.path().join("Summary.pdf");
    for ids in [vec![], vec![0, 0], vec![3], vec![2, 1]] {
        assert!(doc.summary(result.revision, &ids, summary.clone()).is_err());
        assert!(!summary.exists());
    }
    assert!(
        doc.summary(previous.revision, &[0], summary.clone())
            .is_err()
    );
    #[cfg(windows)]
    {
        doc.summary(result.revision, &[0, 1, 2], summary.clone())?;
        assert!(doc.summary(result.revision, &[0], summary.clone()).is_err());
        let pdf = open(engine, summary.clone())?;
        assert!(!pdf.pdf.pages().is_empty());
    }
    if let Some(folder) = std::env::var_os("RDF_VERIFY_COMMENTS") {
        let dir = PathBuf::from(folder);
        std::fs::create_dir_all(&dir)?;
        std::fs::copy(&path, dir.join("Comments.pdf"))?;
        #[cfg(windows)]
        std::fs::copy(&summary, dir.join("Summary.pdf"))?;
        reopened.edit(engine, 1, reply(saved.revision, "已核對，謝謝。"))?;
        reopened.save(&dir.join("CommentsAfter.pdf"))?;
    }
    reopened.edit(engine, 0, Edit::RemoveAnnotation(r.index))?;
    assert!(reopened.comments()?.threads[0].replies.is_empty());
    reopened.edit(engine, 0, Edit::RemoveAnnotation(root.index))?;
    assert_eq!(reopened.comments()?.threads.len(), 2);
    doc.access.copy = false;
    assert!(doc.handle(engine, Request::Comments).is_err());
    assert!(doc.edit(engine, 0, reply(doc.revision, "denied")).is_err());
    assert!(
        doc.summary(result.revision, &[0], output.path().join("Denied.pdf"))
            .is_err()
    );
    Ok(())
}
