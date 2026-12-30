//! Page-level form review. Rules use a small typed RDF dictionary and field
//! references. No expression language or script evaluation is involved.
use super::*;
use crate::page_text::{ChoiceSelection, FormValue};
use eframe::egui::{ColorImage, Vec2, vec2};
use std::collections::HashMap;

mod audit;
mod detect;
mod number;
mod persist;
pub use audit::{Alert, review};
pub(super) use persist::may_remove;
pub use persist::refresh;

const MAX_FIELDS: usize = 128;
const MAX_INPUTS: usize = 32;
const INVALID: &str = "表單規則無效，請檢查來源欄位";
const STALE: &str = "表單已變更，請重新開啟進階表單";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Origin {
    Existing { widgets: usize, owned: bool },
    Underline,
    Line,
    Box,
    Gap,
}

impl Origin {
    pub fn label(self) -> &'static str {
        match self {
            Self::Existing { .. } => "現有欄位",
            Self::Underline => "文字底線",
            Self::Line => "橫線",
            Self::Box => "空白框",
            Self::Gap => "標籤留白",
        }
    }
    pub fn existing(self) -> bool {
        matches!(self, Self::Existing { .. })
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Mode {
    #[default]
    Plain,
    Number,
    Sum,
    Average,
    Min,
    Max,
}

impl Mode {
    pub const ALL: [Self; 6] = [
        Self::Plain,
        Self::Number,
        Self::Sum,
        Self::Average,
        Self::Min,
        Self::Max,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Plain => "一般文字",
            Self::Number => "數值範圍",
            Self::Sum => "加總",
            Self::Average => "平均",
            Self::Min => "最小值",
            Self::Max => "最大值",
        }
    }
    pub fn calculated(self) -> bool {
        !matches!(self, Self::Plain | Self::Number)
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct Rule {
    pub mode: Mode,
    pub min: String,
    pub max: String,
    pub inputs: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    // Identity remains stable across reordering until the plan is applied.
    pub id: usize,
    pub origin: Origin,
    pub name: String,
    pub bounds: Rect,
    pub kind: Kind,
    pub required: bool,
    pub selected: bool,
    pub rule: Rule,
    pub(crate) value: String,
}

impl Row {
    pub fn can_calculate(&self) -> bool {
        self.kind == Kind::Text && !matches!(self.origin, Origin::Existing { owned: false, .. })
    }

    pub fn result(&self, rows: &[Self]) -> Result<String> {
        self.result_after_edit(rows, None)
    }

    fn result_after_edit(&self, rows: &[Self], edited: Option<usize>) -> Result<String> {
        let rule = &self.rule;
        ensure!(rule.mode == Mode::Plain || self.kind == Kind::Text, INVALID);
        if rule.mode == Mode::Number {
            number::validate(rule, &self.value)?;
        }
        if !rule.mode.calculated() {
            return Ok(self.value.clone());
        }
        ensure!(self.can_calculate() && !self.required, INVALID);
        ensure!(
            (1..=MAX_INPUTS).contains(&rule.inputs.len()),
            "請選擇 1 至 {MAX_INPUTS} 個來源欄位"
        );
        let mut seen = HashSet::new();
        let mut values = Vec::new();
        let mut missing = false;
        let mut invalid_peer = false;
        for id in &rule.inputs {
            let source = rows.iter().find(|r| r.id == *id).context(INVALID)?;
            ensure!(
                source.selected
                    && source.kind == Kind::Text
                    && !source.rule.mode.calculated()
                    && seen.insert(*id)
                    && *id != self.id,
                "請移除重複、未勾選或需計算的來源欄位"
            );
            // Even ordinary text fields must contain decimals when used as sources.
            // Check every source's bounds before showing a proposed result.
            match number::validate(&source.rule, &source.value) {
                Ok(Some(value)) => values.push(value),
                Ok(None) => missing = true,
                Err(_) if edited.is_some_and(|edit| edit != *id) => invalid_peer = true,
                Err(error) => return Err(error).with_context(|| format!("「{}」", source.name)),
            }
        }
        // An external editor can leave multiple invalid values. Allow one repair
        // at a time without replacing stored results until all inputs are valid.
        // Full review still reports the offending values and refuses to apply.
        if invalid_peer {
            return Ok(self.value.clone());
        }
        if missing {
            return Ok(String::new());
        }
        number::calculate(rule.mode, &values)
    }

    fn spec(&self) -> Spec {
        Spec {
            kind: self.kind,
            name: self.name.clone(),
            required: self.required,
            tooltip: String::new(),
            choices: vec![],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub page: i32,
    pub revision: u64,
    pub size: Vec2,
    pub rows: Vec<Row>,
    pub skipped: usize,
    pub scan: bool,
    pub limited: bool,
}

pub struct Preview {
    pub plan: Plan,
    pub image: ColorImage,
}

pub fn permitted(access: crate::protection::Access) -> bool {
    access.edit && access.copy && !access.signed && !access.protected
}

impl Plan {
    pub fn needs_recalculation(&self) -> bool {
        audit::stale(&self.rows)
    }

    pub fn selected(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|r| r.selected)
    }

    pub fn inspect(bytes: &[u8], page: &PdfPage<'_>, index: i32, revision: u64) -> Result<Self> {
        let pdf = Document::load_mem(bytes)?;
        let tree = Tree::read(&pdf, index)?;
        let (mut rows, skipped) = persist::existing(&pdf, page, &tree)?;
        ensure!(
            rows.len() <= MAX_FIELDS,
            "本頁超過 {MAX_FIELDS} 個可管理欄位"
        );
        let mut names = HashSet::new();
        for entry in &tree.fields {
            if let Ok((_, Object::Dictionary(field))) = pdf.dereference(entry)
                && let Ok(name) = string(&pdf, field, b"T")
            {
                names.insert(name);
            }
        }
        let size = vec2(page.width().value, page.height().value);
        ensure!(
            size.is_finite() && size.min_elem() > 0.,
            "無法讀取表單頁面尺寸"
        );
        let (scan, limited) = detect::append(page, size, &mut rows, &mut names)?;
        Ok(Self {
            page: index,
            revision,
            size,
            rows,
            skipped,
            scan,
            limited,
        })
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(self.selected().next().is_some(), "請先勾選要建立的欄位");
        ensure!(self.rows.len() <= MAX_FIELDS, INVALID);
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        for row in self.selected() {
            ensure!(
                ids.insert(row.id) && names.insert(row.name.trim()),
                "欄位名稱不可重複"
            );
            if !row.origin.existing() {
                row.spec().validate()?;
            }
            row.result(&self.rows)
                .with_context(|| format!("「{}」", row.name))?;
        }
        Ok(())
    }

    pub fn issues(&self) -> Vec<(usize, String)> {
        self.selected()
            .filter_map(|row| {
                let issue = match row.result(&self.rows) {
                    Err(error) => format!("{error:#}"),
                    Ok(value) if row.required && value.trim().is_empty() => {
                        "必填欄位尚未填寫".into()
                    }
                    Ok(value) if row.rule.mode.calculated() && value != row.value => {
                        audit::difference(&row.value, &value)
                    }
                    _ => return None,
                };
                Some((row.id, format!("{} · {issue}", row.name)))
            })
            .collect()
    }
}

// Blank templates can be saved. Reject attempts to clear a required value
// while filling and expose untouched required fields in the page check.
pub fn validate_fill(field: &PdfFormField<'_>, value: &FormValue) -> Result<()> {
    if field.is_required() {
        let empty = match value {
            FormValue::Text { value, .. } => value.trim().is_empty(),
            FormValue::Radio(v) | FormValue::Checkbox(v) => !*v,
            FormValue::Choice(c) => match &c.selection {
                ChoiceSelection::Options(s) => s.is_empty(),
                ChoiceSelection::Custom(s) => s.trim().is_empty(),
            },
        };
        ensure!(!empty, "「{}」是必填欄位", field.name().unwrap_or_default());
    }
    Ok(())
}
