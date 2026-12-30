//! Exercises field creation and modification against the same PDFium
//! instance used by the rest of the Windows workflow.
use super::*;
use crate::form_design::{Change, Kind, Spec, inspect};

fn spec(kind: Kind, name: &str) -> Spec {
    Spec {
        kind,
        name: name.into(),
        tooltip: format!("Enter {name}"),
        required: kind == Kind::Text,
        choices: if kind.choices() {
            vec!["Morning".into(), "Afternoon".into(), "Evening".into()]
        } else {
            Vec::new()
        },
    }
}

fn area(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

fn field(name: &str, kind: Kind, bounds: Rect) -> Edit {
    Edit::Design(Change::Add {
        spec: spec(kind, name),
        bounds,
    })
}

fn fill(index: usize, value: FormValue) -> Edit {
    Edit::FillForm {
        widget: index,
        value,
    }
}

fn choose(kind: ChoiceKind, selection: ChoiceSelection) -> FormValue {
    FormValue::Choice(ChoiceField {
        kind,
        labels: spec(Kind::List, "").choices,
        selection,
    })
}

fn save(doc: &mut Document<'_>, name: &str) -> Result<()> {
    if let Some(output) = std::env::var_os("RDF_VERIFY_EDIT") {
        doc.save(&Path::new(&output).join(name))?;
    }
    Ok(())
}

pub(super) fn verify(engine: &Engine) -> Result<()> {
    let mut doc = Document::new(example(engine)?, None);
    doc.edit(engine, 0, Edit::InsertBlank(Default::default()))?;
    let position = |x, y, value: &str, size, bold| Edit::Text {
        position: PagePosition { x, y },
        text: value.into(),
        style: placed_text::Style {
            size,
            bold,
            color: if bold { [26, 54, 96] } else { [50, 69, 92] },
        },
    };
    let labels = [
        (0.10, 0.08, "RDF / FIELD NOTES 02", 12., true),
        (0.10, 0.14, "Schedule a site visit", 24., true),
        (0.10, 0.20, "Contact name", 13., true),
        (0.55, 0.20, "Preferred session", 13., true),
        (0.10, 0.31, "Additional notes", 13., true),
        (0.55, 0.31, "Alternative time", 13., true),
        (0.10, 0.51, "Time of arrival", 13., true),
        (0.55, 0.51, "All suitable times", 13., true),
        (0.10, 0.70, "Briefing group", 13., true),
        (0.60, 0.758, "I have read the safety notes.", 11., false),
        (
            0.10,
            0.92,
            "Harbour survey    /    Visitor record",
            11.,
            false,
        ),
    ];
    for (x, y, value, size, bold) in labels {
        doc.edit(
            engine,
            1,
            position(x, y, &value.replace("    ", " "), size, bold),
        )?;
    }
    save(&mut doc, "Schedule.pdf")?;
    let initial = doc.revision;
    let placements = [
        ("Contact", Kind::Text, area(0.1, 0.215, 0.35, 0.045)),
        ("Session", Kind::Dropdown, area(0.55, 0.215, 0.35, 0.045)),
        ("Notes", Kind::Multiline, area(0.1, 0.325, 0.35, 0.117)),
        (
            "Alternative",
            Kind::EditableDropdown,
            area(0.55, 0.325, 0.35, 0.045),
        ),
        ("Arrival", Kind::List, area(0.1, 0.525, 0.35, 0.11)),
        (
            "Availability",
            Kind::MultiList,
            area(0.55, 0.525, 0.35, 0.11),
        ),
        ("Briefing", Kind::Radio, area(0.10, 0.715, 0.35, 0.124)),
        ("Confirmed", Kind::Checkbox, area(0.55, 0.738, 0.036, 0.025)),
    ];
    for (name, kind, bounds) in placements {
        doc.edit(engine, 1, field(name, kind, bounds))
            .with_context(|| format!("add {name}"))?;
        if name == "Contact" {
            doc.restore(engine, true)?;
            assert_eq!(doc.revision, initial);
            assert!(text_layer(&doc.pdf, 1)?.fields.is_empty());
            doc.restore(engine, false)?;
        }
    }
    save(&mut doc, "Designed.pdf")?;
    let revision = doc.revision;
    for bad in [
        field("Contact", Kind::Text, area(0.55, 0.385, 0.32, 0.045)),
        field("A.B", Kind::Text, area(0.55, 0.385, 0.32, 0.045)),
        field("Overlap", Kind::Checkbox, area(0.1, 0.215, 0.03, 0.023)),
        field("Outside", Kind::List, area(0.83, 0.215, 0.22, 0.045)),
        field("Tiny", Kind::Radio, area(0.4, 0.5, 0.08, 0.02)),
    ] {
        assert!(doc.edit(engine, 1, bad).is_err());
        assert_eq!(doc.revision, revision);
    }
    let draft = text_layer(&doc.pdf, 1)?;
    assert_eq!(draft.fields.len(), 10);
    assert_eq!(draft.fields[0].label(), "Contact · Enter Contact（必填）");
    assert_eq!(draft.fields[7].label(), "Briefing · Afternoon");
    assert!(
        draft.fields[6..9]
            .iter()
            .all(|field| field.value == FormValue::Radio(false))
    );
    // Long text stays inside the page, but the row below crosses the field.
    let corr = placed_text::paragraph::Change {
        start: draft.runs[2].object,
        originals: vec![draft.runs[2].text.clone()],
        text: "Your name\nThis line covers the field".into(),
        width: 190.,
        leading: 1.4,
        alignment: placed_text::paragraph::Alignment::Left,
        source: placed_text::paragraph::Alignment::Left,
        local_font: false,
    };
    let error = doc.edit(engine, 1, Edit::Paragraph(corr)).unwrap_err();
    assert!(error.to_string().contains("表單"), "{error:?}");
    assert_eq!(doc.revision, revision);
    let values = [
        fill(
            0,
            FormValue::Text {
                value: "Mira Chen".into(),
                multiline: false,
            },
        ),
        fill(
            1,
            choose(ChoiceKind::Dropdown, ChoiceSelection::Options(vec![1])),
        ),
        fill(
            2,
            FormValue::Text {
                value: "Meet at the east pier.".into(),
                multiline: true,
            },
        ),
        fill(
            3,
            choose(
                ChoiceKind::EditableDropdown,
                ChoiceSelection::Custom("Noon".into()),
            ),
        ),
        fill(
            4,
            choose(ChoiceKind::List, ChoiceSelection::Options(vec![0])),
        ),
        fill(
            5,
            choose(ChoiceKind::MultiList, ChoiceSelection::Options(vec![0, 2])),
        ),
        fill(6, FormValue::Radio(true)),
        fill(8, FormValue::Radio(true)),
        fill(9, FormValue::Checkbox(true)),
    ];
    for (i, edit) in values.into_iter().enumerate() {
        doc.edit(engine, 1, edit)
            .with_context(|| format!("fill step {i}"))?;
    }
    let completed = text_layer(&doc.pdf, 1)?;
    assert_eq!(
        completed
            .fields
            .iter()
            .filter(|f| f.value == FormValue::Radio(true))
            .count(),
        1
    );
    assert!(completed.fields[8].value == FormValue::Radio(true));
    let stored = lopdf::Document::load_mem(&doc.snapshot()?.bytes)?;
    let chosen = annotation_edit::annotation(&stored, 1, 8)?;
    assert_eq!(chosen.get(b"AS")?.as_name()?, b"Choice3");
    assert_eq!(
        chosen
            .get_deref(b"Parent", &stored)?
            .as_dict()?
            .get(b"V")?
            .as_name()?,
        b"Choice3"
    );
    save(&mut doc, "Completed.pdf")?;
    verify_multiline(engine, &mut doc)?;
    let inspect_at = |doc: &Document<'_>, i| -> Result<form_design::Selection> {
        inspect(&doc.snapshot()?.bytes, &doc.pdf.pages().get(1)?, 1, i)
    };
    let old = inspect_at(&doc, 0)?;
    assert!(old.spec.required);
    let mut revised = old.spec.clone();
    revised.name = "Visitor name".into();
    revised.tooltip = "Name on pass".into();
    revised.required = false;
    let update = |old: &form_design::Selection, spec: Spec, bounds| {
        Edit::Design(Change::Update {
            widget: old.widget,
            name: old.spec.name.clone(),
            spec,
            bounds,
        })
    };
    doc.edit(
        engine,
        1,
        update(&old, revised, area(0.12, 0.215, 0.32, 0.045)),
    )?;
    doc.restore(engine, true)?;
    assert_eq!(inspect_at(&doc, 0)?.spec.name, "Contact");
    doc.restore(engine, false)?;
    let old = inspect_at(&doc, 5)?;
    let mut revised = old.spec.clone();
    revised.choices.remove(0);
    assert!(
        doc.edit(engine, 1, update(&old, revised, old.bounds))
            .is_err()
    );
    let mut revised = old.spec.clone();
    revised.choices.swap(0, 1);
    revised.choices.push("Flexible".into());
    doc.edit(engine, 1, update(&old, revised, old.bounds))?;
    let old = inspect_at(&doc, 8)?;
    assert_eq!(old.widget, 6);
    let mut revised = old.spec.clone();
    revised.choices.swap(1, 2);
    revised.choices.push("Flexible".into());
    doc.edit(engine, 1, update(&old, revised, old.bounds))?;
    let remove = |widget, name: &str| {
        Edit::Design(Change::Remove {
            widget,
            name: name.into(),
        })
    };
    doc.edit(engine, 1, remove(8, "Briefing"))?;
    assert_eq!(text_layer(&doc.pdf, 1)?.fields.len(), 7);
    doc.restore(engine, true)?;
    doc.edit(engine, 1, remove(2, "Notes"))?;
    doc.restore(engine, true)?;
    doc.restore(engine, false)?;
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("forms.pdf");
    doc.save(&file)?;
    save(&mut doc, "Revised.pdf")?;
    let final_copy = open(engine, file)?;
    let fields = text_layer(&final_copy.pdf, 1)?.fields;
    assert_eq!(fields.len(), 10);
    assert_eq!(fields[0].name, "Visitor name");
    assert!(matches!(&fields[0].value,FormValue::Text{value,..} if value=="Mira Chen"));
    assert!(
        matches!(&fields[1].value,FormValue::Choice(choice) if choice.selection==ChoiceSelection::Options(vec![1]))
    );
    assert!(
        matches!(&fields[2].value,FormValue::Choice(choice) if choice.selection==ChoiceSelection::Custom("Noon".into()))
    );
    assert!(
        matches!(&fields[4].value,FormValue::Choice(choice) if choice.selection==ChoiceSelection::Options(vec![1,2]))
    );
    assert_eq!(
        fields
            .iter()
            .filter(|f| f.value == FormValue::Radio(true))
            .count(),
        1
    );
    assert!(fields[6].value == FormValue::Radio(true));
    assert!(fields[9].value == FormValue::Checkbox(true));
    assert!(!inspect_at(&final_copy, 0)?.spec.required);
    verify_imported(engine)?;
    verify_rotated(engine)?;
    Ok(())
}

fn verify_multiline<'a>(engine: &'a Engine, doc: &mut Document<'a>) -> Result<()> {
    let original = doc.revision;
    let cjk = cfg!(windows) && Path::new("C:/Windows/Fonts/msjh.ttc").exists();
    let (person, message) = if cjk {
        (
            "林嘉欣",
            "星期四上午十點，請大家準時到東碼頭集合，一齊出發。\n帶備地圖。",
        )
    } else {
        (
            "Lin",
            "Please meet at the east pier on Thursday morning for the survey.\nBring a map.",
        )
    };
    let input = |value: &str, multiline| FormValue::Text {
        value: value.into(),
        multiline,
    };
    doc.edit(engine, 1, fill(0, input(person, false)))?;
    doc.edit(engine, 1, fill(2, input(message, true)))?;
    let area_before = inspect(&doc.snapshot()?.bytes, &doc.pdf.pages().get(1)?, 1, 0)?;
    doc.edit(
        engine,
        1,
        Edit::Design(Change::Update {
            widget: 0,
            name: area_before.spec.name.clone(),
            spec: area_before.spec,
            bounds: area(0.10, 0.215, 0.255, 0.059),
        }),
    )?;
    save(doc, "Multiline.pdf")?;
    let source = doc.snapshot()?;
    let pdf = lopdf::Document::load_mem(&source.bytes)?;
    for widget in [0, 2] {
        let field = annotation_edit::annotation(&pdf, 1, widget)?;
        let ap = field
            .get_deref(b"AP", &pdf)?
            .as_dict()?
            .get_deref(b"N", &pdf)?
            .as_stream()?;
        let bbox = ap.dict.get(b"BBox")?.as_array()?;
        let bounds = doc
            .pdf
            .pages()
            .get(1)?
            .annotations()
            .get(widget)?
            .bounds()?;
        assert!((bbox[2].as_float()? - bounds.width().value).abs() < 0.001);
        assert!((bbox[3].as_float()? - bounds.height().value).abs() < 0.001);
        if widget == 2 {
            let stream = ap.get_plain_content()?;
            assert!(stream.windows(3).filter(|w| *w == b" Tj").count() >= 3);
        }
        if cjk {
            let f = ap
                .dict
                .get(b"Resources")?
                .as_dict()?
                .get(b"Font")?
                .as_dict()?
                .get_deref(b"F0", &pdf)?
                .as_dict()?;
            assert!(f.has(b"ToUnicode"));
        }
    }
    let reopened = source.bytes.open(engine, None)?;
    let data = text_layer(&reopened, 1)?;
    assert!(data.fields[0].value == input(person, false));
    assert!(data.fields[2].value == input(message, true));
    let id = doc.revision;
    assert!(
        doc.edit(engine, 1, fill(0, input(&"W".repeat(80), false)))
            .is_err()
    );
    assert_eq!(doc.revision, id);
    doc.edit(engine, 1, fill(2, input("", true)))?;
    assert!(text_layer(&doc.pdf, 1)?.fields[2].value == input("", true));
    for _ in 0..4 {
        doc.restore(engine, true)?;
    }
    assert_eq!(doc.revision, original);
    Ok(())
}

fn verify_imported(engine: &Engine) -> Result<()> {
    let data = include_bytes!("../../tests/fixtures/phase4-navigation.pdf");
    let mut doc = Document::new(engine.load_pdf_from_byte_slice(data, None)?, None);
    let initial = text_layer(&doc.pdf, 0)?;
    let before = doc.snapshot()?;
    let mut selected = inspect(
        &before.bytes,
        &doc.pdf.pages().get(0)?,
        0,
        initial.fields[0].index,
    )?;
    assert!(!selected.designed_here);
    let revision = doc.revision;
    let mut resize = selected.bounds;
    resize.max.x -= 0.025;
    assert!(
        doc.edit(
            engine,
            0,
            Edit::Design(Change::Update {
                widget: selected.widget,
                name: selected.spec.name.clone(),
                bounds: resize,
                spec: selected.spec.clone()
            })
        )
        .is_err()
    );
    assert_eq!(revision, doc.revision);
    let name = selected.spec.name.clone();
    selected.spec.required = true;
    selected.spec.tooltip = "Updated".into();
    doc.edit(
        engine,
        0,
        Edit::Design(Change::Update {
            widget: selected.widget,
            name,
            bounds: selected.bounds,
            spec: selected.spec,
        }),
    )?;
    doc.edit(
        engine,
        0,
        field(
            "Confirmation",
            Kind::Checkbox,
            area(0.12, 0.82, 0.045, 0.035),
        ),
    )?;
    let fields = text_layer(&doc.pdf, 0)?.fields;
    assert_eq!(fields.len(), initial.fields.len() + 1);
    for (a, b) in initial.fields.iter().zip(&fields) {
        assert!(a.value == b.value);
        assert_eq!(a.name, b.name);
    }
    save(&mut doc, "Extended.pdf")?;
    Ok(())
}

fn verify_rotated(engine: &Engine) -> Result<()> {
    let mut doc = Document::new(example(engine)?, None);
    doc.edit(engine, 0, Edit::InsertBlank(Default::default()))?;
    doc.edit(
        engine,
        1,
        Edit::Crop(Rect::from_min_max(pos2(0.1, 0.12), pos2(0.9, 0.93))),
    )?;
    for turn in 0..4 {
        if turn > 0 {
            doc.edit(engine, 1, Edit::Rotate)?;
        }
        let name = if cfg!(windows) { "時間" } else { "Time" };
        let mut list = spec(Kind::List, name);
        if cfg!(windows) && Path::new("C:/Windows/Fonts/msjh.ttc").exists() {
            list.choices = vec!["早上".into(), "下午".into(), "晚上".into()];
        }
        doc.edit(
            engine,
            1,
            Edit::Design(Change::Add {
                spec: list.clone(),
                bounds: area(0.15, 0.18, 0.37, 0.22),
            }),
        )?;
        let values = FormValue::Choice(ChoiceField {
            kind: ChoiceKind::List,
            labels: list.choices,
            selection: ChoiceSelection::Options(vec![1]),
        });
        doc.edit(engine, 1, fill(0, values))?;
        doc.edit(
            engine,
            1,
            field("Approved", Kind::Checkbox, area(0.15, 0.5, 0.05, 0.05)),
        )?;
        doc.edit(engine, 1, fill(1, FormValue::Checkbox(true)))?;
        save(&mut doc, &format!("RotatedForm-{turn}.pdf"))?;
        for _ in 0..4 {
            doc.restore(engine, true)?;
        }
    }
    Ok(())
}
