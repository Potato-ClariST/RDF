//! End-to-end tests use the existing process-wide PDFium binding.
use super::*;
use crate::job::Job;
use crate::redact::{Mark, Mode, selective};
use std::fs;
mod samples;

use super::privacy::verification::fixture as legacy;

fn audit(bytes: &[u8]) -> Result<()> {
    let mut pdf = lopdf::Document::load_mem(bytes)?;
    assert!(pdf.prune_objects().is_empty());
    assert!(!pdf.trailer.has(b"Prev") && !pdf.trailer.has(b"Info") && !pdf.trailer.has(b"Encrypt"));
    assert_eq!(pdf.catalog()?.len(), 2);
    let mut decoded = bytes.to_vec();
    for object in pdf.objects.values() {
        if let Ok(stream) = object.as_stream() {
            decoded.extend(stream.get_plain_content_with_limit(12 * 1024 * 1024)?);
        }
    }
    let decoded = String::from_utf8_lossy(&decoded);
    for marker in [
        "PRIVATE_",
        "BLOCK_",
        "HIDE739",
        "Visible header",
        "/Annots",
        "/Thumb",
        "/EmbeddedFiles",
        "/Metadata",
        "/AcroForm",
        "/ObjStm",
        "/OCProperties",
        "/ActualText",
        "/URI",
        "/Outlines",
    ] {
        assert!(!decoded.contains(marker), "surviving marker {marker}");
        let hex = marker
            .as_bytes()
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<String>();
        assert!(!decoded.contains(&hex), "surviving hex marker {marker}");
    }
    Ok(())
}

fn emit(name: &str, bytes: &[u8]) -> Result<()> {
    if let Some(dest) = std::env::var_os("RDF_VERIFY_SELECT_DIR") {
        write_new_file(&Path::new(&dest).join(name), bytes)?;
    }
    Ok(())
}

fn denied(engine: &Engine, dir: &Path, input: &[u8]) -> Result<()> {
    let signed = legacy::fixture(legacy::Kind::Signed)?;
    let locked = Protection::new("synthetic-only")?.seal(input)?;
    let output = dir.join("refused.pdf");
    for (name, data, password) in [
        ("signature", &signed, None),
        ("password", &locked, Some("synthetic-only")),
    ] {
        let path = dir.join(format!("{name}.pdf"));
        fs::write(&path, data)?;
        let mut doc = open_with_password(engine, path.clone(), password)?;
        assert!(doc.access.signed || doc.access.protected, "{name}");
        let mark = Mark {
            page: 0,
            bounds: Rect::from_min_max(pos2(0.1, 0.1), pos2(0.4, 0.4)),
        };
        for mode in [Mode::Image, Mode::Selective] {
            assert!(
                doc.handle(
                    engine,
                    Request::Redact {
                        path: output.clone(),
                        marks: vec![mark],
                        mode,
                        job: Job::default()
                    }
                )
                .is_err()
            );
            assert!(!output.exists());
        }
        assert_eq!(fs::read(&path)?, *data);
        emit(&format!("Selective-{name}.pdf"), data)?;
    }
    Ok(())
}

fn positions(name: &str, marks: &[Mark]) -> Result<()> {
    let lines = marks
        .iter()
        .map(|m| {
            format!(
                "{},{:.8},{:.8},{:.8},{:.8}",
                m.page + 1,
                m.bounds.min.x,
                m.bounds.min.y,
                m.bounds.max.x,
                m.bounds.max.y
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    emit(name, lines.as_bytes())
}

fn verify_rotations(engine: &Engine) -> Result<()> {
    let original = samples::quarter_turns()?;
    let pdf = engine.load_pdf_from_byte_slice(&original, None)?;
    let mut marks = Vec::new();
    for index in pdf.pages().as_range() {
        let page = pdf.pages().get(index)?;
        let area = PdfRect::new_from_values(350., 120., 387., 217.);
        marks.push(Mark {
            page: index,
            bounds: viewport_bounds(&page, area)?,
        });
    }
    positions("Rotations-marks.csv", &marks)?;
    // A duplicate and a nested area must still produce precisely four masks.
    marks.push(marks[0]);
    marks.push(Mark {
        bounds: marks[0].bounds.shrink(0.01),
        ..marks[0]
    });
    let (clean, summary) = selective::export(engine, &pdf, &marks, &Job::default())?;
    assert_eq!(summary.drawings, 4);
    assert_eq!(summary.characters, 32);
    audit(&clean)?;
    let reopened = engine.load_pdf_from_byte_slice(&clean, None)?;
    for index in reopened.pages().as_range() {
        let text = visible_text(&reopened.pages().get(index)?)?;
        assert!(
            text.contains("KEEP") && text.contains("TAIL") && !text.contains("HIDE"),
            "{index} {text}"
        );
    }
    emit("Rotations.pdf", &original)?;
    emit("Rotations-clean.pdf", &clean)
}

fn verify_example(engine: &Engine) -> Result<()> {
    let sample = example(engine)?;
    let mask = Mark {
        page: 0,
        bounds: Rect::from_min_max(pos2(0.02, 0.03), pos2(0.95, 0.21)),
    };
    let (clean, summary) = selective::export(engine, &sample, &[mask], &Job::default())?;
    let check = engine.load_pdf_from_byte_slice(&clean, None)?;
    let text = visible_text(&check.pages().get(0)?)?;
    assert!(
        text.contains("binding") && !text.contains("practical guide"),
        "{summary:?} {text}"
    );
    assert!(summary.characters > 300, "{summary:?}");
    emit("RDF-example.pdf", &sample.save_to_bytes()?)?;
    emit("RDF-example-clean.pdf", &clean)
}

pub(super) fn verify(engine: &Engine) -> Result<()> {
    verify_rotations(engine)?;
    verify_example(engine)?;
    for kind in [legacy::Kind::Standard, legacy::Kind::Modern] {
        let data = legacy::fixture(kind)?;
        let pdf = engine.load_pdf_from_byte_slice(&data, None)?;
        let mask = Mark {
            page: 0,
            bounds: Rect::from_min_max(pos2(0.05, 0.04), pos2(0.95, 0.30)),
        };
        let (clean, summary) = selective::export(engine, &pdf, &[mask], &Job::default())?;
        audit(&clean)?;
        let label = if kind == legacy::Kind::Modern {
            "Object-stream"
        } else {
            "Prior-revision"
        };
        emit(&format!("{label}.pdf"), &data)?;
        emit(&format!("{label}-clean.pdf"), &clean)?;
        assert!(summary.characters >= 16);
        let reopen = engine.load_pdf_from_byte_slice(&clean, None)?;
        assert!(visible_text(&reopen.pages().get(1)?)?.contains("Second page is retained"));
    }
    let dir = tempfile::tempdir()?;
    fs::create_dir(dir.path().join("recovery"))?;
    let input = dir.path().join("Selective.pdf");
    let output = dir.path().join("Selective-clean.pdf");
    let (bytes, has_local) = samples::source()?;
    fs::write(&input, &bytes)?;
    denied(engine, dir.path(), &bytes)?;
    let mut docs = Documents {
        recovery: recovery::Store::new(Some(dir.path())),
        ..Default::default()
    };
    docs.handle(engine, Request::Open(input.clone()))?;
    let marks = samples::marks(&docs.tabs[0].1.pdf)?;
    let request = |path: &Path, mode: Mode, job: Job| Request::Redact {
        path: path.to_owned(),
        marks: marks.clone(),
        mode,
        job,
    };
    let previous_access = docs.tabs[0].1.access;
    for denied in [
        Access {
            copy: false,
            ..previous_access
        },
        Access {
            edit: false,
            ..previous_access
        },
    ] {
        docs.tabs[0].1.access = denied;
        assert!(
            docs.handle(engine, request(&output, Mode::Selective, Job::default()))
                .is_err()
        );
    }
    docs.tabs[0].1.access = previous_access;
    let busy = Job::default();
    busy.cancel();
    assert!(
        docs.handle(engine, request(&output, Mode::Selective, busy))
            .err()
            .unwrap()
            .is::<crate::job::Cancelled>()
    );
    for bad in [
        &input,
        &dir.path().join("bad.txt"),
        &dir.path().join("recovery").join("failed.pdf"),
    ] {
        assert!(
            docs.handle(engine, request(bad, Mode::Selective, Job::default()))
                .is_err()
        );
    }
    for invalid in [
        Vec::new(),
        vec![Mark {
            page: 8,
            ..marks[0]
        }],
        vec![Mark {
            page: 0,
            bounds: Rect::NOTHING,
        }],
        vec![marks[0]; 2049],
    ] {
        assert!(selective::export(engine, &docs.tabs[0].1.pdf, &invalid, &Job::default()).is_err());
    }
    assert!(!output.exists());
    let Event::Redacted(path, Some(summary)) =
        docs.handle(engine, request(&output, Mode::Selective, Job::default()))?
    else {
        unreachable!()
    };
    assert_eq!(path, output);
    let clean = fs::read(&output)?;
    audit(&clean)?;
    assert!(
        docs.handle(engine, request(&output, Mode::Image, Job::default()))
            .is_err()
    );
    assert!(
        docs.handle(engine, request(&output, Mode::Selective, Job::default()))
            .is_err()
    );
    assert_eq!(fs::read(&output)?, clean);
    assert!(!docs.tabs[0].1.info().dirty && docs.tabs.len() == 1);
    assert_eq!(fs::read(&input)?, bytes);
    let reopened = engine.load_pdf_from_byte_slice(&clean, None)?;
    let texts = reopened
        .pages()
        .as_range()
        .map(|i| visible_text(&reopened.pages().get(i)?))
        .collect::<Result<Vec<_>>>()?;
    assert!(
        texts[0].contains("KEEP") && texts[0].contains("TAIL"),
        "{summary:?} {texts:?}"
    );
    assert!(texts[1].contains("Rotated public"), "{summary:?} {texts:?}");
    assert!(texts[2].contains("Public English"), "{summary:?} {texts:?}");
    if has_local {
        assert!(
            texts[2].contains("公開") && texts[2].contains("存檔"),
            "{summary:?} {texts:?}"
        );
        assert!(!texts[2].contains("機密"));
    }
    assert!(texts[3].contains("UNTOUCHED"));
    assert!(
        texts
            .iter()
            .all(|t| !t.contains("BLOCK") && !t.contains("HIDE739"))
    );
    assert!(
        summary.drawings == 6 && summary.reconstructed == 4,
        "{summary:?}"
    );
    let flat = dir.path().join("Selective-flat.pdf");
    let Event::Redacted(_, None) =
        docs.handle(engine, request(&flat, Mode::Image, Job::default()))?
    else {
        unreachable!()
    };
    let flattened = fs::read(&flat)?;
    let image_only = engine.load_pdf_from_byte_slice(&flattened, None)?;
    for page in image_only.pages().as_range() {
        assert!(image_only.pages().get(page)?.text()?.is_empty());
    }
    let rejected = selective::export(engine, &image_only, &marks, &Job::default()).unwrap_err();
    assert!(rejected.to_string().contains("整份文件轉成圖片"));
    // Reopen the actual saved paths through the normal tab worker. Keep an
    // independent unsaved edit in the source tab while switching between copies.
    docs.handle(engine, Request::Edit(0, Edit::Rotate))?;
    assert!(docs.tabs[0].1.info().dirty);
    for (tab, path) in [(1, &flat), (2, &output), (1, &flat), (2, &output)] {
        docs.handle(engine, Request::Open(path.clone()))?;
        assert_eq!(docs.active, Some(tab));
        assert_eq!(
            docs.tabs[tab].1.info().path.as_deref(),
            Some(path.as_path())
        );
        assert!(!docs.tabs[tab].1.info().dirty);
        let Event::TextLayer(0, Ok(layer)) = docs.handle(engine, Request::ReadText(0))? else {
            unreachable!()
        };
        let text = layer.glyphs.iter().map(|g| g.text).collect::<String>();
        if tab == 1 {
            assert!(text.is_empty() && layer.pictures.len() == 1);
        } else {
            assert!(text.contains("KEEP") && text.contains("TAIL"));
            assert!(!text.contains("HIDE739") && !text.contains("BLOCK"));
        }
    }
    docs.handle(engine, Request::Open(input.clone()))?;
    assert_eq!(docs.active, Some(0));
    assert_eq!(docs.tabs.len(), 3);
    assert!(docs.tabs[0].1.info().dirty && docs.tabs[0].1.undo.len() == 1);
    assert_eq!(fs::read(&output)?, clean);
    assert_eq!(fs::read(&flat)?, flattened);
    positions("Selective-marks.csv", &marks)?;
    emit("Selective.pdf", &bytes)?;
    emit("Selective-clean.pdf", &clean)?;
    emit("Selective-flat.pdf", &flattened)?;
    assert_eq!(fs::read(input)?, bytes);
    Ok(())
}

#[test]
fn cancelled_or_colliding_redaction_drops_staged_bytes() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let target = tmp.path().join("report.pdf");
    let stage = staged_file(&target, b"synthetic redaction")?;
    let pending = stage.path().to_owned();
    let job = Job::default();
    job.cancel();
    assert!(
        publish_redaction(stage, &target, &job)
            .unwrap_err()
            .is::<crate::job::Cancelled>()
    );
    assert!(!target.exists() && !pending.exists());
    let stage = staged_file(&target, b"synthetic redaction")?;
    let pending = stage.path().to_owned();
    fs::write(&target, b"newly created destination")?;
    assert!(publish_redaction(stage, &target, &Job::default()).is_err());
    assert_eq!(fs::read(&target)?, b"newly created destination");
    assert!(!pending.exists());
    Ok(())
}
