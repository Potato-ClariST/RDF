use super::*;
use crate::pdf::{Edit, Event, Request, open_with_password};
use crate::protection::Protection;
use std::{fs, path::Path};
pub(in crate::pdf) mod fixture;
use fixture::{Kind, fixture};

const ALL: Choices = Choices {
    properties: true,
    metadata: true,
    attachments: true,
    layers: true,
};

fn has(bytes: &[u8], tag: &str) -> bool {
    bytes.windows(tag.len()).any(|w| w == tag.as_bytes())
}

fn check(bytes: &[u8], choices: Choices) -> Result<()> {
    let pdf = lopdf::Document::load_mem(bytes)?;
    let mut decoded = bytes.to_vec();
    for object in pdf.objects.values() {
        if let Ok(stream) = object.as_stream() {
            decoded.extend(stream.get_plain_content_with_limit(1024 * 1024)?);
        }
    }
    for (marker, removed) in [
        ("PRIVATE_OLD_REVISION", true),
        ("PRIVATE_UNUSED_OBJECT", true),
        ("PRIVATE_UNUSED_STREAM", true),
        ("PRIVATE_CURRENT_INFO", choices.properties),
        ("PRIVATE_XMP_PACKET", choices.metadata),
        ("PRIVATE_ATTACHMENT_NAME", choices.attachments),
        ("PRIVATE_ATTACHMENT_BYTES", choices.attachments),
        ("PRIVATE_ATTACHMENT_REPLY", choices.attachments),
        ("PRIVATE_ATTACHMENT_POPUP", choices.attachments),
        ("PRIVATE_ATTACHMENT_PIN", choices.attachments),
        ("PRIVATE_LAYER_TEXT", choices.layers),
        ("PRIVATE_IMAGE01", choices.layers),
        ("PRIVATE_LAYER_NAME", choices.layers),
        ("Visible header", false),
        ("Preserve this text", false),
        ("Visible note", false),
        ("Second page is retained", false),
        ("keep-destination", false),
    ] {
        assert_eq!(has(&decoded, marker), !removed, "{marker} with {choices:?}");
    }
    Ok(())
}

#[test]
fn removal_is_selective_including_compressed_objects() -> Result<()> {
    let source = fixture(Kind::Standard)?;
    let job = Job::default();
    assert_eq!(history::probe(&source), History::Previous);
    for mask in 0..16 {
        let choices = Choices {
            properties: mask & 1 != 0,
            metadata: mask & 2 != 0,
            attachments: mask & 4 != 0,
            layers: mask & 8 != 0,
        };
        let (pdf, s) = graph::inspect(&source, History::Previous, &job)?;
        assert_eq!(
            s.layers,
            Layers {
                total: 2,
                hidden: 1,
                unsupported: None
            }
        );
        assert!(s.properties && s.metadata == 1 && s.attachments == 1 && s.attachment_icons == 1);
        assert_eq!((s.unreachable, s.streams), (2, 1));
        assert!(s.can_save(choices));
        let bytes = graph::rewrite(pdf, choices, &job)?;
        assert_eq!(history::probe(&bytes), History::Single);
        let (_, after) = graph::inspect(&bytes, History::Single, &job)?;
        assert_eq!(after.unreachable, 0);
        check(&bytes, choices)?;
    }
    let modern = fixture(Kind::Modern)?;
    let (pdf, _) = graph::inspect(&modern, history::probe(&modern), &job)?;
    let bytes = graph::rewrite(pdf, ALL, &job)?;
    check(&bytes, ALL)?;
    Ok(())
}

#[test]
fn unsupported_layers_and_shared_info_never_leak_into_claimed_clean_copy() -> Result<()> {
    let job = Job::default();
    let (pdf, s) = graph::inspect(&fixture(Kind::Complex)?, History::Previous, &job)?;
    assert!(s.layers.unsupported.is_some() && !s.can_save(ALL));
    let safe = Choices {
        layers: false,
        ..ALL
    };
    assert!(s.can_save(safe));
    check(&graph::rewrite(pdf, safe, &job)?, safe)?;
    let (pdf, _) = graph::inspect(&fixture(Kind::Shared)?, History::Previous, &job)?;
    assert!(graph::rewrite(pdf, ALL, &job).is_err());
    assert!(graph::inspect(&fixture(Kind::Signed)?, History::Previous, &job).is_err());
    Ok(())
}

#[test]
fn reject_shared_private_streams_even_when_an_attachment_lacks_its_type() -> Result<()> {
    let source = fixture(Kind::Standard)?;
    let job = Job::default();
    for ty in [b"EmbeddedFile".as_slice(), b"Metadata", b"XObject"] {
        let (mut pdf, _) = graph::inspect(&source, History::Previous, &job)?;
        let id = pdf
            .objects
            .iter()
            .find(|(_, obj)| obj.type_name().is_ok_and(|name| name == ty))
            .map(|(&id, _)| id)
            .unwrap();
        if ty == b"EmbeddedFile" {
            pdf.get_object_mut(id)?
                .as_stream_mut()?
                .dict
                .remove(b"Type");
        }
        pdf.catalog_mut()?.set("SecondPath", id);
        let err = graph::rewrite(pdf, ALL, &job).unwrap_err();
        assert!(err.to_string().contains("共用"));
    }
    Ok(())
}

#[test]
fn unsupported_metadata_remains_available_when_cleaning_other_categories() -> Result<()> {
    let job = Job::default();
    let (mut pdf, _) = graph::inspect(&fixture(Kind::Standard)?, History::Previous, &job)?;
    pdf.catalog_mut()?.set(
        "Metadata",
        lopdf::Object::string_literal("unusual-metadata"),
    );
    let mut source = Vec::new();
    pdf.save_to(&mut source)?;
    let (pdf, s) = graph::inspect(&source, History::Single, &job)?;
    assert!(s.metadata_issue.is_some() && !s.can_save(ALL));
    let choices = Choices {
        metadata: false,
        ..ALL
    };
    assert!(s.can_save(choices));
    assert!(has(
        &graph::rewrite(pdf, choices, &job)?,
        "unusual-metadata"
    ));
    assert!(text_only_removed("hello SECRET world", "hello world"));
    assert!(!text_only_removed("hello world", "hello changed world"));
    Ok(())
}

fn inspect(doc: &Document<'_>, engine: &Engine) -> Result<Box<Review>> {
    let Reply::Inspected(review) = doc.handle_privacy(engine, Task::Inspect(Job::default()))?
    else {
        unreachable!()
    };
    Ok(review)
}

fn save(review: &Review, path: &Path, choices: Choices) -> Task {
    Task::Save {
        review: Box::new(review.clone()),
        choices,
        path: path.to_owned(),
        job: Job::default(),
    }
}

pub(crate) fn verify(engine: &Engine) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let original = dir.join("Privacy-source.pdf");
    let source = fixture(Kind::Standard)?;
    fs::write(&original, &source)?;
    let mut doc = open_with_password(engine, original.clone(), None)?;
    let review = inspect(&doc, engine)?;
    assert_eq!(review.stats.history, History::Previous);
    let target = dir.join("no-copy.pdf");
    let cancelled = Job::default();
    cancelled.cancel();
    assert!(
        doc.handle_privacy(engine, Task::Inspect(cancelled.clone()))
            .is_err()
    );
    assert!(
        doc.handle_privacy(
            engine,
            Task::Save {
                review: review.clone(),
                path: target.clone(),
                job: cancelled,
                choices: ALL,
            }
        )
        .is_err()
    );
    let mut other = open_with_password(engine, original.clone(), None)?;
    assert!(
        other
            .handle_privacy(engine, save(&review, &target, ALL))
            .is_err()
    );
    assert!(
        doc.handle_privacy(engine, save(&review, &original, ALL))
            .is_err()
    );
    other.path = None;
    assert_eq!(inspect(&other, engine)?.stats.history, History::Unknown);
    other.access.copy = false;
    assert!(inspect(&other, engine).is_err());
    assert!(!target.try_exists()?);
    for (name, choices) in [
        ("Privacy-full.pdf", ALL),
        (
            "Privacy-properties.pdf",
            Choices {
                properties: true,
                metadata: true,
                ..Choices::default()
            },
        ),
        (
            "Privacy-attachments.pdf",
            Choices {
                attachments: true,
                ..Choices::default()
            },
        ),
        (
            "Privacy-layers.pdf",
            Choices {
                layers: true,
                ..Choices::default()
            },
        ),
        ("Privacy-history.pdf", Choices::default()),
    ] {
        let path = dir.join(name);
        let Event::Privacy(Reply::Saved { after, .. }) = doc
            .handle(engine, Request::Privacy(save(&review, &path, choices)))
            .context(name)?
        else {
            unreachable!()
        };
        assert_eq!(after.history, History::Single);
        check(&fs::read(&path)?, choices)?;
        assert!(!doc.info().dirty);
        assert!(
            doc.handle_privacy(engine, save(&review, &path, ALL))
                .is_err()
        );
    }
    let complex = dir.join("Privacy-complex.pdf");
    fs::write(&complex, fixture(Kind::Complex)?)?;
    let special = open_with_password(engine, complex, None)?;
    let unsupported = inspect(&special, engine)?;
    assert!(
        special
            .handle_privacy(engine, save(&unsupported, &target, ALL))
            .is_err()
    );
    special.handle_privacy(
        engine,
        save(
            &unsupported,
            &dir.join("Privacy-preserved.pdf"),
            Choices {
                layers: false,
                ..ALL
            },
        ),
    )?;
    let protected = dir.join("Privacy-protected.pdf");
    fs::write(
        &protected,
        Protection::new("synthetic-only")?.seal(&source)?,
    )?;
    let locked = open_with_password(engine, protected, Some("synthetic-only"))?;
    assert!(inspect(&locked, engine).is_err());
    assert!(
        locked
            .handle_privacy(engine, save(&review, &target, ALL))
            .is_err()
    );
    let signed = dir.join("Privacy-signature-placeholder.pdf");
    fs::write(&signed, fixture(Kind::Signed)?)?;
    let sealed = open_with_password(engine, signed, None)?;
    assert!(inspect(&sealed, engine).is_err());
    assert!(
        sealed
            .handle_privacy(engine, save(&review, &target, ALL))
            .is_err()
    );
    doc.handle(engine, Request::Edit(0, Edit::Rotate))?;
    assert!(
        doc.handle_privacy(engine, save(&review, &target, ALL))
            .is_err()
    );
    assert!(!target.try_exists()?);
    let updated = inspect(&doc, engine)?;
    assert_eq!(updated.stats.history, History::Previous);
    let edited = dir.join("Privacy-edited.pdf");
    doc.handle_privacy(
        engine,
        save(
            &updated,
            &edited,
            Choices {
                properties: true,
                ..Choices::default()
            },
        ),
    )?;
    let reopened = open_with_password(engine, edited, None)?;
    assert_eq!(
        doc.pdf.pages().get(0)?.rotation()?,
        reopened.pdf.pages().get(0)?.rotation()?
    );
    assert!(doc.info().dirty && doc.info().can_undo);
    doc.handle(engine, Request::Undo)?;
    assert!(!doc.info().dirty);
    assert_eq!(fs::read(&original)?, source);
    if let Some(export) = std::env::var_os("RDF_VERIFY_PRIVACY_DIR") {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if entry
                .path()
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
            {
                fs::copy(entry.path(), Path::new(&export).join(entry.file_name()))?;
            }
        }
    }
    Ok(())
}
