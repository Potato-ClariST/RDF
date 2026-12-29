//! Simulate a worker disappearing by dropping it without a CloseTab request.
//! All source and profile paths live inside disposable test directories.
use super::*;
use crate::pdf::recovery::{SourceState, Status, Store};

fn session<'a>(profile: &Path) -> Documents<'a> {
    Documents {
        recovery: Store::new(Some(profile)),
        ..Default::default()
    }
}

fn insert() -> Request {
    Request::Edit(0, Edit::InsertBlank(Default::default()))
}

fn activated(event: Event) -> (TabId, Info) {
    let Event::TabSelected {
        active: Some(active),
        ..
    } = event
    else {
        panic!("tab not selected")
    };
    active
}

pub(super) fn verify(engine: &Engine) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let profile = temp.path();
    let src = profile.join("source.pdf");
    let bytes = include_bytes!("../../tests/fixtures/schedule.pdf");
    std::fs::write(&src, bytes)?;
    let mut tabs = session(profile);
    let (tab, _) = activated(tabs.handle(engine, Request::Open(src.clone()))?);
    assert!(tabs.next_checkpoint().is_none());
    tabs.handle(engine, insert())?;
    let (pending, wait) = tabs.next_checkpoint().unwrap();
    assert_eq!(tab, pending);
    assert!(wait <= std::time::Duration::from_millis(1500));
    let (blank, info) = activated(tabs.handle(engine, Request::Create(Default::default()))?);
    assert_eq!(info.backup, Status::Pending);
    for id in [tab, blank] {
        assert!(matches!(
            tabs.handle(engine, Request::Checkpoint(id))?,
            Event::Checkpointed(_, Status::Saved)
        ));
    }
    assert!(tabs.next_checkpoint().is_none());
    assert_eq!(std::fs::read(&src)?, bytes);
    assert!(
        session(profile).recovery.scan()?.is_empty(),
        "live drafts must remain private to this process"
    );
    drop(tabs);
    let mut opened = session(profile);
    let offers = opened.recovery.scan()?;
    assert_eq!(offers.len(), 2);
    let original = offers
        .iter()
        .find(|o| o.source.as_ref() == Some(&src))
        .unwrap();
    let new = offers.iter().find(|o| o.source.is_none()).unwrap();
    assert_eq!(original.state, SourceState::Unchanged);
    assert_eq!(new.state, SourceState::Untitled);
    std::fs::write(&src, b"Replaced independently")?;
    assert!(
        opened
            .recovery
            .scan()?
            .iter()
            .any(|item| item.state == SourceState::Changed)
    );
    std::fs::remove_file(&src)?;
    assert!(
        opened
            .recovery
            .scan()?
            .iter()
            .any(|item| item.state == SourceState::Missing)
    );
    let (recovered, info) =
        activated(opened.handle(engine, Request::Recover(original.key.clone(), None))?);
    assert!(info.dirty && info.path.is_none() && info.recovered.is_some());
    let (folder, suggested) = info.recovered.as_ref().unwrap().suggested_copy();
    assert_eq!(folder, Some(profile));
    assert_eq!(suggested, "source-recovered.pdf");
    assert_eq!(info.pages, 4);
    assert_eq!(info.backup, Status::Saved);
    assert!(opened.recovery.discard(&original.key).is_err());
    assert_eq!(opened.recovery.scan()?.len(), 1);
    assert!(opened.handle(engine, Request::Save(src.clone())).is_err());
    assert!(!src.exists());
    assert!(
        opened
            .handle(
                engine,
                Request::Save(profile.join("absent").join("output.pdf"))
            )
            .is_err()
    );
    assert_eq!(opened.tabs[0].1.draft.status, Status::Saved);
    drop(opened);
    let mut next = session(profile);
    assert_eq!(next.recovery.scan()?.len(), 2);
    let (id, _) = activated(next.handle(engine, Request::Recover(original.key.clone(), None))?);
    assert_eq!(id, recovered);
    next.handle(engine, insert())?;
    next.handle(engine, Request::Checkpoint(id))?;
    let output = profile.join("recovered.pdf");
    next.handle(engine, Request::Save(output.clone()))?;
    assert_eq!(open(engine, output)?.pdf.pages().len(), 5);
    assert_eq!(next.recovery.scan()?.len(), 1);
    assert!(!src.exists());
    let (_, info) = activated(next.handle(engine, Request::Recover(new.key.clone(), None))?);
    assert!(info.dirty && info.path.is_none() && info.pages == 1);
    assert_eq!(
        info.recovered.as_ref().unwrap().suggested_copy(),
        (None, "RDF-recovered.pdf".to_owned())
    );
    next.handle(engine, Request::CloseTab)?;
    assert!(next.recovery.scan()?.is_empty());
    next.handle(engine, insert())?;
    next.handle(engine, Request::Checkpoint(id))?;
    next.handle(engine, Request::Undo)?;
    assert_eq!(next.tabs[0].1.draft.status, Status::None);
    drop(next);
    assert!(
        session(profile).recovery.scan()?.is_empty(),
        "undo to saved must clear the draft"
    );
    verify_protected(engine)?;
    verify_errors(engine)?;
    Ok(())
}

fn copy_in(profile: &Path) -> Result<PathBuf> {
    let mut paths = std::fs::read_dir(profile.join("recovery"))?
        .flatten()
        .map(|d| d.path().join("draft.pdf"))
        .filter(|p| p.is_file());
    let path = paths.next().context("missing draft")?;
    assert!(paths.next().is_none());
    Ok(path)
}

fn verify_protected(engine: &Engine) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let profile = dir.path();
    let path = profile.join("locked.pdf");
    let mut base = Document::new(example(engine)?, None);
    let password = "sample only 15";
    let secret = || Secret::new(password.into());
    base.handle(engine, Request::Protect(path.clone(), secret()))?;
    let before = std::fs::read(&path)?;
    let mut tabs = session(profile);
    let (id, info) = activated(tabs.handle(engine, Request::Unlock(path.clone(), secret()))?);
    let original = info.pages;
    tabs.handle(engine, insert())?;
    assert!(matches!(
        tabs.handle(engine, Request::Checkpoint(id))?,
        Event::Checkpointed(_, Status::Saved)
    ));
    let copy = copy_in(profile)?;
    assert!(open(engine, copy.clone()).is_err());
    assert!(lopdf::Document::load(&copy)?.is_encrypted());
    assert_eq!(
        open_with_password(engine, copy.clone(), Some(password))?
            .pdf
            .pages()
            .len(),
        original + 1
    );
    drop(tabs);
    for f in copy.parent().unwrap().read_dir()?.flatten() {
        assert!(
            !std::fs::read(f.path())?
                .windows(password.len())
                .any(|v| v == password.as_bytes())
        );
    }
    if let Some(folder) = std::env::var_os("RDF_VERIFY_READING").map(PathBuf::from) {
        std::fs::write(folder.join("Protected.pdf"), &before)?;
    }
    let mut second = session(profile);
    let item = second.recovery.scan()?.pop().unwrap();
    assert!(item.protected);
    let recover = |s| Request::Recover(item.key.clone(), s);
    assert!(matches!(
        second.handle(engine, recover(None))?,
        Event::RecoveryPassword(_, false)
    ));
    assert!(matches!(
        second.handle(engine, recover(Some(Secret::new("incorrect".into()))))?,
        Event::RecoveryPassword(_, true)
    ));
    let (_, info) = activated(second.handle(engine, recover(Some(secret())))?);
    assert!(info.access.protected && info.path.is_none());
    let target = profile.join("recovered.pdf");
    second.handle(engine, Request::Save(target.clone()))?;
    assert!(open(engine, target.clone()).is_err());
    assert_eq!(
        open_with_password(engine, target, Some(password))?
            .pdf
            .pages()
            .len(),
        original + 1
    );
    assert_eq!(std::fs::read(&path)?, before);
    assert!(!copy.exists());
    Ok(())
}

fn verify_errors(engine: &Engine) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let profile = dir.path();
    let blocker = profile.join("recovery");
    std::fs::write(&blocker, b"busy")?;
    let mut tabs = session(profile);
    let (id, _) = activated(tabs.handle(engine, Request::Create(Default::default()))?);
    let failure = tabs.handle(engine, Request::Checkpoint(id))?;
    assert!(matches!(failure, Event::Checkpointed(_, Status::Failed(_))));
    assert!(tabs.next_checkpoint().is_some() && tabs.tabs[0].1.info().dirty);
    std::fs::remove_file(&blocker)?;
    tabs.handle(engine, Request::Checkpoint(id))?;
    let copy = copy_in(profile)?;
    let before = std::fs::read(&copy)?;
    tabs.handle(engine, insert())?;
    // Unsupported protection must fail closed, retaining the previous bytes.
    tabs.tabs[0].1.access.protected = true;
    assert!(matches!(
        tabs.handle(engine, Request::Checkpoint(id))?,
        Event::Checkpointed(_, Status::Failed(_))
    ));
    assert_eq!(std::fs::read(&copy)?, before);
    drop(tabs);
    std::fs::write(&copy, b"unreadable")?;
    let mut session = session(profile);
    let item = session.recovery.scan()?.pop().unwrap();
    assert!(
        session
            .handle(engine, Request::Recover(item.key.clone(), None))
            .is_err()
    );
    assert!(copy.exists() && session.tabs.is_empty());
    session.handle(engine, Request::DiscardDraft(item.key))?;
    assert!(!copy.exists() && session.recovery.scan()?.is_empty());
    Ok(())
}
