//! Inspect the current saved values of RDF rules without changing a field,
//! its appearance, the original file or the document's undo history.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alert {
    pub page: i32,
    pub can_recalculate: bool,
}

pub fn review(bytes: &[u8], native: &PdfDocument<'_>) -> Option<Alert> {
    // Most documents have no AcroForm. Read the PDF's actual dictionaries
    // (including object streams) only for files that contain a form.
    native.form()?;
    let pdf = Document::load_mem(bytes).ok()?;
    let rules: HashSet<_> = pdf
        .objects
        .iter()
        .filter_map(|(&id, obj)| obj.as_dict().is_ok_and(|d| d.has(b"RDFRule")).then_some(id))
        .collect();
    if rules.is_empty() {
        return None;
    }
    let mut budget = 128;
    for (index, id) in pdf
        .page_iter()
        .enumerate()
        .take(native.pages().len() as usize)
    {
        let Ok(annotations) = pdf
            .get_dictionary(id)
            .and_then(|d| d.get_deref(b"Annots", &pdf))
            .and_then(Object::as_array)
        else {
            continue;
        };
        let mut matches = annotations
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                let widget = entry.as_reference().ok()?;
                let field = pdf
                    .get_dictionary(widget)
                    .ok()?
                    .get(b"Parent")
                    .and_then(Object::as_reference)
                    .unwrap_or(widget);
                rules.contains(&field).then_some(i)
            })
            .peekable();
        if matches.peek().is_none() {
            continue;
        }
        let page = index as i32;
        let invalid = Alert {
            page,
            can_recalculate: false,
        };
        // Bound native annotation traversal on unusually large forms.
        if budget == 0 || annotations.len() > 4096 {
            return Some(invalid);
        }
        budget -= 1;
        let mut read = || -> Result<Vec<Row>> {
            let tree = Tree::read(&pdf, page)?;
            let native_page = native.pages().get(page)?;
            let (rows, _) = persist::existing(&pdf, &native_page, &tree)?;
            ensure!(matches.all(|i| rows.iter().any(|row| row.id == i)), INVALID);
            Ok(rows)
        };
        let Ok(rows) = read() else {
            return Some(invalid);
        };
        if rows
            .iter()
            .any(|row| row.rule.mode != Mode::Plain && row.result(&rows).is_err())
        {
            return Some(invalid);
        }
        if stale(&rows) {
            return Some(Alert {
                page,
                can_recalculate: true,
            });
        }
    }
    None
}

pub(super) fn stale(rows: &[Row]) -> bool {
    rows.iter().any(|row| {
        row.selected
            && row.rule.mode.calculated()
            && row.result(rows).is_ok_and(|value| value != row.value)
    })
}

pub(super) fn difference(old: &str, new: &str) -> String {
    let readable = |s: &str| {
        if s.is_empty() {
            "空白".to_owned()
        } else if s.len() <= 32
            && s.bytes()
                .all(|c| c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.'))
        {
            s.to_owned()
        } else {
            "無效數值".to_owned()
        }
    };
    format!("已存 {} → 應為 {}", readable(old), readable(new))
}
