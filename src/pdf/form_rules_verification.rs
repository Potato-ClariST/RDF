//! Native PDFium integration against isolated synthetic pages only.
use super::*;
use crate::form_design::advanced::{Mode, Origin, Plan, Rule};
use lopdf::{Document as Pdf, Object, Stream, dictionary};
use std::fs;

fn sample() -> Result<Vec<u8>> {
    let mut pdf = Pdf::with_version("1.7");
    let root = pdf.new_object_id();
    let plain =
        pdf.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"});
    let heavy = pdf
        .add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica-Bold"});
    let image = pdf.add_object(Stream::new(
        dictionary! {
            "Type"=>"XObject","Subtype"=>"Image","Width"=>3,"Height"=>2,
            "ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8
        },
        vec![
            42, 78, 109, 49, 94, 123, 51, 100, 117, 154, 196, 181, 230, 197, 111, 68, 133, 124,
        ],
    ));
    let data=[
        "0.05 0.36 0.38 rg 70 680 47 5 re f
         0.08 0.21 0.31 rg BT /B 11 Tf 70 652 Td (HARBOUR  /  VISITOR PROGRAMME) Tj ET
         BT /B 26 Tf 70 607 Td (Field trip estimate) Tj ET
         0.2 0.32 0.4 rg BT /F 12 Tf 70 582 Td (Use the fields below to review your trip budget.) Tj ET
         0.08 0.21 0.31 rg BT /B 13 Tf 70 538 Td (Name:) Tj ET
         BT /B 13 Tf 70 476 Td (Price) Tj ET
         BT /B 13 Tf 70 418 Td (Fee) Tj ET
         BT /B 13 Tf 70 360 Td (Total) Tj ET
         BT /B 13 Tf 70 302 Td (Average) Tj ET
         BT /F 13 Tf 94 235 Td (Agreement) Tj ET
         BT /F 13 Tf 70 161 Td (Reference _____________) Tj ET
         0.28 0.44 0.56 RG 1 w
         176 471 m 415 471 l S
         176 410 239 26 re S
         176 352 239 26 re S
         176 294 239 26 re S
         70 233 14 14 re S
         0.13 0.42 0.38 rg BT /B 11 Tf 70 80 Td (SYNTHETIC FORM   /   01) Tj ET",
        "q 480 0 0 620 60 70 cm /Backdrop Do Q
         BT /F 12 Tf 3 Tr 100 482 Td (Hidden: __________) Tj ET",
        "q 0 1 -1 0 600 0 cm
         0.08 0.21 0.31 rg BT /B 24 Tf 70 483 Td (Rotated entry) Tj ET
         BT /B 13 Tf 70 404 Td (Visitor) Tj ET
         0.28 0.44 0.56 RG 1 w 176 396 234 27 re S Q"
    ];
    let mut kids = vec![];
    for (index, data) in data.iter().enumerate() {
        let content = pdf.add_object(Stream::new(dictionary! {}, data.as_bytes().to_vec()));
        let mut page = dictionary! {
            "Type"=>"Page","Parent"=>root,"Contents"=>content,
            "MediaBox"=>vec![0.into(),0.into(),600.into(),760.into()],
            "CropBox"=>vec![20.into(),20.into(),580.into(),740.into()],
            "Rotate"=>if index==2{90}else{0},
            "Resources"=>dictionary!{"Font"=>dictionary!{"F"=>plain,"B"=>heavy},"XObject"=>dictionary!{"Backdrop"=>image}},
        };
        if index == 0 {
            let link=pdf.add_object(dictionary!{"Type"=>"Annot","Subtype"=>"Link",
                "Rect"=>vec![70.into(),74.into(),270.into(),98.into()],"Border"=>vec![0.into(),0.into(),0.into()]});
            page.set("Annots", vec![Object::Reference(link)]);
        }
        kids.push(Object::Reference(pdf.add_object(page)));
    }
    pdf.objects.insert(
        root,
        dictionary! {"Type"=>"Pages","Count"=>3,"Kids"=>kids}.into(),
    );
    let catalog = pdf.add_object(dictionary! {"Type"=>"Catalog","Pages"=>root});
    pdf.trailer.set("Root", catalog);
    pdf.compress();
    let mut bytes = vec![];
    pdf.save_to(&mut bytes)?;
    Ok(bytes)
}

fn plan<'a>(engine: &'a Engine, doc: &mut Document<'a>, index: i32) -> Result<Plan> {
    let Event::FormPreview(preview) = doc.handle(engine, Request::InspectForm(index))? else {
        unreachable!()
    };
    assert!(preview.image.width() > 256);
    Ok(preview.plan)
}

fn input(widget: usize, value: &str) -> Edit {
    Edit::FillForm {
        widget,
        value: FormValue::Text {
            value: value.into(),
            multiline: false,
        },
    }
}

fn result(doc: &Document<'_>, name: &str) -> Result<String> {
    let page = doc.pdf.pages().get(0)?;
    for annotation in page.annotations().iter() {
        if let Some(field) = annotation.as_form_field()
            && field.name().as_deref() == Some(name)
        {
            assert!(field.is_read_only());
            return Ok(field.as_text_field().unwrap().value().unwrap_or_default());
        }
    }
    anyhow::bail!("result {name} missing")
}

fn configure(plan: &mut Plan) {
    let price = plan.rows.iter().find(|r| r.name == "Price").unwrap().id;
    let fee = plan.rows.iter().find(|r| r.name == "Fee").unwrap().id;
    for row in &mut plan.rows {
        row.selected = true;
        match row.name.as_str() {
            "Price" | "Fee" => {
                row.rule = Rule {
                    mode: Mode::Number,
                    min: "0".into(),
                    max: "1000".into(),
                    inputs: vec![],
                };
                row.required = row.name == "Price";
            }
            "Name" => {
                row.name = "Contact".into();
                row.required = true;
            }
            "Total" | "Average" => {
                row.rule = Rule {
                    mode: if row.name == "Total" {
                        Mode::Sum
                    } else {
                        Mode::Average
                    },
                    inputs: vec![price, fee],
                    ..Rule::default()
                };
            }
            "Reference" => row.selected = false,
            "Agreement" => {}
            value => panic!("unexpected field {value}"),
        }
    }
    plan.rows.swap(0, 2);
}

fn external_invalid_inputs(engine: &Engine, completed: &Path) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let bad = temp.path().join("Invalid.pdf");
    let corrected = temp.path().join("Repaired.pdf");
    let mut pdf = Pdf::load(completed)?;
    for object in pdf.objects.values_mut() {
        let Ok(field) = object.as_dict_mut() else {
            continue;
        };
        let Ok(name) = field.get(b"T").and_then(lopdf::decode_text_string) else {
            continue;
        };
        match name.as_str() {
            "Price" => field.set("V", lopdf::text_string("1001")),
            "Fee" => field.set("V", lopdf::text_string("-1")),
            _ => {}
        }
    }
    pdf.save(&bad)?;
    let before = fs::read(&bad)?;
    let mut doc = open_with_password(engine, bad.clone(), None)?;
    let warning = Some(form_design::advanced::Alert {
        page: 0,
        can_recalculate: false,
    });
    assert_eq!(doc.info().form_alert, warning);
    let pending = plan(engine, &mut doc, 0)?;
    assert!(pending.validate().is_err());
    assert_eq!(doc.undo.len(), 0);
    assert!(doc.edit(engine, 0, input(1, "1002")).is_err());
    doc.edit(engine, 0, input(1, "2"))?;
    assert_eq!(doc.info().form_alert, warning);
    assert_eq!(
        result(&doc, "Total")?,
        "42",
        "invalid Price used despite warning"
    );
    assert_eq!(result(&doc, "Average")?, "21");
    assert!(!pending.needs_recalculation());
    assert!(
        !pending
            .issues()
            .iter()
            .any(|(_, issue)| issue.contains("應為"))
    );
    assert_eq!(doc.undo.len(), 1);
    doc.edit(engine, 0, input(2, "7"))?;
    assert_eq!(doc.info().form_alert, None);
    assert_eq!(result(&doc, "Total")?, "9");
    assert_eq!(result(&doc, "Average")?, "4.5");
    doc.restore(engine, true)?;
    assert_eq!(doc.info().form_alert, warning);
    assert_eq!(result(&doc, "Total")?, "42");
    assert_eq!(result(&doc, "Average")?, "21");
    doc.restore(engine, false)?;
    doc.save(&corrected)?;
    let reopened = open_with_password(engine, corrected, None)?;
    assert_eq!(reopened.info().form_alert, None);
    assert_eq!(result(&reopened, "Total")?, "9");
    assert_eq!(result(&reopened, "Average")?, "4.5");
    assert_eq!(fs::read(bad)?, before);
    // An object with a matching name but outside this page is not the field.
    let orphan = pdf.add_object(
        dictionary! {"T"=>lopdf::text_string("Price"), "FT"=>"Tx","V"=>lopdf::text_string("1")},
    );
    let total = pdf
        .objects
        .values_mut()
        .find_map(|o| {
            let f = o.as_dict_mut().ok()?;
            (lopdf::decode_text_string(f.get(b"T").ok()?).ok()? == "Total").then_some(f)
        })
        .unwrap();
    total
        .get_mut(b"RDFRule")?
        .as_dict_mut()?
        .set("Inputs", vec![Object::Reference(orphan)]);
    let broken = temp.path().join("Broken.pdf");
    pdf.save(&broken)?;
    let before = fs::read(&broken)?;
    let mut doc = open_with_password(engine, broken.clone(), None)?;
    assert_eq!(doc.info().form_alert, warning);
    assert!(plan(engine, &mut doc, 0).is_err());
    assert!(doc.edit(engine, 0, input(2, "7")).is_err());
    assert!(doc.undo.is_empty());
    assert_eq!(result(&doc, "Total")?, "42");
    assert_eq!(fs::read(broken)?, before);
    Ok(())
}

fn external_update(engine: &Engine, completed: &Path) -> Result<()> {
    // Emulate an outside reader or use a fixture saved by pypdf.
    let temp = tempfile::tempdir()?;
    let external = temp.path().join("External.pdf");
    let corrected = temp.path().join("Corrected.pdf");
    let extra = std::env::var_os("RDF_VERIFY_FORM_EXTERNAL_DIR").map(PathBuf::from);
    if let Some(folder) = &extra {
        fs::copy(folder.join("External.pdf"), &external)?;
    } else {
        let mut pdf = Pdf::load(completed)?;
        for obj in pdf.objects.values_mut() {
            let Ok(field) = obj.as_dict_mut() else {
                continue;
            };
            let Ok(name) = field.get(b"T").and_then(lopdf::decode_text_string) else {
                continue;
            };
            match name.as_str() {
                "Price" => field.set("V", lopdf::text_string("46.25")),
                "Fee" => field.set("V", lopdf::text_string("1.75")),
                _ => {}
            }
        }
        pdf.save(&external)?;
    }
    let before = fs::read(&external)?;
    let mut doc = open_with_password(engine, external.clone(), None)?;
    let alert = Some(form_design::advanced::Alert {
        page: 0,
        can_recalculate: true,
    });
    assert_eq!(doc.info().form_alert, alert);
    assert!(!doc.info().dirty);
    assert_eq!(result(&doc, "Total")?, "42");
    assert_eq!(result(&doc, "Average")?, "21");
    let proposal = plan(engine, &mut doc, 0)?;
    assert!(proposal.needs_recalculation());
    assert_eq!(
        proposal.issues(),
        [
            (4, "Total · 已存 42 → 應為 48".into()),
            (5, "Average · 已存 21 → 應為 24".into())
        ]
    );
    assert_eq!(fs::read(&external)?, before);
    assert!(doc.undo.is_empty());
    doc.handle(
        engine,
        Request::Edit(0, Edit::AdvancedForm(Box::new(proposal))),
    )?;
    assert_eq!(doc.undo.len(), 1);
    assert_eq!(doc.info().form_alert, None);
    assert_eq!(result(&doc, "Total")?, "48");
    assert_eq!(result(&doc, "Average")?, "24");
    doc.restore(engine, true)?;
    assert_eq!(doc.info().form_alert, alert);
    assert!(!doc.info().dirty);
    assert_eq!(result(&doc, "Total")?, "42");
    assert_eq!(result(&doc, "Average")?, "21");
    doc.restore(engine, false)?;
    assert_eq!(doc.info().form_alert, None);
    doc.save(&corrected)?;
    let verified = open_with_password(engine, corrected.clone(), None)?;
    assert_eq!(verified.info().form_alert, None);
    assert_eq!(result(&verified, "Total")?, "48");
    assert_eq!(result(&verified, "Average")?, "24");
    assert_eq!(fs::read(&external)?, before);
    if let Some(extra) = extra {
        let mut out = fs::File::create_new(extra.join("Corrected.pdf"))?;
        out.write_all(&fs::read(corrected)?)?;
    }
    Ok(())
}

pub(super) fn verify(engine: &Engine) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let source = tmp.path().join("Harbour.pdf");
    let template = tmp.path().join("Template.pdf");
    let completed = tmp.path().join("Completed.pdf");
    let revised = tmp.path().join("Revised.pdf");
    let bytes = sample()?;
    fs::write(&source, &bytes)?;
    let mut doc = open_with_password(engine, source.clone(), None)?;
    let original = doc.revision;
    let mut proposal = plan(engine, &mut doc, 0)?;
    assert!(proposal.rows.iter().all(|r| !r.selected));
    assert_eq!(
        proposal
            .rows
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
        [
            "Name",
            "Price",
            "Fee",
            "Total",
            "Average",
            "Agreement",
            "Reference"
        ]
    );
    assert_eq!(
        proposal.rows.iter().map(|r| r.origin).collect::<Vec<_>>(),
        [
            Origin::Gap,
            Origin::Line,
            Origin::Box,
            Origin::Box,
            Origin::Box,
            Origin::Box,
            Origin::Underline
        ]
    );
    assert!(proposal.validate().is_err());
    let scan = plan(engine, &mut doc, 1)?;
    assert!(scan.scan && scan.rows.is_empty());
    let mut rotated = plan(engine, &mut doc, 2)?;
    assert_eq!(rotated.rows.len(), 1, "{:?}", rotated.rows);
    assert_eq!(rotated.rows[0].name, "Visitor");
    assert_eq!(doc.revision, original);
    assert!(doc.undo.is_empty());
    configure(&mut proposal);
    assert_eq!(proposal.issues().len(), 2);
    let mut malformed = proposal.clone();
    malformed.rows[3].rule.inputs = vec![malformed.rows[3].id];
    assert!(malformed.validate().is_err());
    malformed.rows[3].rule.inputs = vec![malformed.rows[4].id];
    assert!(malformed.validate().is_err());
    malformed.rows[3].rule.inputs = vec![malformed.rows[0].id; 2];
    assert!(malformed.validate().is_err());
    for access in [
        Access {
            signed: true,
            ..Default::default()
        },
        Access {
            protected: true,
            ..Default::default()
        },
        Access {
            copy: false,
            ..Default::default()
        },
        Access {
            edit: false,
            ..Default::default()
        },
    ] {
        doc.access = access;
        assert!(doc.handle(engine, Request::InspectForm(0)).is_err());
        assert!(
            doc.handle(
                engine,
                Request::Edit(0, Edit::AdvancedForm(Box::new(proposal.clone())))
            )
            .is_err()
        );
    }
    doc.access = Default::default();
    doc.handle(
        engine,
        Request::Edit(0, Edit::AdvancedForm(Box::new(proposal.clone()))),
    )?;
    assert_eq!(doc.undo.len(), 1);
    assert!(
        doc.edit(engine, 0, Edit::AdvancedForm(Box::new(proposal)))
            .is_err()
    );
    doc.restore(engine, true)?;
    assert!(text_layer(&doc.pdf, 0)?.fields.is_empty());
    doc.restore(engine, false)?;
    let layer = text_layer(&doc.pdf, 0)?;
    assert_eq!(
        layer
            .fields
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
        ["Fee", "Price", "Contact", "Agreement"]
    );
    assert_eq!(doc.page_form_field(0, false), Some((0, 1)));
    assert_eq!(doc.page_form_field(0, true), Some((0, 6)));
    assert_eq!(
        doc.pdf
            .pages()
            .get(0)?
            .annotations()
            .get(0)?
            .annotation_type(),
        PdfPageAnnotationType::Link
    );
    assert!(
        doc.edit(engine, 2, Edit::AdvancedForm(Box::new(rotated)))
            .is_err()
    );
    rotated = plan(engine, &mut doc, 2)?;
    rotated.rows[0].selected = true;
    doc.edit(engine, 2, Edit::AdvancedForm(Box::new(rotated)))?;
    doc.save(&template)?;
    let mut doc = open_with_password(engine, template.clone(), None)?;
    assert_eq!(doc.info().form_alert, None);
    assert_eq!(plan(engine, &mut doc, 0)?.issues().len(), 2);
    let unchanged = doc.revision;
    for bad in ["-1", "1000.01", "=1+1", "1e9"] {
        assert!(
            doc.edit(engine, 0, input(2, bad)).is_err(),
            "accepted {bad}"
        );
        assert_eq!(doc.revision, unchanged);
    }
    doc.edit(engine, 0, input(2, "41.25"))?;
    assert_eq!(result(&doc, "Total")?, "");
    doc.edit(engine, 0, input(1, "0.75"))?;
    assert_eq!(result(&doc, "Total")?, "42");
    assert_eq!(result(&doc, "Average")?, "21");
    doc.restore(engine, true)?;
    assert_eq!(result(&doc, "Total")?, "");
    doc.restore(engine, false)?;
    assert_eq!(result(&doc, "Total")?, "42");
    doc.edit(engine, 0, input(3, "Ada"))?;
    assert!(doc.edit(engine, 0, input(3, " ")).is_err());
    assert!(doc.edit(engine, 0, input(4, "999")).is_err());
    assert!(
        doc.edit(
            engine,
            0,
            Edit::Design(form_design::Change::Remove {
                widget: 2,
                name: "Price".into()
            })
        )
        .is_err()
    );
    doc.edit(
        engine,
        0,
        Edit::FillForm {
            widget: 6,
            value: FormValue::Checkbox(true),
        },
    )?;
    assert!(plan(engine, &mut doc, 0)?.issues().is_empty());
    doc.save(&completed)?;
    assert_eq!(doc.info().form_alert, None);
    external_update(engine, &completed)?;
    external_invalid_inputs(engine, &completed)?;
    let mut doc = open_with_password(engine, completed.clone(), None)?;
    assert_eq!(result(&doc, "Average")?, "21");
    let mut order = plan(engine, &mut doc, 0)?;
    order.rows.swap(0, 1);
    doc.edit(engine, 0, Edit::AdvancedForm(Box::new(order)))?;
    assert_eq!(text_layer(&doc.pdf, 0)?.fields[0].name, "Price");
    doc.edit(engine, 0, input(1, "47.25"))?;
    assert_eq!(result(&doc, "Total")?, "48");
    assert_eq!(result(&doc, "Average")?, "24");
    doc.save(&revised)?;
    let mut again = open_with_password(engine, revised.clone(), None)?;
    assert_eq!(result(&again, "Average")?, "24");
    again.edit(engine, 0, input(2, ""))?;
    assert_eq!(result(&again, "Average")?, "");
    assert_eq!(fs::read(&source)?, bytes);
    if let Some(folder) = std::env::var_os("RDF_VERIFY_FORM_RULES_DIR") {
        let dest = PathBuf::from(folder);
        fs::create_dir(&dest)?;
        for file in [source, template, completed, revised] {
            let mut out = fs::File::create_new(dest.join(file.file_name().unwrap()))?;
            out.write_all(&fs::read(file)?)?;
        }
    }
    Ok(())
}
