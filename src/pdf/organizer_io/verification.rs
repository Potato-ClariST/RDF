//! Exercise the same document worker as the organizer. All paths and user
//! settings are private to this temporary directory.
use super::*;
use std::fs;

pub(crate) fn verify(engine: &Engine) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let original = dir.join("active.pdf");
    let external = dir.join("other.pdf");
    let merged = dir.join("merged.pdf");
    let split = dir.join("分割");
    let scheduled = include_bytes!("../../../tests/fixtures/schedule.pdf");
    fs::write(&original, scheduled)?;
    fs::write(&external, scheduled)?;
    let mut docs = Documents {
        recovery: recovery::Store::new(Some(dir)),
        ..Default::default()
    };
    docs.handle(engine, Request::Open(original.clone()))?;
    let add = |paths, existing| Task::Add {
        paths,
        existing,
        job: Job::default(),
    };
    assert!(
        docs.organize_task(
            engine,
            add(vec![external.clone(), dir.join("missing.pdf")], 0)
        )
        .is_err()
    );
    assert!(
        docs.organize_task(engine, add(vec![external.clone()], MAX_BYTES))
            .is_err()
    );
    assert!(
        docs.organize_task(engine, add(vec![external.clone(); MAX_SOURCES + 1], 0))
            .is_err()
    );
    assert_eq!(docs.tabs.len(), 1);
    let Reply::Added(added) = docs.organize_task(engine, add(vec![external.clone()], 0))? else {
        anyhow::bail!("Missing added source")
    };
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].pages, 3);

    // Changing a file on disk must not change what the user previewed.
    fs::write(&external, b"replaced on disk")?;
    let key = Render {
        page: 1,
        width: 256,
    };
    let Reply::Preview { image, source, .. } = docs.organize_task(
        engine,
        Task::Thumbnail {
            id: 3,
            source: added[0].clone(),
            key,
        },
    )?
    else {
        anyhow::bail!("Missing preview")
    };
    assert!(source.same(&added[0]));
    let preview = image?;
    let expected = draw(&docs.tabs[0].1.pdf, key)?;
    assert_eq!(preview.pixels, expected.pixels);
    docs.handle(engine, Request::Edit(0, Edit::Rotate))?;
    let first = Render { page: 0, ..key };
    let edited = draw(&docs.tabs[0].1.pdf, first)?;
    let merge = |path: &Path, job: Job| Task::Merge {
        path: path.to_owned(),
        pieces: vec![
            Piece {
                source: None,
                ranges: std::iter::once(0..1).collect(),
            },
            Piece {
                source: Some(added[0].clone()),
                ranges: std::iter::once(1..3).collect(),
            },
        ],
        job,
    };
    let default_merge = |path: &Path| merge(path, Job::default());
    let cancel = Job::default();
    cancel.cancel();
    assert!(
        docs.organize_task(engine, merge(&merged, cancel.clone()))
            .is_err()
    );
    assert!(!merged.exists());
    for bad in [
        &original,
        &external,
        &dir.join("bad.txt"),
        &dir.join("recovery").join("bad.pdf"),
    ] {
        assert!(docs.organize_task(engine, default_merge(bad)).is_err());
    }
    let one = dir.join("excerpt.pdf");
    let excerpt = |path: &Path| Request::Extract {
        first: 1,
        last: 1,
        path: path.to_owned(),
    };
    let quick = |folder: &Path| Request::Split {
        after: 1,
        directory: folder.to_owned(),
    };
    for access in [
        Access {
            edit: false,
            ..Access::default()
        },
        Access {
            copy: false,
            ..Access::default()
        },
        Access {
            signed: true,
            ..Access::default()
        },
        Access {
            protected: true,
            ..Access::default()
        },
    ] {
        docs.tabs[0].1.access = access;
        assert!(docs.organize_task(engine, default_merge(&merged)).is_err());
        assert!(docs.handle(engine, excerpt(&one)).is_err());
        assert!(docs.handle(engine, quick(dir)).is_err());
        assert!(!one.exists());
    }
    docs.tabs[0].1.access = Access::default();
    assert!(!merged.exists());
    let Reply::Finished {
        count,
        first_part,
        path,
    } = docs.organize_task(engine, default_merge(&merged))?
    else {
        anyhow::bail!("Missing merge result")
    };
    assert_eq!(path, merged);
    assert_eq!(count, 3);
    assert_eq!(first_part, None);
    let saved = fs::read(&merged)?;
    assert!(docs.organize_task(engine, default_merge(&merged)).is_err());
    assert_eq!(fs::read(&merged)?, saved);
    let combined = open(engine, merged)?;
    assert_eq!(draw(&combined.pdf, first)?.pixels, edited.pixels);
    assert_eq!(draw(&combined.pdf, key)?.pixels, preview.pixels);

    // The sidebar shortcuts and the organizer use the same snapshot, checks
    // and PDF-preservation rules. In particular, never overwrite an old copy.
    assert!(
        docs.handle(engine, excerpt(&dir.join("not-a-pdf.dat")))
            .is_err()
    );
    assert!(docs.handle(engine, excerpt(&original)).is_err());
    let recovery = dir.join("recovery");
    fs::create_dir_all(&recovery)?;
    assert!(docs.handle(engine, quick(&recovery)).is_err());
    docs.handle(engine, excerpt(&one))?;
    let before = fs::read(&one)?;
    assert!(docs.handle(engine, excerpt(&one)).is_err());
    assert_eq!(fs::read(&one)?, before);
    let Event::Exported(_, parts) = docs.handle(engine, quick(dir))? else {
        anyhow::bail!("Missing quick split")
    };
    for path in [&one, &parts.join("part-1.pdf")] {
        let only = open(engine, path.to_owned())?;
        assert_eq!(only.pdf.pages().len(), 1);
        assert_eq!(draw(&only.pdf, first)?.pixels, edited.pixels);
    }
    let rest = open(engine, parts.join("part-2.pdf"))?;
    assert_eq!(rest.pdf.pages().len(), 2);
    assert_eq!(draw(&rest.pdf, first)?.pixels, expected.pixels);

    // Invalid later pieces must not expose the first staged file.
    let make_split = |name: &str, range: Range<usize>, job| Task::Split {
        path: split.clone(),
        outputs: vec![
            Output {
                filename: "A.pdf".into(),
                range: 0..1,
            },
            Output {
                filename: name.into(),
                range,
            },
        ],
        job,
    };
    for (name, range) in [
        ("B.pdf", 1..4),
        ("../outside.pdf", 1..3),
        ("A.pdf", 1..3),
        ("B.txt", 1..2),
        ("C:wrong.pdf", 1..3),
    ] {
        assert!(
            docs.organize_task(engine, make_split(name, range, Job::default()))
                .is_err()
        );
        assert!(!split.exists());
        assert!(!dir.join("outside.pdf").exists());
        assert!(
            !fs::read_dir(dir)?
                .flatten()
                .any(|f| f.file_name().to_string_lossy().starts_with(".rdf-split-"))
        );
    }
    assert!(
        docs.organize_task(engine, make_split("B.pdf", 1..3, cancel))
            .is_err()
    );
    assert!(!split.exists());
    let Reply::Finished {
        count,
        path,
        first_part,
    } = docs.organize_task(engine, make_split("B.pdf", 1..3, Job::default()))?
    else {
        anyhow::bail!("Missing split result")
    };
    assert_eq!(path, split);
    assert_eq!(count, 2);
    assert_eq!(first_part.as_ref(), Some(&split.join("A.pdf")));
    let left = open(engine, split.join("A.pdf"))?;
    let right = open(engine, split.join("B.pdf"))?;
    assert_eq!(left.pdf.pages().len(), 1);
    assert_eq!(right.pdf.pages().len(), 2);
    assert_eq!(draw(&left.pdf, first)?.pixels, edited.pixels);
    assert_eq!(draw(&right.pdf, first)?.pixels, expected.pixels);
    assert!(
        docs.organize_task(engine, make_split("C.pdf", 1..3, Job::default()))
            .is_err()
    );
    assert!(!split.join("C.pdf").exists());
    assert!(docs.tabs[0].1.info().dirty);
    assert_eq!(fs::read(original)?, scheduled);
    assert_eq!(fs::read(external)?, b"replaced on disk");
    Ok(())
}
