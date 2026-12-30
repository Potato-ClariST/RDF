//! Author standard AcroForm fields without rebuilding a document's form tree.
//! Existing widgets with unsupported dependencies remain available for filling.
pub(crate) mod advanced;
mod appearance;
use anyhow::{Context, Result, ensure};
use eframe::egui::{Pos2, Rect, pos2};
use lopdf::{Dictionary, Document, Object, ObjectId, decode_text_string, dictionary, text_string};
use pdfium_render::prelude::*;
use std::collections::HashSet;

use crate::annotation_edit;
use crate::pdf::{document_rect, viewport_bounds};

const RADIO: i64 = 1 << 15;
const COMBO: i64 = 1 << 17;
const CUSTOM: i64 = 1 << 18;
const MULTI: i64 = 1 << 21;
const MULTILINE: i64 = 1 << 12;
const REQUIRED: i64 = 2;
const UNSUPPORTED: &str = "這個欄位有連動、特殊格式或保護設定，無法修改設計";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Text,
    Multiline,
    Checkbox,
    Radio,
    Dropdown,
    EditableDropdown,
    List,
    MultiList,
}
impl Kind {
    pub const ALL: [Self; 8] = [
        Self::Text,
        Self::Multiline,
        Self::Checkbox,
        Self::Radio,
        Self::Dropdown,
        Self::EditableDropdown,
        Self::List,
        Self::MultiList,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Text => "文字",
            Self::Multiline => "多行文字",
            Self::Checkbox => "核取方塊",
            Self::Radio => "單選按鈕",
            Self::Dropdown => "下拉選單",
            Self::EditableDropdown => "可輸入選單",
            Self::List => "單選清單",
            Self::MultiList => "多選清單",
        }
    }

    pub fn choices(self) -> bool {
        matches!(
            self,
            Self::Dropdown | Self::EditableDropdown | Self::List | Self::MultiList | Self::Radio
        )
    }
    fn field_type(self) -> (&'static str, i64) {
        match self {
            Self::Text => ("Tx", 0),
            Self::Multiline => ("Tx", MULTILINE),
            Self::Checkbox => ("Btn", 0),
            Self::Radio => ("Btn", RADIO | (1 << 14)),
            Self::Dropdown => ("Ch", COMBO),
            Self::EditableDropdown => ("Ch", COMBO | CUSTOM),
            Self::List => ("Ch", 0),
            Self::MultiList => ("Ch", MULTI),
        }
    }
    fn read(field: &Dictionary, flags: i64) -> Result<Self> {
        ensure!(flags & 1 == 0, UNSUPPORTED);
        Ok(match field.get(b"FT")?.as_name()? {
            b"Tx" if flags & ((1 << 13) | (1 << 20) | (1 << 24) | (1 << 25)) == 0 => {
                if flags & MULTILINE != 0 {
                    Self::Multiline
                } else {
                    Self::Text
                }
            }
            b"Btn" if flags & (1 << 16) == 0 => {
                if flags & RADIO != 0 {
                    Self::Radio
                } else {
                    Self::Checkbox
                }
            }
            b"Ch" if flags & COMBO != 0 => {
                if flags & CUSTOM != 0 {
                    Self::EditableDropdown
                } else {
                    Self::Dropdown
                }
            }
            b"Ch" if flags & MULTI != 0 => Self::MultiList,
            b"Ch" => Self::List,
            _ => anyhow::bail!(UNSUPPORTED),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub kind: Kind,
    pub name: String,
    pub tooltip: String,
    pub required: bool,
    pub choices: Vec<String>,
}

impl Spec {
    pub fn validate(&self) -> Result<()> {
        let valid = |s: &str, limit| {
            !s.trim().is_empty() && s.chars().count() <= limit && !s.chars().any(char::is_control)
        };
        ensure!(
            valid(&self.name, 128) && !self.name.contains('.'),
            "請填寫欄位名稱，避免使用句點，最多 128 個字"
        );
        ensure!(
            self.tooltip.is_empty() || valid(&self.tooltip, 256),
            "請將欄位說明縮短至 256 個字"
        );
        if self.kind.choices() {
            let n = self.choices.len();
            if self.kind == Kind::Radio {
                ensure!((2..=24).contains(&n), "單選按鈕群組需有 2 至 24 個選項");
            } else {
                ensure!((1..=512).contains(&n), "請輸入 1 至 512 個選項，每行一項");
            }
            let mut values = HashSet::new();
            for option in &self.choices {
                ensure!(
                    valid(option, 128) && values.insert(option.as_str()),
                    "每行限一個不重複的選項，最多 128 個字"
                );
            }
        } else {
            ensure!(self.choices.is_empty(), "此欄位不支援選項");
        }
        Ok(())
    }
    fn count(&self) -> usize {
        if self.kind == Kind::Radio {
            self.choices.len()
        } else {
            1
        }
    }
}

#[derive(Clone)]
pub struct Selection {
    pub widget: usize,
    pub spec: Spec,
    pub bounds: Rect,
    pub designed_here: bool,
}

pub enum Change {
    Add {
        bounds: Rect,
        spec: Spec,
    },
    Update {
        widget: usize,
        name: String,
        bounds: Rect,
        spec: Spec,
    },
    Remove {
        widget: usize,
        name: String,
    },
}

pub struct Outcome {
    pub bytes: Vec<u8>,
    first: usize,
    old_count: usize,
    new_count: usize,
    name: Option<String>,
    areas: Vec<Rect>,
}

fn subdict(pdf: &Document, node: &Dictionary, key: &[u8]) -> Result<Dictionary> {
    if node.has(key) {
        Ok(node.get_deref(key, pdf)?.as_dict()?.clone())
    } else {
        Ok(Dictionary::new())
    }
}
fn array(pdf: &Document, node: &Dictionary, key: &[u8]) -> Result<Vec<Object>> {
    if node.has(key) {
        Ok(node.get_deref(key, pdf)?.as_array()?.clone())
    } else {
        Ok(Vec::new())
    }
}
fn string(pdf: &Document, node: &Dictionary, key: &[u8]) -> Result<String> {
    if node.has(key) {
        Ok(decode_text_string(node.get_deref(key, pdf)?)?)
    } else {
        Ok(String::new())
    }
}
fn flags(pdf: &Document, node: &Dictionary) -> Result<i64> {
    if node.has(b"Ff") {
        Ok(node.get_deref(b"Ff", pdf)?.as_i64()?)
    } else {
        Ok(0)
    }
}
fn id_of(object: &Object) -> Result<ObjectId> {
    object.as_reference().context(UNSUPPORTED)
}

struct Tree {
    page: ObjectId,
    annotations: Vec<Object>,
    form: Dictionary,
    fields: Vec<Object>,
}
impl Tree {
    fn read(pdf: &Document, page: i32) -> Result<Self> {
        let id = pdf
            .page_iter()
            .nth(usize::try_from(page)?)
            .context("找不到表單頁面")?;
        let annotations = array(pdf, pdf.get_dictionary(id)?, b"Annots")?;
        let form = subdict(pdf, pdf.catalog()?, b"AcroForm")?;
        ensure!(!form.has(b"XFA"), "XFA 表單不支援設計模式");
        let fields = array(pdf, &form, b"Fields")?;
        Ok(Self {
            page: id,
            annotations,
            form,
            fields,
        })
    }

    fn check_name(&self, pdf: &Document, skip: Option<ObjectId>, name: &str) -> Result<()> {
        // New fields always live at the root. A matching parent also
        // reserves its name, even if it only holds nested child fields.
        for entry in &self.fields {
            let (id, obj) = pdf.dereference(entry)?;
            if skip.is_some() && skip == id {
                continue;
            }
            let other = string(pdf, obj.as_dict()?, b"T")?;
            ensure!(
                other != name && !other.starts_with(&format!("{name}.")),
                "已有同名欄位，請使用另一個名稱"
            );
        }
        Ok(())
    }

    fn save(self, mut pdf: Document) -> Result<Vec<u8>> {
        let mut form = self.form;
        form.set("Fields", self.fields);
        let acro = pdf.add_object(form);
        pdf.catalog_mut()?.set("AcroForm", acro);
        pdf.get_dictionary_mut(self.page)?
            .set("Annots", self.annotations);
        pdf.prune_objects();
        let mut bytes = Vec::new();
        pdf.save_to(&mut bytes)?;
        Ok(bytes)
    }
}

struct Target {
    selection: Selection,
    id: ObjectId,
    field_slot: usize,
    owned: bool,
}

fn verify_widget(pdf: &Document, widget: &Dictionary, page: ObjectId) -> Result<()> {
    ensure!(
        widget.get(b"Subtype")?.as_name()? == b"Widget"
            && (!widget.has(b"P") || id_of(widget.get(b"P")?)? == page)
            && !widget.has(b"A")
            && !widget.has(b"AA")
            && !widget.has(b"StructParent")
            && annotation_edit::writable(pdf, widget),
        UNSUPPORTED
    );
    if widget.has(b"F") {
        ensure!(
            widget.get_deref(b"F", pdf)?.as_i64()? & (1 | 2 | 32) == 0,
            UNSUPPORTED
        );
    }
    Ok(())
}

fn target(pdf: &Document, page: &PdfPage<'_>, tree: &Tree, index: usize) -> Result<Target> {
    inspect_target(pdf, page, tree, index, false)
}

fn inspect_target(
    pdf: &Document,
    page: &PdfPage<'_>,
    tree: &Tree,
    index: usize,
    allow_calculated: bool,
) -> Result<Target> {
    let object = tree
        .annotations
        .get(index)
        .context("欄位已變更，請重新選取")?;
    let id = id_of(object)?;
    let widget = pdf.get_dictionary(id)?;
    verify_widget(pdf, widget, tree.page)?;
    let parent = if widget.has(b"Parent") {
        id_of(widget.get(b"Parent")?)?
    } else {
        id
    };
    let field = pdf.get_dictionary(parent)?;
    ensure!(
        !field.has(b"Parent")
            && !field.has(b"AA")
            && !field.has(b"A")
            && !field.has(b"Lock")
            && !field.has(b"SigFieldLock"),
        UNSUPPORTED
    );
    let field_slot = tree
        .fields
        .iter()
        .position(|v| v.as_reference().ok() == Some(parent))
        .context(UNSUPPORTED)?;
    let form_flags = flags(pdf, field)?;
    let owned = field.get(b"RDFLayout").and_then(Object::as_i64).ok() == Some(1);
    let kind = Kind::read(
        field,
        if allow_calculated && owned && field.has(b"RDFRule") {
            form_flags & !1
        } else {
            form_flags
        },
    )?;
    let mut choices = Vec::new();
    let mut first = index;
    let mut last = index;
    if kind == Kind::Radio {
        ensure!(owned && id != parent, UNSUPPORTED);
        let kids = array(pdf, field, b"Kids")?;
        let labels = array(pdf, field, b"RDFLabels")?;
        ensure!(
            (2..=24).contains(&kids.len()) && labels.len() == kids.len(),
            UNSUPPORTED
        );
        let child = kids
            .iter()
            .position(|v| v.as_reference().ok() == Some(id))
            .context(UNSUPPORTED)?;
        first = index.checked_sub(child).context(UNSUPPORTED)?;
        last = first + kids.len() - 1;
        for (pos, kid) in kids.iter().enumerate() {
            let kid = id_of(kid)?;
            let widget = pdf.get_dictionary(kid)?;
            verify_widget(pdf, widget, tree.page)?;
            ensure!(
                id_of(widget.get(b"Parent")?)? == parent
                    && tree
                        .annotations
                        .get(first + pos)
                        .and_then(|v| v.as_reference().ok())
                        == Some(kid),
                UNSUPPORTED
            );
            choices.push(decode_text_string(&labels[pos])?);
        }
    } else {
        ensure!(parent == id && !field.has(b"Kids"), UNSUPPORTED);
        if kind.choices() {
            for value in array(pdf, field, b"Opt")? {
                let raw = pdf.dereference(&value)?.1;
                let label = if let Ok(pair) = raw.as_array() {
                    ensure!(!owned, UNSUPPORTED);
                    pair.get(1).context(UNSUPPORTED)?
                } else {
                    raw
                };
                choices.push(decode_text_string(label)?);
            }
        }
    }
    let spec = Spec {
        name: string(pdf, field, b"T")?,
        tooltip: string(pdf, field, b"TU")?,
        kind,
        required: form_flags & REQUIRED != 0,
        choices,
    };
    let mut bounds = Rect::NOTHING;
    for i in first..=last {
        bounds = bounds.union(viewport_bounds(page, page.annotations().get(i)?.bounds()?)?);
    }
    Ok(Target {
        id: parent,
        field_slot,
        owned,
        selection: Selection {
            widget: first,
            spec,
            bounds,
            designed_here: owned,
        },
    })
}

pub fn inspect(bytes: &[u8], page: &PdfPage<'_>, index: i32, widget: usize) -> Result<Selection> {
    let pdf = Document::load_mem(bytes)?;
    let tree = Tree::read(&pdf, index)?;
    Ok(target(&pdf, page, &tree, widget)?.selection)
}

fn attributes(d: &mut Dictionary, spec: &Spec, flags: i64) {
    d.set("T", text_string(&spec.name));
    if spec.tooltip.is_empty() {
        d.remove(b"TU");
    } else {
        d.set("TU", text_string(&spec.tooltip));
    }
    d.set(
        "Ff",
        if spec.required {
            flags | REQUIRED
        } else {
            flags & !REQUIRED
        },
    );
}

fn field_rect(bounds: PdfRect) -> Vec<Object> {
    [
        bounds.left().value,
        bounds.bottom().value,
        bounds.right().value,
        bounds.top().value,
    ]
    .map(Object::Real)
    .into()
}

fn placement(
    page: &PdfPage<'_>,
    spec: &Spec,
    bounds: Rect,
    first: usize,
    old_count: usize,
) -> Result<Vec<Rect>> {
    let full = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
    ensure!(
        bounds.is_finite() && bounds.is_positive() && full.expand(0.00002).contains_rect(bounds),
        "欄位必須位於頁面內"
    );
    let count = spec.count();
    let mut areas = Vec::with_capacity(count);
    for i in 0..count {
        let mut rect = bounds.intersect(full);
        if count > 1 {
            let height = bounds.height() / count as f32;
            let pad = height * 0.05;
            rect.min.y = bounds.min.y + height * i as f32 + if i == 0 { 0. } else { pad };
            rect.max.y =
                bounds.min.y + height * (i + 1) as f32 - if i + 1 == count { 0. } else { pad };
        }
        let w = rect.width() * page.width().value;
        let h = rect.height() * page.height().value;
        let (min_w, min_h) = match spec.kind {
            Kind::Checkbox => (9., 9.),
            Kind::Radio => (38., 14.),
            Kind::List | Kind::MultiList | Kind::Multiline => (36., 26.),
            _ => (28., 13.),
        };
        ensure!(
            w >= min_w && h >= min_h,
            "欄位太小，每個「{}」至少需要 {min_w} × {min_h} pt",
            spec.kind.label()
        );
        areas.push(rect);
    }
    for (i, annotation) in page.annotations().iter().enumerate() {
        if (first..first + old_count).contains(&i)
            || annotation.is_hidden()
            || annotation.is_printable_but_not_viewable()
        {
            continue;
        }
        if matches!(
            annotation.annotation_type(),
            PdfPageAnnotationType::Widget | PdfPageAnnotationType::Link
        ) {
            let occupied = viewport_bounds(page, annotation.bounds()?)?;
            ensure!(
                !areas
                    .iter()
                    .any(|r| r.shrink(0.0001).intersect(occupied).is_positive()),
                "欄位會遮住其他表單或連結，請調整位置"
            );
        }
    }
    Ok(areas)
}

fn text_values(pdf: &Document, dict: &Dictionary, key: &[u8]) -> Result<Vec<String>> {
    if !dict.has(key) {
        return Ok(Vec::new());
    }
    let entry = dict.get_deref(key, pdf)?;
    Ok(match entry {
        Object::Null => Vec::new(),
        Object::Array(a) => a.iter().map(decode_text_string).collect::<Result<_, _>>()?,
        _ => vec![decode_text_string(entry)?],
    })
}

fn choice_values(
    pdf: &Document,
    node: &mut Dictionary,
    spec: &Spec,
    old: Option<&Spec>,
) -> Result<Vec<usize>> {
    let mut indexes = Vec::new();
    for key in [b"V".as_slice(), b"DV".as_slice()] {
        let values = text_values(pdf, node, key)?;
        for value in values {
            if let Some(pos) = spec.choices.iter().position(|v| *v == value) {
                if key == b"V" {
                    indexes.push(pos);
                }
            } else {
                ensure!(
                    spec.kind == Kind::EditableDropdown
                        && !old.is_some_and(|s| s.choices.contains(&value)),
                    "「{value}」仍是已填寫或預設的選項，請保留該項或先修改表單值"
                );
            }
        }
    }
    node.set(
        "Opt",
        spec.choices
            .iter()
            .map(|v| text_string(v))
            .collect::<Vec<_>>(),
    );
    node.remove(b"TI");
    indexes.sort_unstable();
    if indexes.is_empty() {
        node.remove(b"I");
    } else {
        node.set(
            "I",
            indexes
                .iter()
                .map(|n| Object::Integer(*n as i64))
                .collect::<Vec<_>>(),
        );
        if spec.kind == Kind::MultiList && indexes.len() > 1 {
            node.set(
                "V",
                indexes
                    .iter()
                    .map(|n| text_string(&spec.choices[*n]))
                    .collect::<Vec<_>>(),
            );
        }
    }
    Ok(indexes)
}

pub fn line_breaks(value: &str) -> String {
    value.replace("\r\n", "\n").replace('\r', "\n")
}

// The text layer of a widget is independent of the displayed page. Changing
// only Rect would scale the previous appearance and distort its glyphs.
fn set_variable(
    pdf: &mut Document,
    field: &mut Dictionary,
    spec: &Spec,
    old: Option<&Spec>,
    frame: appearance::Frame,
) -> Result<()> {
    let selected = if spec.kind.choices() {
        choice_values(pdf, field, spec, old)?
    } else {
        Vec::new()
    };
    let values;
    let lines = if matches!(spec.kind, Kind::List | Kind::MultiList) {
        &spec.choices
    } else {
        values = text_values(pdf, field, b"V")?;
        ensure!(values.len() <= 1, UNSUPPORTED);
        &values
    };
    field.set("AP", frame.variable(pdf, spec.kind, lines, &selected)?);
    Ok(())
}

// PDFium performs the normal focus, field validation and value update first.
// Regenerate only RDF's own simple fields so CJK text remains visible even
// when a recipient does not have the font chosen by the system installed.
pub fn refresh_variable(
    bytes: &[u8],
    page: &PdfPage<'_>,
    index: i32,
    widget: usize,
) -> Result<Vec<u8>> {
    let mut pdf = Document::load_mem(bytes)?;
    let tree = Tree::read(&pdf, index)?;
    let item = target(&pdf, page, &tree, widget)?;
    let spec = &item.selection.spec;
    ensure!(
        item.owned && !matches!(spec.kind, Kind::Radio | Kind::Checkbox),
        UNSUPPORTED
    );
    spec.validate()?;
    let mut field = pdf.get_dictionary(item.id)?.clone();
    let rotation = subdict(&pdf, &field, b"MK")?.get(b"R")?.as_i64()?;
    ensure!(matches!(rotation, 0 | 90 | 180 | 270), UNSUPPORTED);
    let frame = appearance::Frame::new(page.annotations().get(widget)?.bounds()?, rotation);
    set_variable(&mut pdf, &mut field, spec, Some(spec), frame)?;
    pdf.objects.insert(item.id, Object::Dictionary(field));
    tree.save(pdf)
}

// Editing root fields in place retains references in annotations and the
// AcroForm field list. Child radio widgets are replaced as one group.
impl Change {
    pub fn apply(&self, bytes: &[u8], page: &PdfPage<'_>, index: i32) -> Result<Outcome> {
        let mut pdf = Document::load_mem(bytes)?;
        let mut tree = Tree::read(&pdf, index)?;
        let old = match self {
            Self::Add { .. } => None,
            Self::Update { widget, name, .. } | Self::Remove { widget, name } => {
                let target = target(&pdf, page, &tree, *widget)?;
                ensure!(
                    target.selection.spec.name == *name,
                    "欄位已變更，請重新選取"
                );
                Some(target)
            }
        };
        let first = old
            .as_ref()
            .map_or(tree.annotations.len(), |o| o.selection.widget);
        let old_count = old.as_ref().map_or(0, |o| o.selection.spec.count());
        let (bounds, spec) = match self {
            Self::Add { bounds, spec } | Self::Update { bounds, spec, .. } => (*bounds, spec),
            Self::Remove { .. } => {
                let old = old.context(UNSUPPORTED)?;
                advanced::may_remove(&pdf, &tree, old.id)?;
                let calculations = array(&pdf, &tree.form, b"CO")?;
                ensure!(
                    !calculations
                        .iter()
                        .any(|o| o.as_reference().ok() == Some(old.id)),
                    UNSUPPORTED
                );
                tree.fields.remove(old.field_slot);
                tree.annotations.drain(first..first + old_count);
                return Ok(Outcome {
                    bytes: tree.save(pdf)?,
                    first,
                    old_count,
                    new_count: 0,
                    name: None,
                    areas: Vec::new(),
                });
            }
        };
        spec.validate()?;
        if let Some(previous) = &old {
            ensure!(
                spec.kind == previous.selection.spec.kind,
                "不能變更已建立欄位的種類"
            );
            ensure!(
                previous.owned || spec.choices == previous.selection.spec.choices,
                UNSUPPORTED
            );
            if !previous.owned {
                let delta = (bounds.size() - previous.selection.bounds.size()).abs();
                ensure!(
                    delta.max_elem() <= 0.00001,
                    "請保留匯入欄位的原有大小，避免文字變形"
                );
            }
        }
        tree.check_name(&pdf, old.as_ref().map(|o| o.id), &spec.name)?;
        let areas = placement(page, spec, bounds, first, old_count)?;
        let rotation = match page.rotation()? {
            PdfPageRenderRotation::None => 0,
            PdfPageRenderRotation::Degrees90 => 90,
            PdfPageRenderRotation::Degrees180 => 180,
            PdfPageRenderRotation::Degrees270 => 270,
        };
        let (id, mut field, field_flags) = if let Some(previous) = &old {
            let field = pdf.get_dictionary(previous.id)?.clone();
            let flags = flags(&pdf, &field)?;
            (previous.id, field, flags)
        } else {
            let id = pdf.new_object_id();
            tree.fields.push(Object::Reference(id));
            let (ft, ff) = spec.kind.field_type();
            (id, dictionary! {"FT"=>ft,"RDFLayout"=>1}, ff)
        };
        attributes(&mut field, spec, field_flags);
        let mut widgets = Vec::new();
        if spec.kind == Kind::Radio {
            let value = radio_selection(&pdf, &field, old.as_ref(), spec)?;
            let selected = value.map_or_else(|| String::from("Off"), radio_name);
            field.set("V", Object::Name(selected.into_bytes()));
            field.set(
                "RDFLabels",
                spec.choices
                    .iter()
                    .map(|v| text_string(v))
                    .collect::<Vec<_>>(),
            );
            for (i, (label, area)) in spec.choices.iter().zip(&areas).enumerate() {
                let rect = document_rect(page, *area)?;
                let mut widget = widget_dict(tree.page, rect, rotation);
                let name = radio_name(i);
                let ap =
                    appearance::Frame::new(rect, rotation).button(&mut pdf, &name, Some(label))?;
                widget.set("AP", ap);
                widget.set("Parent", id);
                widget.set("Contents", text_string(label));
                widget.set(
                    "AS",
                    if value == Some(i) {
                        name.as_str()
                    } else {
                        "Off"
                    },
                );
                widgets.push(Object::Reference(pdf.add_object(widget)));
            }
            field.set("Kids", widgets.clone());
        } else {
            let rect = document_rect(page, areas[0])?;
            if old.is_none() {
                field.extend(&widget_dict(tree.page, rect, rotation));
            }
            field.set("Rect", field_rect(rect));
            let owned = old.as_ref().is_none_or(|o| o.owned);
            if owned {
                if spec.tooltip.is_empty() {
                    field.remove(b"Contents");
                } else {
                    field.set("Contents", text_string(&spec.tooltip));
                }
                let frame = appearance::Frame::new(rect, rotation);
                if let Ok(mk) = field.get_mut(b"MK").and_then(Object::as_dict_mut) {
                    mk.set("R", rotation);
                }
                if spec.kind == Kind::Checkbox {
                    if old.is_none() {
                        field.set("AS", "Off");
                        field.set("V", "Off");
                    }
                    field.set("AP", frame.button(&mut pdf, "Yes", None)?);
                } else {
                    if old.is_none() {
                        let font = appearance::default_font(&mut pdf, &mut tree.form)?;
                        field.set(
                            "DA",
                            Object::string_literal(format!("/{font} 11 Tf 0.08 0.16 0.27 rg")),
                        );
                    }
                    set_variable(
                        &mut pdf,
                        &mut field,
                        spec,
                        old.as_ref().map(|o| &o.selection.spec),
                        frame,
                    )?;
                }
            }
            widgets.push(Object::Reference(id));
        }
        let new_count = widgets.len();
        tree.annotations.splice(first..first + old_count, widgets);
        pdf.objects.insert(id, Object::Dictionary(field));
        Ok(Outcome {
            bytes: tree.save(pdf)?,
            first,
            old_count,
            new_count,
            name: Some(spec.name.clone()),
            areas,
        })
    }
}

fn radio_name(i: usize) -> String {
    format!("Choice{}", i + 1)
}

fn radio_selection(
    pdf: &Document,
    field: &Dictionary,
    old: Option<&Target>,
    new: &Spec,
) -> Result<Option<usize>> {
    let Some(old) = old else { return Ok(None) };
    let value = field.get_deref(b"V", pdf)?.as_name()?;
    if value == b"Off" {
        return Ok(None);
    }
    let (_, chosen) = old
        .selection
        .spec
        .choices
        .iter()
        .enumerate()
        .find(|(i, _)| radio_name(*i).as_bytes() == value)
        .context(UNSUPPORTED)?;
    Ok(Some(
        new.choices
            .iter()
            .position(|s| s == chosen)
            .context("請保留已選取的按鈕，或先在表單選擇另一項")?,
    ))
}

fn widget_dict(page: ObjectId, bounds: PdfRect, rotation: i64) -> Dictionary {
    dictionary! {
        "Type"=>"Annot","Subtype"=>"Widget","F"=>4,"P"=>page,"Rect"=>field_rect(bounds),
        "BS"=>dictionary!{"W"=>1,"S"=>"S"},
        "MK"=>dictionary!{"BC"=>vec![0.29.into(),0.42.into(),0.61.into()],
            "BG"=>vec![0.95.into(),0.97.into(),1.into()],"R"=>rotation}
    }
}

impl Outcome {
    pub fn verify(&self, before: &PdfPage<'_>, after: &PdfPage<'_>) -> Result<()> {
        let msg = "無法保留其他表單欄位，文件未更改";
        ensure!(
            before.annotations().len() + self.new_count
                == after.annotations().len() + self.old_count,
            msg
        );
        for (i, item) in before.annotations().iter().enumerate() {
            if (self.first..self.first + self.old_count).contains(&i) {
                continue;
            }
            let j = if i < self.first {
                i
            } else {
                i - self.old_count + self.new_count
            };
            let new = after.annotations().get(j)?;
            ensure!(item.annotation_type() == new.annotation_type(), msg);
            if let Some(old) = item.as_form_field() {
                let field = new.as_form_field().context(msg)?;
                ensure!(
                    old.name() == field.name()
                        && crate::pdf::form_value(old) == crate::pdf::form_value(field),
                    msg
                );
            }
        }
        for (offset, expected) in self.areas.iter().enumerate() {
            let a = after.annotations().get(self.first + offset)?;
            let f = a.as_form_field().context("重新開啟後找不到表單欄位")?;
            ensure!(
                f.name() == self.name && crate::pdf::form_value(f).is_some(),
                "無法確認欄位名稱或種類，文件未更改"
            );
            let actual = viewport_bounds(after, a.bounds()?)?;
            ensure!(
                (actual.min - expected.min).length() < 0.001
                    && (actual.max - expected.max).length() < 0.001,
                "無法確認欄位位置，文件未更改"
            );
        }
        Ok(())
    }
}
