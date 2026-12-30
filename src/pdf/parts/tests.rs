use super::{extract, merge};
use anyhow::Result;
use lopdf::{Document, Object, Stream, dictionary};

const SOURCE: &[u8] = include_bytes!("../../../tests/fixtures/phase4-navigation.pdf");

#[test]
fn single_sheet_drops_other_pages_and_promotes_surviving_bookmarks() -> Result<()> {
    let bytes = extract(SOURCE, 1, 1)?;
    let doc = Document::load_mem(&bytes)?;
    let ids = doc.get_pages();
    assert_eq!(ids.len(), 1);
    assert!(!doc.catalog()?.has(b"AcroForm"));
    let outlines = doc.catalog()?.get_deref(b"Outlines", &doc)?.as_dict()?;
    let parent = outlines.get_deref(b"First", &doc)?.as_dict()?;
    let child = parent.get_deref(b"First", &doc)?.as_dict()?;
    assert_eq!(parent.get(b"Title")?.as_str()?, b"Review proof");
    assert_eq!(child.get(b"Title")?.as_str()?, b"Review checklist");
    assert_eq!(parent.get(b"Count")?.as_i64()?, -1);
    assert_eq!(outlines.get(b"Count")?.as_i64()?, 1);
    for node in [parent, child] {
        assert_eq!(node.get(b"Dest")?.as_array()?[0].as_reference()?, ids[&1]);
        assert!(!node.has(b"Prev") && !node.has(b"Next"));
    }
    assert_eq!(
        doc.objects
            .values()
            .filter(|o| matches!(o, Object::Dictionary(d) if d.has_type(b"Page")))
            .count(),
        1
    );
    Ok(())
}

#[test]
fn reject_invalid_ranges() {
    for (first, last) in [(-1, 0), (1, 0), (0, 3), (3, 3), (0, i32::MAX)] {
        assert!(extract(SOURCE, first, last).is_err());
    }
    assert!(extract(b"invalid PDF", 0, 0).is_err());
    assert!(merge(&[]).is_err());
    assert!(merge(&[(SOURCE, &[])]).is_err());
    assert!(merge(&[(SOURCE, &[0..2, 1..3])]).is_err());
    assert!(merge(&[(SOURCE, &[0..2, 2..2])]).is_err());
    assert!(merge(&[(SOURCE, &[1..2, 2..usize::MAX])]).is_err());
}

#[test]
fn merge_rows_and_reordered_ranges_keep_independent_targets_and_names() -> Result<()> {
    let bytes = example()?;
    let combined = merge(&[(&bytes, &[1..2, 0..1]), (&bytes, &[2..3, 1..2, 0..1])])?;
    let pdf = Document::load_mem(&combined)?;
    let pages = pdf.get_pages();
    assert_eq!(pages.len(), 5);
    for (n, dests) in [(1, vec![2, 1]), (4, vec![5, 4, 3])] {
        let refs = pdf.get_dictionary(pages[&n])?.get(b"Annots")?.as_array()?;
        let targets = refs
            .iter()
            .filter_map(|item| {
                pdf.dereference(item)
                    .ok()?
                    .1
                    .as_dict()
                    .ok()?
                    .get(b"Dest")
                    .ok()?
                    .as_array()
                    .ok()?
                    .first()?
                    .as_reference()
                    .ok()
            })
            .collect::<Vec<_>>();
        assert_eq!(targets, dests.iter().map(|n| pages[n]).collect::<Vec<_>>());
    }
    let form = pdf.get_dict_in_dict(pdf.catalog()?, b"AcroForm")?;
    let mut names = std::collections::HashSet::new();
    for obj in form.get(b"Fields")?.as_array()? {
        let field = pdf.get_dictionary(obj.as_reference()?)?;
        let name = lopdf::decode_text_string(field.get(b"T")?)?;
        assert!(names.insert(name.clone()), "duplicate {name}");
    }
    assert_eq!(names.len(), 13);
    for name in [
        "Reference",
        "Reference (2)",
        "Shared",
        "Shared (2)",
        "Approval code",
    ] {
        assert!(names.contains(name), "missing {name}");
    }
    let root = pdf.get_dict_in_dict(pdf.catalog()?, b"Outlines")?;
    assert_eq!(root.get(b"Count")?.as_i64()?, 5);
    Ok(())
}

pub(super) fn example() -> Result<Vec<u8>> {
    let mut pdf = Document::load_mem(SOURCE)?;
    let pages = pdf.get_pages();
    let (first, middle, last) = (pages[&1], pages[&2], pages[&3]);

    let tree = pdf.catalog()?.get(b"Pages")?.as_reference()?;
    let inherited = pdf.get_dictionary_mut(middle)?;
    let resources = inherited.remove(b"Resources").unwrap();
    let media = inherited.remove(b"MediaBox").unwrap();
    inherited.remove(b"Rotate");
    let branch = pdf.add_object(dictionary! {
        "Type" => "Pages", "Parent" => tree, "MediaBox" => media,
        "Kids" => super::references(&[middle]), "Count" => 1, "Rotate" => 0,
    });
    pdf.get_dictionary_mut(middle)?.set("Parent", branch);
    let tree = pdf.get_dictionary_mut(tree)?;
    tree.set("Resources", resources);
    tree.set("Kids", super::references(&[first, branch, last]));

    // Include both kinds of named destination and an indirect action.
    let to_first = vec![Object::Reference(first), "Fit".into()];
    let to_last = vec![Object::Reference(last), "Fit".into()];
    let to_middle = vec![
        Object::Reference(middle),
        "XYZ".into(),
        40.into(),
        410.into(),
        Object::Null,
    ];
    let name = Object::string_literal("review");
    let entry = pdf.add_object(dictionary! { "D" => to_middle });
    let leaf =
        pdf.add_object(dictionary! { "Names" => vec![name.clone(), Object::Reference(entry)] });
    pdf.catalog_mut()?.set(
        "Names",
        dictionary! { "Dests" => dictionary! { "Kids" => super::references(&[leaf]) } },
    );
    pdf.catalog_mut()?
        .set("Dests", dictionary! { "First" => to_first });
    let action = pdf.add_object(dictionary! {
        "S" => "GoTo", "D" => name,
        "Next" => dictionary! { "S" => "GoTo", "D" => to_last.clone() }
    });
    let outline = pdf
        .catalog()?
        .get_deref(b"Outlines", &pdf)?
        .as_dict()?
        .get(b"First")?
        .as_reference()?;
    let child = pdf.get_dictionary(outline)?.get(b"First")?.as_reference()?;
    pdf.get_dictionary_mut(child)?.remove(b"Dest");
    pdf.get_dictionary_mut(child)?.set("A", action);
    let link = |x: i32| {
        dictionary! {
            "Type" => "Annot", "Subtype" => "Link",
            "Rect" => vec![x.into(), 52.into(), (x + 50).into(), 76.into()],
            "Border" => vec![0.into(), 0.into(), 0.into()]
        }
    };
    let mut local = link(32);
    local.set("Dest", "First");
    let local = pdf.add_object(local);
    let mut stay = link(96);
    stay.set("A", action);
    let stay = pdf.add_object(stay);
    let mut outside = link(160);
    outside.set("Dest", to_last);
    let outside = pdf.add_object(outside);
    let mut web = link(224);
    web.set(
        "A",
        dictionary! { "S" => "URI", "URI" => Object::string_literal("https://example.org/") },
    );
    let web = pdf.add_object(web);
    let note = |text: &str, x: i32| {
        dictionary! {
            "Type" => "Annot", "Subtype" => "Text", "Contents" => Object::string_literal(text),
            "Rect" => vec![x.into(), 96.into(), (x + 16).into(), 112.into()],
        }
    };
    let parent = pdf.add_object(note("Original note", 48));
    let mut reply = note("Reply stays", 72);
    reply.set("IRT", parent);
    reply.set("RT", "R");
    let reply = pdf.add_object(reply);
    let mut secret = note("PRIVATE third annotation", 96);
    secret.set("P", last);
    let secret = pdf.add_object(secret);
    let mut standalone = note("Keep as standalone", 120);
    standalone.set("IRT", secret);
    standalone.set("RT", "R");
    let standalone = pdf.add_object(standalone);
    let annots = pdf.add_object(super::references(&[
        local, stay, outside, web, parent, reply, standalone,
    ]));
    pdf.get_dictionary_mut(middle)?.set("Annots", annots);

    // One text field, two widgets on different pages, one without /P.
    let shared = pdf.new_object_id();
    let widget = || {
        dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "Parent" => shared, "F" => 4,
            "Rect" => vec![48.into(), 182.into(), 182.into(), 204.into()],
        }
    };
    let live = pdf.add_object(widget());
    let mut hidden = widget();
    hidden.set("P", last);
    hidden.set("Contents", Object::string_literal("PRIVATE third widget"));
    let hidden = pdf.add_object(hidden);
    let kids = pdf.add_object(super::references(&[live, hidden]));
    pdf.set_object(
        shared,
        dictionary! {
            "T" => Object::string_literal("Shared"), "FT" => "Tx",
            "V" => Object::string_literal("Shared value"), "Kids" => kids
        },
    );
    let form = pdf.catalog()?.get(b"AcroForm")?.as_reference()?;
    let fields = pdf
        .get_dictionary_mut(form)?
        .get_mut(b"Fields")?
        .as_array_mut()?;
    let approval = fields.last().unwrap().as_reference()?;
    fields.push(shared.into());
    pdf.get_dictionary_mut(form)?
        .set("CO", super::references(&[approval, shared]));
    pdf.get_dictionary_mut(first)?
        .get_mut(b"Annots")?
        .as_array_mut()?
        .push(live.into());
    pdf.get_dictionary_mut(last)?
        .get_mut(b"Annots")?
        .as_array_mut()?
        .extend([Object::Reference(secret), hidden.into()]);
    let stale = pdf.add_object(Stream::new(
        dictionary! {},
        b"PRIVATE old metadata".to_vec(),
    ));
    pdf.catalog_mut()?.set("Metadata", stale);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes)?;
    Ok(bytes)
}

#[test]
fn range_preserves_links_replies_widgets_and_drops_remote_targets() -> Result<()> {
    let source = example()?;
    let bytes = extract(&source, 0, 1)?;
    assert!(!String::from_utf8_lossy(&bytes).contains("PRIVATE"));
    let doc = Document::load_mem(&bytes)?;
    let pages = doc.get_pages();
    assert_eq!(pages.len(), 2);
    let page = doc.get_dictionary(pages[&2])?;
    assert!(page.has(b"Resources") && page.has(b"MediaBox") && page.has(b"Rotate"));
    let notes = page.get(b"Annots")?.as_array()?;
    assert_eq!(notes.len(), 6);
    let note = |i: usize| doc.dereference(&notes[i]).unwrap().1.as_dict().unwrap();
    for (i, page) in [(0, 1), (1, 2)] {
        assert_eq!(
            note(i).get(b"Dest")?.as_array()?[0].as_reference()?,
            pages[&page]
        );
    }
    assert_eq!(note(1).get(b"Dest")?.as_array()?.len(), 5);
    assert_eq!(
        note(2).get(b"A")?.as_dict()?.get(b"URI")?.as_str()?,
        b"https://example.org/"
    );
    assert_eq!(
        note(4).get(b"IRT")?.as_reference()?,
        notes[3].as_reference()?
    );
    assert!(!note(5).has(b"IRT") && !note(5).has(b"RT"));
    let form = doc.catalog()?.get_deref(b"AcroForm", &doc)?.as_dict()?;
    let fields = form.get(b"Fields")?.as_array()?;
    assert_eq!(fields.len(), 6);
    let shared = fields.last().unwrap().as_reference()?;
    assert_eq!(form.get(b"CO")?.as_array()?, &super::references(&[shared]));
    let kids = doc.get_dictionary(shared)?.get(b"Kids")?.as_array()?;
    assert_eq!(kids.len(), 1);
    let widget = doc.get_dictionary(kids[0].as_reference()?)?;
    assert_eq!(widget.get(b"P")?.as_reference()?, pages[&1]);
    assert_eq!(widget.get(b"Parent")?.as_reference()?, shared);
    Ok(())
}

#[test]
fn batch_checks_excluded_streams_even_when_their_pages_are_not_copied() -> Result<()> {
    let mut doc = Document::load_mem(&example()?)?;
    for key in [b"Outlines".as_slice(), b"AcroForm", b"Names", b"Dests"] {
        doc.catalog_mut()?.remove(key);
    }
    let pages = doc.get_pages();
    for page in pages.values() {
        doc.get_dictionary_mut(*page)?.remove(b"Annots");
    }
    let bytes = super::save(doc.clone())?;
    let batch = super::Split::new(&bytes)?;
    let workspace = batch.workspace(1..2)?;
    assert!(!workspace.objects.contains_key(&pages[&1]));
    assert!(!workspace.objects.contains_key(&pages[&3]));
    for start in 0..3 {
        for end in start + 1..=3 {
            // Exercise inherited resources, mixed sizes and rotation.
            let expected = Document::load_mem(&extract(&bytes, start as i32, end as i32 - 1)?)?;
            let actual = Document::load_mem(&batch.extract(start..end)?)?;
            assert_eq!(actual.page_iter().count(), expected.page_iter().count());
            for (a, b) in actual.page_iter().zip(expected.page_iter()) {
                assert_eq!(actual.get_page_content(a), expected.get_page_content(b));
                for key in [b"MediaBox".as_slice(), b"Rotate", b"Resources"] {
                    assert_eq!(
                        actual.get_dictionary(a)?.get(key).ok(),
                        expected.get_dictionary(b)?.get(key).ok()
                    );
                }
            }
        }
    }
    let private = doc.get_page_contents(pages[&3])[0];
    doc.get_dictionary_mut(pages[&1])?
        .set("Group", dictionary!("Unexpected"=>private));
    let split = super::Split::new(&super::save(doc)?)?;
    assert!(split.extract(0..1).is_err());
    Ok(())
}

#[test]
fn splitting_a_scan_keeps_only_each_pages_images_and_their_masks() -> Result<()> {
    let mut doc = Document::load_mem(SOURCE)?;
    let pages = doc.get_pages();
    for key in [b"Outlines".as_slice(), b"AcroForm", b"Names", b"Dests"] {
        doc.catalog_mut()?.remove(key);
    }
    for page in pages.values() {
        doc.get_dictionary_mut(*page)?.remove(b"Annots");
    }
    let mut resources = lopdf::Dictionary::new();
    for n in 1..=3_u32 {
        let component = |value| {
            Stream::new(
                dictionary! {
                    "Type" => "XObject", "Subtype" => "Image", "Width" => 4,
                    "Height" => 3, "BitsPerComponent" => 8, "ColorSpace" => "DeviceGray",
                },
                vec![value; 12],
            )
        };
        let mask = doc.add_object(component(60 + n as u8));
        let mut image = component(n as u8);
        image.dict.set("SMask", mask);
        resources.set(format!("Scan{n}"), doc.add_object(image));
        let content = doc.add_object(Stream::new(
            dictionary! {},
            format!("q 50 0 0 40 8 8 cm /Scan{n} Do Q").into_bytes(),
        ));
        doc.get_dictionary_mut(pages[&n])?.set("Contents", content);
    }
    let shared = doc.add_object(resources);
    for id in pages.values() {
        doc.get_dictionary_mut(*id)?
            .get_mut(b"Resources")?
            .as_dict_mut()?
            .set("XObject", shared);
    }
    let source = super::save(doc)?;
    let split = super::Split::new(&source)?;
    assert_eq!(split.images.len(), 6);
    for i in [2, 0, 1, 2] {
        let result = Document::load_mem(&split.extract(i..i + 1)?)?;
        let mut found = Vec::new();
        for object in result.objects.values() {
            if let Ok(stream) = object.as_stream()
                && stream.dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Image")
            {
                found.push(stream.get_plain_content()?);
            }
        }
        found.sort();
        assert_eq!(found, [vec![i as u8 + 1; 12], vec![i as u8 + 61; 12]]);
    }
    assert!(split.extract(1..1).is_err());
    assert!(split.extract(1..4).is_err());
    Ok(())
}

#[test]
fn shared_resources_do_not_retain_other_pages_form_streams() -> Result<()> {
    let mut doc = Document::load_mem(SOURCE)?;
    let pages = doc.get_pages();
    let forms = ["FIRST page only", "LAST page only"].map(|text| {
        doc.add_object(Stream::new(dictionary! {
            "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), 100.into(), 20.into()]
        }, format!("BT /F1 11 Tf ({text}) Tj ET").into_bytes()))
    });
    let shared = doc.add_object(dictionary! { "First" => forms[0], "Last" => forms[1] });
    for (n, operation) in [(1, "/First Do"), (3, "/Last Do")] {
        let stream = doc.add_object(Stream::new(dictionary! {}, operation.as_bytes().to_vec()));
        let page = doc.get_dictionary_mut(pages[&n])?;
        page.get_mut(b"Resources")?
            .as_dict_mut()?
            .set("XObject", shared);
        page.set("Contents", stream);
    }
    let mut source = Vec::new();
    doc.save_to(&mut source)?;
    let part = extract(&source, 0, 0)?;
    let text = String::from_utf8_lossy(&part);
    assert!(text.contains("FIRST page only"));
    assert!(!text.contains("LAST page only"));
    Ok(())
}

#[test]
fn shared_appearance_resources_and_extra_content_references_cannot_leak() -> Result<()> {
    let mut doc = Document::load_mem(SOURCE)?;
    let pages = doc.get_pages();
    let secret = doc.add_object(Stream::new(dictionary! {
        "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(),0.into(),100.into(),20.into()]
    },b"BT /F1 11 Tf (PRIVATE form) Tj ET".to_vec()));
    let annot = doc.get_dictionary(pages[&1])?.get(b"Annots")?.as_array()?[0].as_reference()?;
    let appearance = doc
        .get_dictionary(annot)?
        .get_deref(b"AP", &doc)?
        .as_dict()?
        .get(b"N")?
        .as_reference()?;
    let resources = doc
        .get_object_mut(appearance)?
        .as_stream_mut()?
        .dict
        .get_mut(b"Resources")?
        .as_dict_mut()?;
    resources.set("XObject", dictionary! {"Private"=>secret});
    let mut source = Vec::new();
    doc.save_to(&mut source)?;
    let bytes = extract(&source, 0, 0)?;
    assert!(!String::from_utf8_lossy(&bytes).contains("PRIVATE form"));
    let old_stream = doc.get_page_contents(pages[&3])[0];
    doc.get_dictionary_mut(annot)?
        .set("UnknownPrivateData", old_stream);
    source.clear();
    doc.save_to(&mut source)?;
    assert!(extract(&source, 0, 0).is_err());
    Ok(())
}

#[test]
fn independent_layer_defaults_survive_merge() -> Result<()> {
    let source = |state: &str| -> Result<Vec<u8>> {
        let mut pdf = Document::load_mem(SOURCE)?;
        let id = pdf
            .add_object(dictionary! { "Type" => "OCG", "Name" => Object::string_literal("Layer") });
        pdf.catalog_mut()?.set(
            "OCProperties",
            dictionary! {
                "OCGs" => super::references(&[id]),
                "Configs" => Vec::<Object>::new(),
                "D" => dictionary! {
                    "BaseState" => state, "Order" => super::references(&[id]), "Intent" => "View"
                }
            },
        );
        let mut bytes = Vec::new();
        pdf.save_to(&mut bytes)?;
        Ok(bytes)
    };
    let (on, off) = (source("ON")?, source("OFF")?);
    let range = 0..3;
    let combined = merge(&[
        (&on, std::slice::from_ref(&range)),
        (&off, std::slice::from_ref(&range)),
    ])?;
    let doc = Document::load_mem(&combined)?;
    let props = doc.get_dict_in_dict(doc.catalog()?, b"OCProperties")?;
    let groups = props.get(b"OCGs")?.as_array()?;
    let defaults = doc.get_dict_in_dict(props, b"D")?;
    assert_eq!(groups.len(), 2);
    assert_ne!(groups[0], groups[1]);
    assert_eq!(defaults.get(b"Order")?.as_array()?, groups);
    assert_eq!(defaults.get(b"OFF")?.as_array()?, &groups[1..]);
    Ok(())
}

#[test]
fn extract_drops_button_choices_and_defaults_bound_to_other_pages() -> Result<()> {
    let mut pdf = Document::load_mem(include_bytes!(
        "../../../tests/fixtures/acroform-basics.pdf"
    ))?;
    let first = pdf.get_pages()[&1];
    let root = pdf.catalog()?.get(b"Pages")?.as_reference()?;
    let form = pdf.get_dict_in_dict(pdf.catalog()?, b"AcroForm")?;
    let radio = form.get(b"Fields")?.as_array()?[2].as_reference()?;
    let kids = pdf.get_dictionary(radio)?.get(b"Kids")?.as_array()?;
    let second = kids[1].as_reference()?;
    let page = pdf.add_object(dictionary! {
        "Type" => "Page", "Parent" => root, "Annots" => super::references(&[second]),
        "MediaBox" => vec![0.into(),0.into(),600.into(),800.into()]
    });
    pdf.get_dictionary_mut(second)?.set("P", page);
    pdf.get_dictionary_mut(first)?
        .get_mut(b"Annots")?
        .as_array_mut()?
        .retain(|item| item.as_reference().ok() != Some(second));
    let tree = pdf.get_dictionary_mut(root)?;
    tree.set("Kids", super::references(&[first, page]));
    tree.set("Count", 2);
    let buttons = pdf.get_dictionary_mut(radio)?;
    buttons.set("DV", "Standard");
    buttons.set(
        "Opt",
        vec![
            Object::string_literal("First choice"),
            Object::string_literal("Last choice"),
        ],
    );
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes)?;
    for (n, value, label) in [(0, "Standard", "First choice"), (1, "Off", "Last choice")] {
        let doc = Document::load_mem(&extract(&bytes, n, n)?)?;
        let buttons = doc.get_dictionary(radio)?;
        assert_eq!(buttons.get(b"Kids")?.as_array()?.len(), 1);
        for key in [b"V".as_slice(), b"DV"] {
            assert_eq!(buttons.get(key)?.as_name()?, value.as_bytes());
        }
        assert_eq!(
            buttons.get(b"Opt")?.as_array()?,
            &[Object::string_literal(label)]
        );
    }
    Ok(())
}

pub(super) fn verify_merged(
    engine: &crate::pdf::Engine,
    source: &[u8],
    output: Option<&std::path::Path>,
) -> Result<()> {
    use crate::pdf::{Edit, FormValue, Render, Request, draw, open, text_layer};
    use anyhow::Context;
    use std::fs;
    let combined = merge(&[(source, &[1..2, 0..1]), (source, &[2..3, 1..2, 0..1])])?;
    let tmp = tempfile::tempdir()?;
    let directory = output.unwrap_or_else(|| tmp.path());
    let path = directory.join("Merged.pdf");
    let edited = directory.join("Merged-edited.pdf");
    fs::write(&path, &combined)?;
    let mut doc = open(engine, path.clone())?;
    let original = engine.load_pdf_from_byte_slice(source, None)?;
    let render = |page| Render { page, width: 400 };
    for (new, old) in [1, 0, 2, 1, 0].into_iter().enumerate() {
        assert!(
            draw(&original, render(old))? == draw(&doc.pdf, render(new as i32))?,
            "Rendering changed after merging source page {old} to {new}"
        );
    }
    let info = doc.info();
    assert_eq!(
        info.outline.iter().map(|b| b.page).collect::<Vec<_>>(),
        [1, 0, 0, 4, 3, 3, 2].map(Some)
    );
    let field = |pdf: &pdfium_render::prelude::PdfDocument<'_>, page, name: &str| {
        text_layer(pdf, page)?
            .fields
            .into_iter()
            .find(|f| f.name == name)
            .with_context(|| format!("Missing field {name} on page {}", page + 1))
    };
    let text = |value: &str| FormValue::Text {
        value: value.into(),
        multiline: false,
    };
    let index = field(&doc.pdf, 4, "Reference (2)")?.index;
    doc.handle(
        engine,
        Request::Edit(
            4,
            Edit::FillForm {
                widget: index,
                value: text("Second copy only"),
            },
        ),
    )?;
    assert!(field(&doc.pdf, 1, "Reference")?.value == text("Initial reference"));
    assert!(field(&doc.pdf, 4, "Reference (2)")?.value == text("Second copy only"));
    doc.handle(engine, Request::Undo)?;
    assert!(field(&doc.pdf, 4, "Reference (2)")?.value == text("Initial reference"));
    doc.handle(engine, Request::Redo)?;
    doc.handle(engine, Request::Save(edited.clone()))?;
    let reopened = open(engine, edited)?;
    assert!(field(&reopened.pdf, 1, "Reference")?.value == text("Initial reference"));
    assert!(field(&reopened.pdf, 4, "Reference (2)")?.value == text("Second copy only"));
    // A widget without /AP gets a generated appearance when PDFium edits
    // its page. Compare with making the identical edit on the source alone.
    let original_path = tmp.path().join("Original.pdf");
    fs::write(&original_path, source)?;
    let mut original_doc = open(engine, original_path)?;
    let index = field(&original_doc.pdf, 0, "Reference")?.index;
    original_doc.handle(
        engine,
        Request::Edit(
            0,
            Edit::FillForm {
                widget: index,
                value: text("Second copy only"),
            },
        ),
    )?;
    if output.is_some() {
        original_doc.handle(engine, Request::Save(directory.join("Source-edited.pdf")))?;
    }
    assert!(draw(&original_doc.pdf, render(0))? == draw(&reopened.pdf, render(4))?);
    assert_eq!(fs::read(path)?, combined);
    Ok(())
}
