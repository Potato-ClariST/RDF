//! Exercise real PDFium rendering, including a pair of text-free scan images.
use super::*;
use crate::pdf::{Edit, Event, Protection, Request, recovery, write_new_file};
use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use std::fs;

const ORIGINAL: &[u8] = b"CATBXSVM";
const REVISED: &[u8] = b"MCaYTBsV";

fn scan(pdf: &mut Document, changed: bool) -> lopdf::ObjectId {
    let mut pixels = Vec::new();
    for y in 0..270 {
        for x in 0..220 {
            let color = if (15..205).contains(&x) && (18..68).contains(&y) {
                [22, 46, 79]
            } else if (18..187).contains(&x) && (86..227).contains(&y) && y % 12 < 3 {
                [112, 137, 161]
            } else if changed && (125..195).contains(&x) && (232..252).contains(&y) {
                [41, 97, 193]
            } else {
                [249, 250, 248]
            };
            pixels.extend(color);
        }
    }
    let mut stream = Stream::new(
        dictionary! {
            "Type"=>"XObject","Subtype"=>"Image","Width"=>220,"Height"=>270,
            "ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8,
        },
        pixels,
    );
    stream.compress().unwrap();
    pdf.add_object(stream)
}

fn sample(order: &[u8], signed: bool) -> Result<Vec<u8>> {
    let mut pdf = Document::with_version("1.7");
    let tree = pdf.new_object_id();
    let font = pdf.add_object(dictionary! {
        "Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>"WinAnsiEncoding",
    });
    let mut pages = Vec::new();
    for &kind in order {
        let mut resources = dictionary! {"Font"=>dictionary!{"F"=>font}};
        let content = if matches!(kind, b'H' | b'h') {
            let image = scan(&mut pdf, false);
            resources.set("XObject", dictionary! {"Scan"=>image});
            let amount = if kind == b'H' { 240 } else { 245 };
            format!(
                "q 440 0 0 540 0 0 cm /Scan Do Q BT /F 18 Tf 3 Tr 80 338 Td (OCR amount {amount}) Tj ET"
            )
        } else if matches!(kind, b'Q' | b'q') {
            String::new()
        } else if matches!(kind, b'S' | b's') {
            let image = scan(&mut pdf, kind == b's');
            resources.set("XObject", dictionary! {"Scan"=>image});
            "q 440 0 0 540 0 0 cm /Scan Do Q".into()
        } else {
            let (title, caption, color) = match kind {
                b'C' => ("Field report", "Northern shoreline", "0.12 0.31 0.50"),
                b'A' => (
                    "Invoice total 240",
                    "Project compass / North pier / Q3",
                    "0.15 0.34 0.54",
                ),
                b'a' => (
                    "Invoice total 245",
                    "Project compass / North pier / Q3",
                    "0.15 0.34 0.54",
                ),
                b'T' | b'V' => ("Reference sheet", "Repeated appendix", "0.44 0.31 0.58"),
                b'B' => ("Tidal readings", "September overview", "0.18 0.29 0.51"),
                b'X' => ("Outdated survey", "Dune runoff", "0.55 0.28 0.10"),
                b'Y' => ("New logistics", "Pier access", "0.09 0.47 0.52"),
                b'M' => (
                    "Project timeline",
                    "Phases and milestones",
                    "0.10 0.42 0.29",
                ),
                _ => unreachable!(),
            };
            format!(
                "0.97 0.98 0.99 rg 0 0 440 540 re f
                {color} rg 22 353 396 161 re f
                1 1 1 rg BT /F 31 Tf 42 425 Td ({title}) Tj ET
                BT /F 14 Tf 43 387 Td ({caption}) Tj ET
                0.77 0.82 0.86 rg 24 318 380 5 re f 24 300 320 5 re f 24 282 360 5 re f
                {color} rg 24 93 53 118 re f 96 93 53 69 re f 168 93 53 86 re f
                240 93 53 102 re f 312 93 53 160 re f"
            )
        };
        let contents = pdf.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
        let page = pdf.add_object(dictionary! {
            "Type"=>"Page","Parent"=>tree,"Resources"=>resources,"Contents"=>contents,
            "MediaBox"=>vec![0.into(),0.into(),440.into(),540.into()],
        });
        if matches!(kind, b'Q' | b'q') {
            let dict = pdf.get_object_mut(page)?.as_dict_mut()?;
            dict.set("MediaBox", vec![0.into(), 0.into(), 440.into(), 440.into()]);
            if kind == b'q' {
                dict.set("Rotate", 90);
            }
        }
        pages.push(Object::Reference(page));
    }
    let mut catalog = dictionary! {"Type"=>"Catalog","Pages"=>tree};
    if signed {
        // Marker for the read-only gate, never a cryptographic signature.
        let value = pdf.add_object(dictionary! {
            "Type"=>"Sig","Filter"=>"Adobe.PPKLite","SubFilter"=>"adbe.pkcs7.detached",
            "Contents"=>Object::string_literal("synthetic placeholder"),
            "ByteRange"=>vec![0.into(),1.into(),2.into(),1.into()],
        });
        let widget=pdf.add_object(dictionary!{
            "Type"=>"Annot","Subtype"=>"Widget","FT"=>"Sig","V"=>value,"T"=>Object::string_literal("Placeholder"),
            "Rect"=>vec![0.into(),0.into(),10.into(),10.into()],
        });
        let fields = vec![Object::Reference(widget)];
        let page = pdf
            .get_object_mut(pages[0].as_reference()?)?
            .as_dict_mut()?;
        page.set("Annots", fields.clone());
        catalog.set("AcroForm", dictionary! {"Fields"=>fields,"SigFlags"=>3});
    }
    pdf.objects.insert(
        tree,
        dictionary! {"Type"=>"Pages","Kids"=>pages,"Count"=>order.len() as i64}.into(),
    );
    let root = pdf.add_object(catalog);
    pdf.trailer.set("Root", root);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn verify(engine: &Engine) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let a = dir.join("Compare-original.pdf");
    let b = dir.join("Compare-revised.pdf");
    let report = dir.join("Compare-report.pdf");
    let same = dir.join("Compare-same.pdf");
    let old = sample(ORIGINAL, false)?;
    let new = sample(REVISED, false)?;
    fs::write(&a, &old)?;
    fs::write(&b, &new)?;
    fs::write(&same, sample(b"CABM", false)?)?;
    let extra = [
        dir.join("Compare-layer-before.pdf"),
        dir.join("Compare-layer-after.pdf"),
    ];
    fs::write(&extra[0], sample(b"HQ", false)?)?;
    fs::write(&extra[1], sample(b"hq", false)?)?;
    let mut docs = Documents {
        recovery: recovery::Store::new(Some(dir)),
        ..Default::default()
    };
    docs.handle(engine, Request::Open(a.clone()))?;
    docs.handle(engine, Request::Edit(0, Edit::Rotate))?;
    let Reply::View { doc: layers, .. } = docs.compare(
        engine,
        Task::Start {
            paths: extra.clone(),
            job: Job::default(),
        },
    )?
    else {
        unreachable!()
    };
    let invisible = &layers.rows[0].diff;
    assert!(invisible.text && !invisible.image && !invisible.geometry);
    for area in &invisible.areas {
        assert_eq!(area.len(), 1);
        assert!(area[0].width() < 0.1 && area[0].height() < 0.1);
    }
    assert!(layers.rows[1].diff.geometry && !layers.rows[1].diff.image);
    let current = Render {
        page: 0,
        width: 314,
    };
    let before = draw(&docs.tabs[0].1.pdf, current)?;
    let start = |other: &Path, job: Job| Task::Start {
        paths: [a.clone(), other.to_owned()],
        job,
    };
    let cancel = Job::default();
    cancel.cancel();
    assert!(docs.compare(engine, start(&b, cancel.clone())).is_err());
    let protected = dir.join("Compare-protected.pdf");
    fs::write(&protected, Protection::new("synthetic-only")?.seal(&old)?)?;
    let signed = dir.join("Compare-signature-marker.pdf");
    fs::write(&signed, sample(b"A", true)?)?;
    let broken = dir.join("broken.pdf");
    fs::write(&broken, b"not a PDF")?;
    let too_many = dir.join("too-many.pdf");
    fs::write(&too_many, sample(&[b'C'; MAX_PAGES + 1], false)?)?;
    let too_big = dir.join("too-big.pdf");
    File::create(&too_big)?.set_len(MAX_BYTES as u64 + 1)?;
    for (bad, detail) in [
        (&protected, LOCKED),
        (&signed, SIGNED),
        (&broken, UNREADABLE),
        (&too_many, TOO_LARGE),
        (&too_big, TOO_LARGE),
        (&dir.join("gone.pdf"), UNREADABLE),
    ] {
        for (paths, side) in [
            ([a.clone(), bad.to_owned()], "新檔"),
            ([bad.to_owned(), b.clone()], "原檔"),
        ] {
            let Err(error) = docs.compare(
                engine,
                Task::Start {
                    paths,
                    job: Job::default(),
                },
            ) else {
                panic!("unexpectedly read {}", bad.display());
            };
            assert_eq!(format!("{error:#}"), format!("{side}: {detail}"));
        }
    }
    let Event::Compared(Reply::View { doc, index, images }) =
        docs.handle(engine, Request::Compare(start(&b, Job::default())))?
    else {
        unreachable!()
    };
    assert!(images.iter().all(Option::is_some));
    assert_eq!(
        doc.rows[index].link.id,
        PairId {
            old: Some(7),
            new: Some(0)
        }
    );
    let stats = doc.stats(&HashSet::new());
    assert_eq!(
        [
            stats.inserted,
            stats.removed,
            stats.moved,
            stats.changed,
            stats.equal,
            stats.pending
        ],
        [1, 1, 1, 2, 4, 2],
        "{stats:?}"
    );
    let find = |i| doc.rows.iter().find(|r| r.link.id.old == Some(i)).unwrap();
    let invoice = find(1);
    assert_eq!(invoice.link.id.new, Some(2));
    assert!(invoice.diff.text && invoice.diff.image);
    assert!(invoice.diff.excerpt[0].contains("[0]") && invoice.diff.excerpt[1].contains("[5]"));
    assert!(
        invoice.diff.areas[0]
            .iter()
            .all(|rect| rect.width() < 0.14 && rect.height() < 0.15)
    );
    assert!(find(4).link.id.new.is_none());
    let scan = find(5);
    assert_eq!(scan.link.id.new, Some(6));
    assert!(scan.diff.image && !scan.diff.text);
    assert!(
        scan.diff.areas[1]
            .iter()
            .any(|rect| rect.contains(eframe::egui::pos2(0.75, 0.9)))
    );
    assert_eq!(find(2).link.confidence, Confidence::Repeated);
    assert_eq!(find(6).link.confidence, Confidence::Repeated);
    let reviewed = HashSet::from([find(2).link.id]);
    assert_eq!(doc.stats(&reviewed).pending, 1);
    let Reply::View {
        doc: remapped,
        index,
        ..
    } = docs.compare(
        engine,
        Task::Remap {
            doc: doc.clone(),
            old: 2,
            new: Some(7),
            job: Job::default(),
        },
    )?
    else {
        unreachable!()
    };
    assert_eq!(
        remapped.rows[index].link.id,
        PairId {
            old: Some(2),
            new: Some(7)
        }
    );
    assert_eq!(remapped.rows[index].link.confidence, Confidence::Manual);
    assert_eq!(remapped.stats(&reviewed).pending, 2);
    let save = |path: &Path, job: Job| Task::Save {
        doc: doc.clone(),
        verified: HashSet::new(),
        path: path.to_owned(),
        job,
    };
    assert!(docs.compare(engine, save(&report, cancel)).is_err());
    assert!(!report.exists());
    for path in [
        &a,
        &b,
        &same,
        &dir.join("report.txt"),
        &dir.join("recovery").join("report.pdf"),
    ] {
        assert!(docs.compare(engine, save(path, Job::default())).is_err());
    }
    assert_eq!(fs::read(&a)?, old);
    assert_eq!(fs::read(&b)?, new);
    // Even a subsequent on-disk replacement must not change the report.
    fs::write(&b, b"synthetic replacement")?;
    let Reply::View { images: after, .. } = docs.compare(
        engine,
        Task::Show {
            doc: doc.clone(),
            index: 0,
            job: Job::default(),
        },
    )?
    else {
        unreachable!()
    };
    assert_eq!(images, after);
    let Reply::Saved(path) = docs.compare(engine, save(&report, Job::default()))? else {
        unreachable!()
    };
    assert_eq!(path, report);
    assert!(docs.compare(engine, save(&report, Job::default())).is_err());
    let bytes = fs::read(&report)?;
    let proof = engine.load_pdf_from_byte_slice(&bytes, None)?;
    assert_eq!(proof.pages().len(), 8);
    assert!(visible_text(&proof.pages().get(0)?)?.contains("RDF"));
    let markers = proof.bookmarks().iter().collect::<Vec<_>>();
    assert_eq!(markers.len(), 8);
    for (i, marker) in markers.iter().enumerate() {
        assert_eq!(
            marker.destination().and_then(|d| d.page_index().ok()),
            Some(i as i32)
        );
        let title = marker.title().expect("missing report bookmark");
        if i == 0 {
            assert!(matches!(title.as_str(), "比較摘要" | "Summary"));
        } else {
            assert!(title.starts_with(&format!("{i:02}  ")));
            assert!(title.contains(" → "));
        }
    }
    assert_eq!(fs::read(&b)?, b"synthetic replacement");
    fs::write(&b, &new)?;
    let Reply::View { doc, .. } = docs.compare(
        engine,
        Task::Start {
            paths: [same.clone(), same.clone()],
            job: Job::default(),
        },
    )?
    else {
        unreachable!()
    };
    assert!(doc.rows.iter().all(|row| !row.interesting()));
    let summary = dir.join("Compare-summary.pdf");
    docs.compare(
        engine,
        Task::Save {
            doc,
            verified: HashSet::new(),
            path: summary.clone(),
            job: Job::default(),
        },
    )?;
    let summary_bytes = fs::read(&summary)?;
    let summary_pdf = engine.load_pdf_from_byte_slice(&summary_bytes, None)?;
    assert_eq!(summary_pdf.pages().len(), 1);
    assert_eq!(summary_pdf.bookmarks().iter().count(), 1);
    assert_eq!(docs.tabs.len(), 1);
    assert!(docs.tabs[0].1.info().dirty);
    assert_eq!(draw(&docs.tabs[0].1.pdf, current)?, before);
    assert_eq!(fs::read(&a)?, old);
    assert_eq!(fs::read(&b)?, new);
    if let Some(dest) = std::env::var_os("RDF_VERIFY_COMPARE_DIR") {
        let dest = Path::new(&dest);
        for source in [&a, &b, &report, &protected, &same, &summary, &signed] {
            write_new_file(&dest.join(source.file_name().unwrap()), &fs::read(source)?)?;
        }
        for source in &extra {
            write_new_file(&dest.join(source.file_name().unwrap()), &fs::read(source)?)?;
        }
    }
    Ok(())
}
