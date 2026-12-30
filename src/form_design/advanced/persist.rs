//! Maintain native widget order, /V and /AP. The optional RDFRule dictionary
//! contains validated mode names, decimal strings and same-page references.
use super::*;

const LIMIT: &str = "本頁欄位過多，請分頁處理";

impl Rule {
    fn read(pdf: &Document, field: &Dictionary, ids: &HashMap<ObjectId, usize>) -> Result<Self> {
        if !field.has(b"RDFRule") {
            return Ok(Self::default());
        }
        let dict = field.get_deref(b"RDFRule", pdf)?.as_dict()?;
        ensure!(dict.get(b"Version")?.as_i64()? == 1, INVALID);
        let mode = match dict.get(b"Mode")?.as_name()? {
            b"Number" => Mode::Number,
            b"Sum" => Mode::Sum,
            b"Average" => Mode::Average,
            b"Min" => Mode::Min,
            b"Max" => Mode::Max,
            _ => anyhow::bail!(INVALID),
        };
        ensure!(mode.calculated() == (flags(pdf, field)? & 1 != 0), INVALID);
        let mut rule = Self {
            mode,
            ..Default::default()
        };
        if mode.calculated() {
            let inputs = dict.get(b"Inputs")?.as_array()?;
            ensure!((1..=MAX_INPUTS).contains(&inputs.len()), INVALID);
            for obj in inputs {
                rule.inputs.push(*ids.get(&id_of(obj)?).context(INVALID)?);
            }
        } else {
            rule.min = string(pdf, dict, b"Min")?;
            rule.max = string(pdf, dict, b"Max")?;
            ensure!(rule.min.len() <= 64 && rule.max.len() <= 64, INVALID);
        }
        Ok(rule)
    }

    fn write(&self, field: &mut Dictionary, ids: &HashMap<usize, ObjectId>) -> Result<()> {
        let mode = match self.mode {
            Mode::Plain => {
                field.remove(b"RDFRule");
                return Ok(());
            }
            Mode::Number => "Number",
            Mode::Sum => "Sum",
            Mode::Average => "Average",
            Mode::Min => "Min",
            Mode::Max => "Max",
        };
        let mut dictionary = dictionary! {"Version"=>1,"Mode"=>mode};
        if self.mode.calculated() {
            let mut references = vec![];
            for id in &self.inputs {
                references.push(Object::Reference(*ids.get(id).context(INVALID)?));
            }
            dictionary.set("Inputs", references);
        } else {
            for (name, value) in [("Min", &self.min), ("Max", &self.max)] {
                if !value.trim().is_empty() {
                    dictionary.set(name, text_string(value.trim()));
                }
            }
        }
        field.set("RDFRule", dictionary);
        Ok(())
    }
}

pub(in crate::form_design) fn may_remove(pdf: &Document, tree: &Tree, id: ObjectId) -> Result<()> {
    for entry in &tree.fields {
        let (_, obj) = pdf.dereference(entry)?;
        let field = obj.as_dict()?;
        if field.has(b"RDFRule") {
            let rule = field.get_deref(b"RDFRule", pdf)?.as_dict()?;
            if let Ok(inputs) = rule.get(b"Inputs") {
                ensure!(
                    !inputs
                        .as_array()?
                        .iter()
                        .any(|o| o.as_reference().ok() == Some(id)),
                    "這個欄位正用於計算，請先在「進階表單」移除來源"
                );
            }
        }
    }
    Ok(())
}

fn value(pdf: &Document, field: &Dictionary, kind: Kind) -> Result<String> {
    if matches!(kind, Kind::Checkbox | Kind::Radio) {
        let picked = field
            .get_deref(b"V", pdf)
            .and_then(Object::as_name)
            .is_ok_and(|v| v != b"Off" && !v.is_empty());
        Ok(if picked {
            "✓".to_owned()
        } else {
            String::new()
        })
    } else {
        let values = text_values(pdf, field, b"V")?;
        ensure!(
            values.len() <= 512 && values.iter().map(String::len).sum::<usize>() <= 64 * 1024,
            LIMIT
        );
        Ok(values.join(", "))
    }
}

pub(super) fn existing(
    pdf: &Document,
    page: &PdfPage<'_>,
    tree: &Tree,
) -> Result<(Vec<Row>, usize)> {
    ensure!(tree.annotations.len() == page.annotations().len(), STALE);
    ensure!(
        tree.annotations.len() <= 4096 && tree.fields.len() <= 20_000,
        LIMIT
    );
    let mut rows = Vec::new();
    let mut ids = HashMap::new();
    let mut skipped = 0;
    let mut next = 0;
    for (index, annotation) in page.annotations().iter().enumerate() {
        if index < next || annotation.annotation_type() != PdfPageAnnotationType::Widget {
            continue;
        }
        let Ok(item) = inspect_target(pdf, page, tree, index, true) else {
            skipped += 1;
            continue;
        };
        let spec = item.selection.spec;
        let field = pdf.get_dictionary(item.id)?;
        if item.selection.widget != index || spec.name.is_empty() || spec.name.len() > 512 {
            skipped += 1;
            continue;
        }
        let widgets = spec.count();
        let raw = value(pdf, field, spec.kind)?;
        next = index + widgets;
        ensure!(ids.insert(item.id, index).is_none(), UNSUPPORTED);
        rows.push(Row {
            id: index,
            origin: Origin::Existing {
                widgets,
                owned: item.owned,
            },
            name: spec.name,
            kind: spec.kind,
            required: spec.required,
            selected: true,
            bounds: item.selection.bounds,
            value: raw,
            rule: Rule::default(),
        });
        ensure!(rows.len() <= MAX_FIELDS, LIMIT);
    }
    for (id, index) in &ids {
        let row = rows.iter_mut().find(|r| r.id == *index).context(STALE)?;
        row.rule = Rule::read(pdf, pdf.get_dictionary(*id)?, &ids)?;
        ensure!(!row.rule.mode.calculated() || row.can_calculate(), INVALID);
    }
    Ok((rows, skipped))
}

fn set_result(pdf: &mut Document, field: &mut Dictionary, row: &Row, value: &str) -> Result<()> {
    ensure!(row.kind == Kind::Text && row.can_calculate(), INVALID);
    let rect = field.get_deref(b"Rect", pdf)?.as_array()?;
    ensure!(rect.len() == 4, INVALID);
    let rect = PdfRect::new_from_values(
        rect[1].as_float()?,
        rect[0].as_float()?,
        rect[3].as_float()?,
        rect[2].as_float()?,
    );
    ensure!(rect.width().value > 0. && rect.height().value > 0., INVALID);
    let rotation = subdict(pdf, field, b"MK")?.get(b"R")?.as_i64()?;
    ensure!(matches!(rotation, 0 | 90 | 180 | 270), INVALID);
    field.set("V", text_string(value));
    let spec = row.spec();
    set_variable(
        pdf,
        field,
        &spec,
        Some(&spec),
        appearance::Frame::new(rect, rotation),
    )
}

fn insert(pdf: &mut Document, page: &PdfPage<'_>, tree: &mut Tree, row: &Row) -> Result<ObjectId> {
    tree.check_name(pdf, None, &row.name)?;
    let rotation = page.rotation()?.as_degrees() as i64;
    let rect = document_rect(page, row.bounds)?;
    let mut field = widget_dict(tree.page, rect, rotation);
    let spec = row.spec();
    let (ft, flags) = row.kind.field_type();
    field.set("FT", ft);
    field.set("RDFLayout", 1);
    attributes(&mut field, &spec, flags);
    let frame = appearance::Frame::new(rect, rotation);
    match row.kind {
        Kind::Checkbox => {
            field.set("AS", "Off");
            field.set("V", "Off");
            field.set("AP", frame.button(pdf, "Yes", None)?);
        }
        Kind::Text | Kind::Multiline => {
            let font = appearance::default_font(pdf, &mut tree.form)?;
            field.set(
                "DA",
                Object::string_literal(format!("/{font} 11 Tf 0.08 0.16 0.27 rg")),
            );
            set_variable(pdf, &mut field, &spec, None, frame)?;
        }
        _ => anyhow::bail!(INVALID),
    }
    let id = pdf.add_object(field);
    tree.fields.push(Object::Reference(id));
    tree.annotations.push(Object::Reference(id));
    Ok(id)
}

fn reorder(objects: &mut [Object], order: &[ObjectId]) -> Result<()> {
    let managed = order.iter().copied().collect::<HashSet<_>>();
    ensure!(managed.len() == order.len(), STALE);
    let mut next = order.iter();
    for entry in objects {
        if entry.as_reference().is_ok_and(|id| managed.contains(&id)) {
            *entry = Object::Reference(*next.next().context(STALE)?);
        }
    }
    ensure!(next.next().is_none(), STALE);
    Ok(())
}

impl Plan {
    fn check_identity(&self, original: &Self) -> Result<()> {
        ensure!(
            self.page == original.page
                && self.revision == original.revision
                && self.rows.len() == original.rows.len(),
            STALE
        );
        for row in &original.rows {
            let proposed = self.rows.iter().find(|r| r.id == row.id).context(STALE)?;
            ensure!(
                proposed.origin == row.origin
                    && proposed.kind == row.kind
                    && proposed.bounds == row.bounds
                    && proposed.value == row.value
                    && (!row.origin.existing() || proposed.selected && proposed.name == row.name),
                STALE
            );
        }
        self.validate()?;
        ensure!(
            self.selected().any(|r| !r.origin.existing())
                || self.selected().ne(original.selected())
                || self.needs_recalculation(),
            "請調整欄位或勾選建議後再套用"
        );
        Ok(())
    }

    pub fn apply(
        &self,
        bytes: &[u8],
        page: &PdfPage<'_>,
        index: i32,
        revision: u64,
    ) -> Result<Vec<u8>> {
        let original = Self::inspect(bytes, page, index, revision)?;
        self.check_identity(&original)?;
        let mut pdf = Document::load_mem(bytes)?;
        let mut tree = Tree::read(&pdf, index)?;
        let mut ids = HashMap::new();
        let mut fields = vec![];
        let mut widgets = vec![];
        for row in self.selected() {
            let id = match row.origin {
                Origin::Existing { widgets: count, .. } => {
                    let item = inspect_target(&pdf, page, &tree, row.id, true)?;
                    for entry in tree
                        .annotations
                        .get(row.id..row.id + count)
                        .context(STALE)?
                    {
                        widgets.push(id_of(entry)?);
                    }
                    item.id
                }
                _ => {
                    placement(page, &row.spec(), row.bounds, page.annotations().len(), 0)?;
                    let id = insert(&mut pdf, page, &mut tree, row)?;
                    widgets.push(id);
                    id
                }
            };
            ids.insert(row.id, id);
            fields.push(id);
        }
        for row in self.selected() {
            let id = ids[&row.id];
            let mut field = pdf.get_dictionary(id)?.clone();
            let mut ff = flags(&pdf, &field)? & !(REQUIRED | 1);
            if row.required {
                ff |= REQUIRED;
            }
            if row.rule.mode.calculated() {
                ff |= 1;
            }
            field.set("Ff", ff);
            row.rule.write(&mut field, &ids)?;
            if row.rule.mode.calculated() {
                set_result(&mut pdf, &mut field, row, &row.result(&self.rows)?)?;
            }
            pdf.objects.insert(id, Object::Dictionary(field));
        }
        // Preserve all non-managed annotation slots and referenced IDs.
        // PDFium uses annotation-array order. Remove a conflicting explicit
        // row/column order only for a user-requested reordering.
        let old_order = tree.annotations.clone();
        reorder(&mut tree.annotations, &widgets)?;
        if old_order != tree.annotations {
            pdf.get_dictionary_mut(tree.page)?.remove(b"Tabs");
        }
        reorder(&mut tree.fields, &fields)?;
        tree.save(pdf)
    }

    pub fn verify(&self, bytes: &[u8], before: &PdfPage<'_>, after: &PdfPage<'_>) -> Result<()> {
        let pdf = Document::load_mem(bytes)?;
        let tree = Tree::read(&pdf, self.page)?;
        let (rows, skipped) = existing(&pdf, after, &tree)?;
        let msg = "無法核對欄位順序、規則或內容，文件未變更";
        let added = self.selected().filter(|r| !r.origin.existing()).count();
        ensure!(
            rows.len() == self.selected().count()
                && skipped == self.skipped
                && before.annotations().len() + added == after.annotations().len(),
            msg
        );
        let names = |rule: &Rule, items: &[Row]| {
            rule.inputs
                .iter()
                .filter_map(|id| items.iter().find(|r| r.id == *id).map(|r| r.name.clone()))
                .collect::<Vec<_>>()
        };
        for (row, new) in self.selected().zip(&rows) {
            ensure!(
                new.name == row.name
                    && new.kind == row.kind
                    && new.required == row.required
                    && new.rule.mode == row.rule.mode
                    && new.rule.min == row.rule.min.trim()
                    && new.rule.max == row.rule.max.trim()
                    && names(&new.rule, &rows) == names(&row.rule, &self.rows)
                    && new.value == row.result(&self.rows)?
                    && new.bounds.min.distance(row.bounds.min) < 0.0005
                    && new.bounds.max.distance(row.bounds.max) < 0.0005,
                msg
            );
            let annotation = after.annotations().get(new.id)?;
            let field = annotation.as_form_field().context(msg)?;
            ensure!(
                field.name().as_deref() == Some(&new.name)
                    && field.is_required() == row.required
                    && field.is_read_only() == row.rule.mode.calculated(),
                msg
            );
            if row.rule.mode.calculated() {
                let actual = field
                    .as_text_field()
                    .context(msg)?
                    .value()
                    .unwrap_or_default();
                ensure!(actual == new.value, msg);
            }
        }
        Ok(())
    }
}

// Called after the normal PDFium edit and before committing the revision.
// Invalid inputs and stale dependency references never reach the live document.
pub fn refresh(bytes: Vec<u8>, page: &PdfPage<'_>, index: i32, widget: usize) -> Result<Vec<u8>> {
    // Native PDFium emits regular (non-object-stream) dictionaries on save.
    if !bytes.windows(8).any(|w| w == b"/RDFRule") {
        return Ok(bytes);
    }
    let mut pdf = Document::load_mem(&bytes)?;
    let tree = Tree::read(&pdf, index)?;
    if !tree.annotations.iter().any(|o| {
        o.as_reference()
            .ok()
            .and_then(|id| pdf.get_dictionary(id).ok())
            .is_some_and(|d| d.has(b"RDFRule"))
    }) {
        return Ok(bytes);
    }
    let (rows, _) = existing(&pdf, page, &tree)?;
    if let Some(input) = rows.iter().find(|r| r.id == widget) {
        input
            .result(&rows)
            .with_context(|| format!("「{}」", input.name))?;
    }
    let mut changed = false;
    for row in rows
        .iter()
        .filter(|r| r.rule.mode.calculated() && r.rule.inputs.contains(&widget))
    {
        let result = row.result_after_edit(&rows, Some(widget))?;
        if result == row.value {
            continue;
        }
        let id = id_of(&tree.annotations[row.id])?;
        let mut field = pdf.get_dictionary(id)?.clone();
        set_result(&mut pdf, &mut field, row, &result)?;
        pdf.objects.insert(id, Object::Dictionary(field));
        changed = true;
    }
    if changed { tree.save(pdf) } else { Ok(bytes) }
}
