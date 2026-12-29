//! Native recovery copies. One locked directory per dirty tab, held until an
//! explicit discard, a successful save or undo back to the saved revision.
//! Dropping the worker releases its locks without deleting recoverable data.
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    time::{Duration, Instant, SystemTime},
};

const IDLE: Duration = Duration::from_millis(1500);
const MAX_WAIT: Duration = Duration::from_secs(8);
const RETRY: Duration = Duration::from_secs(20);
const RECORD: &str = "source.ron";
const COPY: &str = "draft.pdf";
const LOCK: &str = "session.lock";

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    #[default]
    None,
    Pending,
    Saved,
    Failed(String),
    CleanupFailed(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key(String);

impl Key {
    fn parse(s: &str) -> Option<Self> {
        let token = s.strip_prefix("draft-")?;
        (token.len() == 16 && token.bytes().all(|b| b.is_ascii_alphanumeric()))
            .then(|| Self(s.to_owned()))
    }
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq, Clone, Copy)]
pub(super) struct Stamp {
    size: u64,
    modified: u64,
}

pub(super) fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = fs::metadata(path).ok()?;
    let modified = metadata
        .modified()
        .ok()?
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?
        .as_nanos()
        .try_into()
        .ok()?;
    Some(Stamp {
        size: metadata.len(),
        modified,
    })
}

#[derive(Default, Debug, Serialize, Deserialize)]
struct Origin {
    original: Option<PathBuf>,
    stamp: Option<Stamp>,
    protected: bool,
}

impl Origin {
    fn label(&self) -> String {
        self.original
            .as_deref()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .unwrap_or("未命名 PDF")
            .to_owned()
    }
}

#[derive(Debug, PartialEq)]
pub enum SourceState {
    Untitled,
    Unchanged,
    Missing,
    Changed,
    Unknown,
}

pub struct Offer {
    pub key: Key,
    pub name: String,
    pub source: Option<PathBuf>,
    pub protected: bool,
    pub state: SourceState,
    pub modified: SystemTime,
    pub bytes: u64,
}

#[derive(Default)]
pub(super) struct Store {
    root: Option<PathBuf>,
    enabled: bool,
}

fn regular_file(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.file_type().is_file())
}

impl Store {
    pub fn new(profile: Option<&Path>) -> Self {
        Self {
            root: profile.map(|p| p.join("recovery")),
            enabled: true,
        }
    }

    fn root(&self) -> Result<&Path> {
        self.root.as_deref().context("找不到本機復原資料夾")
    }

    fn create(&self, origin: &Origin) -> Result<Slot> {
        let root = self.root()?;
        fs::create_dir_all(root).context("無法建立復原資料夾")?;
        let temp = tempfile::Builder::new()
            .prefix("draft-")
            .rand_bytes(16)
            .tempdir_in(root)?;
        let file = File::create_new(temp.path().join(LOCK))?;
        file.try_lock()?;
        write_new_file(
            &temp.path().join(RECORD),
            ron::to_string(origin)?.as_bytes(),
        )?;
        Ok(Slot {
            dir: temp.keep(),
            lease: file,
        })
    }

    // Only operate on the fixed filenames under our own directory. Metadata
    // from a recovered file is descriptive, never a target for cleanup.
    fn claim(&self, key: &Key) -> Result<Slot> {
        let dir = self.root()?.join(&key.0);
        ensure!(
            dir.symlink_metadata()?.file_type().is_dir()
                && regular_file(&dir.join(LOCK))
                && regular_file(&dir.join(COPY)),
            "復原副本不存在或不完整"
        );
        let lease = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(dir.join(LOCK))?;
        lease
            .try_lock()
            .context("另一個 RDF 視窗正在使用這份副本")?;
        Ok(Slot { dir, lease })
    }

    pub fn scan(&self) -> Result<Vec<Offer>> {
        let Some(root) = &self.root else {
            return Ok(Vec::new());
        };
        let mut offers = Vec::new();
        let dirs = match root.read_dir() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(offers),
            other => other.context("無法讀取復原資料夾")?,
        };
        for entry in dirs.flatten() {
            let Some(key) = entry.file_name().to_str().and_then(Key::parse) else {
                continue;
            };
            let Ok(slot) = self.claim(&key) else {
                continue;
            };
            let Ok(metadata) = slot.dir.join(COPY).metadata() else {
                continue;
            };
            let origin = slot.origin();
            let state = if let Some(path) = origin.original.as_ref() {
                if path.to_string_lossy().starts_with(r"\\") || !path.is_absolute() {
                    SourceState::Unknown
                } else if let Some(now) = stamp(path) {
                    if origin.stamp == Some(now) {
                        SourceState::Unchanged
                    } else {
                        SourceState::Changed
                    }
                } else {
                    SourceState::Missing
                }
            } else if regular_file(&slot.dir.join(RECORD)) {
                SourceState::Untitled
            } else {
                SourceState::Unknown
            };
            offers.push(Offer {
                key,
                name: origin.label(),
                source: origin.original,
                protected: origin.protected,
                state,
                modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                bytes: metadata.len(),
            });
        }
        offers.sort_by_key(|o| std::cmp::Reverse(o.modified));
        Ok(offers)
    }

    pub fn discard(&self, key: &Key) -> Result<()> {
        let slot = self.claim(key)?;
        slot.remove_copy()?;
        slot.cleanup();
        Ok(())
    }

    pub fn guard(&self, path: &Path) -> Result<()> {
        if let Some(root) = self.root.as_ref().and_then(|r| r.canonicalize().ok())
            && path
                .parent()
                .and_then(|dir| dir.canonicalize().ok())
                .is_some_and(|dir| dir.starts_with(root))
        {
            anyhow::bail!("請改用復原資料夾以外的位置")
        }
        Ok(())
    }
}

struct Slot {
    dir: PathBuf,
    lease: File,
}

impl Slot {
    fn origin(&self) -> Origin {
        let path = self.dir.join(RECORD);
        if !regular_file(&path) || !path.metadata().is_ok_and(|m| m.len() <= 256 * 1024) {
            return Origin::default();
        }
        fs::read_to_string(path)
            .ok()
            .and_then(|s| ron::from_str(&s).ok())
            .unwrap_or_default()
    }

    fn remove_copy(&self) -> Result<()> {
        // Remove the copy while this slot is still exclusively held. The
        // remaining metadata is no longer discoverable after that point.
        let path = self.dir.join(COPY);
        if let Err(e) = fs::remove_file(path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(e).context("無法移除復原副本");
        }
        Ok(())
    }

    fn cleanup(self) {
        let _ = fs::remove_file(self.dir.join(RECORD));
        drop(self.lease);
        let _ = fs::remove_file(self.dir.join(LOCK));
        let _ = fs::remove_dir(self.dir);
    }
}

/// Kept separate from the document path. A recovered file always requires Save As.
pub struct Recovered {
    pub title: String,
    source: Option<PathBuf>,
}

impl Recovered {
    pub fn suggested_copy(&self) -> (Option<&Path>, String) {
        let path = self.source.as_deref();
        let folder = path
            .and_then(Path::parent)
            .filter(|p| p.is_absolute() && !p.to_string_lossy().starts_with(r"\\") && p.is_dir());
        let stem = path
            .and_then(Path::file_stem)
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty() && s.len() < 230)
            .unwrap_or("RDF");
        (folder, format!("{stem}-recovered.pdf"))
    }
}

#[derive(Default)]
pub(super) struct Draft {
    pub stamp: Option<Stamp>,
    recovered: Option<Origin>,
    slot: Option<Slot>,
    cleanup_pending: bool,
    staged: Option<u64>,
    waiting: Option<(Instant, Instant)>,
    pub status: Status,
}

impl Draft {
    pub fn from_path(path: Option<&Path>) -> Self {
        Self {
            stamp: path.and_then(stamp),
            ..Default::default()
        }
    }
    pub fn recovered_info(&self) -> Option<Box<Recovered>> {
        self.recovered.as_ref().map(|origin| {
            Box::new(Recovered {
                title: format!("復原 · {}", origin.label()),
                source: origin.original.clone(),
            })
        })
    }

    pub fn guard(&self, path: &Path) -> Result<()> {
        if let Some(original) = self.recovered.as_ref().and_then(|r| r.original.as_ref()) {
            let canonical = path.canonicalize().ok();
            ensure!(
                path != original
                    && canonical.is_none_or(|p| Some(p) != original.canonicalize().ok()),
                "請為復原副本選擇其他檔名，保留原檔"
            );
        }
        Ok(())
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.waiting.map(|w| w.1)
    }

    fn schedule(&mut self, revision: u64, now: Instant) {
        if self.staged == Some(revision) {
            self.waiting = None;
            self.status = Status::Saved;
            return;
        }
        let first = self.waiting.map_or(now, |v| v.0);
        self.waiting = Some((first, (now + IDLE).min(first + MAX_WAIT)));
        self.status = Status::Pending;
    }

    // If a file is temporarily locked, retry without ever reusing that slot
    // (its source and stamp may refer to an earlier Save As destination).
    fn clear_when_clean(&mut self) {
        if let Err(e) = self.clear() {
            self.staged = None;
            self.recovered = None;
            self.cleanup_pending = true;
            self.status = Status::CleanupFailed(format!("{e:#}"));
            let now = Instant::now();
            self.waiting = Some((now, now + RETRY));
        }
    }

    pub fn clear(&mut self) -> Result<()> {
        if let Some(slot) = &self.slot {
            slot.remove_copy()?;
        }
        self.waiting = None;
        self.staged = None;
        self.cleanup_pending = false;
        if let Some(slot) = self.slot.take() {
            slot.cleanup();
        }
        self.status = Status::None;
        self.recovered = None;
        Ok(())
    }
}

impl<'a> Documents<'a> {
    pub(super) fn next_checkpoint(&self) -> Option<(TabId, Duration)> {
        if !self.recovery.enabled {
            return None;
        }
        self.tabs
            .iter()
            .filter_map(|(id, doc)| Some((*id, doc.draft.deadline()?)))
            .min_by_key(|(_, at)| *at)
            .map(|(id, at)| (id, at.saturating_duration_since(Instant::now())))
    }

    pub(super) fn after_change(&mut self, event: &mut Event) {
        if !self.recovery.enabled {
            return;
        }
        let (info, changed) = match event {
            Event::Saved(info) | Event::Updated(info, _) => (info, true),
            #[cfg(windows)]
            Event::Recognized(info, ..) => (info, true),
            Event::TabSelected {
                active: Some((_, info)),
                ..
            } => (info, false),
            _ => return,
        };
        let Some(index) = self.active else {
            return;
        };
        let doc = &mut self.tabs[index].1;
        if info.dirty {
            if changed || doc.draft.status == Status::None {
                doc.draft.schedule(doc.revision, Instant::now());
            }
        } else {
            doc.draft.clear_when_clean();
        }
        info.backup = doc.draft.status.clone();
        info.recovered = doc.draft.recovered_info();
    }

    pub(super) fn checkpoint(&mut self, tab: TabId) -> Result<Event> {
        let (_, doc) = self
            .tabs
            .iter_mut()
            .find(|(id, _)| tab == *id)
            .context("找不到此分頁")?;
        if doc.saved_revision == Some(doc.revision) {
            doc.draft.clear_when_clean();
        } else if doc.draft.staged != Some(doc.revision) {
            if let Err(error) = doc.write_draft(&self.recovery) {
                doc.draft.status = Status::Failed(format!("{error:#}"));
                let now = Instant::now();
                doc.draft.waiting = Some((now, now + RETRY));
            } else {
                doc.draft.staged = Some(doc.revision);
                doc.draft.waiting = None;
                doc.draft.status = Status::Saved;
            }
        } else {
            doc.draft.waiting = None;
        }
        Ok(Event::Checkpointed(tab, doc.draft.status.clone()))
    }

    pub(super) fn recover(
        &mut self,
        engine: &'a Engine,
        key: Key,
        secret: Option<Secret>,
    ) -> Result<Event> {
        let slot = self.recovery.claim(&key)?;
        let origin = slot.origin();
        let opened = open_with_password(
            engine,
            slot.dir.join(COPY),
            secret.as_ref().map(|s| s.as_str()),
        );
        let mut doc = match opened {
            Ok(doc) => doc,
            Err(e)
                if matches!(
                    e.downcast_ref::<PdfiumError>(),
                    Some(PdfiumError::PdfiumLibraryInternalError(
                        PdfiumInternalError::PasswordError
                    ))
                ) =>
            {
                return Ok(Event::RecoveryPassword(key, secret.is_some()));
            }
            Err(_) => anyhow::bail!("無法開啟復原副本，檔案可能已損壞。副本仍然保留。"),
        };
        ensure!(
            !origin.protected || doc.access.protected,
            "副本缺少原有的密碼保護，未開啟"
        );
        ensure!(
            !doc.access.read_only(),
            "請使用有編輯權限的密碼開啟復原副本"
        );
        doc.path = None;
        doc.saved_revision = None;
        doc.draft = Draft {
            stamp: origin.stamp,
            recovered: Some(origin),
            cleanup_pending: false,
            slot: Some(slot),
            staged: Some(doc.revision),
            waiting: None,
            status: Status::Saved,
        };
        Ok(self.insert(doc))
    }
}

impl Document<'_> {
    fn write_draft(&mut self, store: &Store) -> Result<()> {
        if self.draft.cleanup_pending {
            self.draft.clear()?;
        }
        if self.draft.slot.is_none() {
            let original = self
                .path
                .as_deref()
                .and_then(|p| std::path::absolute(p).ok());
            let origin = Origin {
                original,
                stamp: self.draft.stamp,
                protected: self.access.protected,
            };
            self.draft.slot = Some(store.create(&origin)?);
        }
        let slot = self.draft.slot.as_ref().context("未能建立復原副本")?;
        // The normal save path seals protected documents before staging
        // anything on disk and only replaces the prior copy after sync.
        self.save(&slot.dir.join(COPY))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delaying_edits_has_a_limit_and_reverted_edits_reuse_the_previous_copy() {
        let now = Instant::now();
        let mut draft = Draft::default();
        for i in 0..8 {
            draft.schedule(i, now + Duration::from_secs(i));
            assert_eq!(
                draft.deadline(),
                Some((now + Duration::from_secs(i) + IDLE).min(now + MAX_WAIT))
            );
        }
        draft.staged = Some(7);
        draft.schedule(7, now + MAX_WAIT);
        assert!(draft.deadline().is_none() && draft.status == Status::Saved);
    }

    #[test]
    fn failed_cleanup_is_retried_without_losing_the_lock() -> Result<()> {
        let profile = tempfile::tempdir()?;
        let store = Store::new(Some(profile.path()));
        let slot = store.create(&Origin::default())?;
        let blocked = slot.dir.join(COPY);
        fs::create_dir(&blocked)?;
        let mut draft = Draft {
            slot: Some(slot),
            staged: Some(3),
            ..Default::default()
        };
        draft.clear_when_clean();
        assert!(draft.slot.is_some() && draft.cleanup_pending);
        assert!(draft.deadline().is_some() && draft.staged.is_none());
        assert!(matches!(draft.status, Status::CleanupFailed(_)));
        fs::remove_dir(&blocked)?;
        draft.clear_when_clean();
        assert!(draft.slot.is_none() && !draft.cleanup_pending);
        assert!(draft.deadline().is_none() && draft.status == Status::None);
        assert!(!blocked.parent().unwrap().exists());
        Ok(())
    }

    #[test]
    fn only_managed_directories_can_be_offered() {
        assert!(Key::parse("draft-0123ABCDEFGHabcd").is_some());
        for key in [
            "..",
            "draft-invalid",
            "draft-abcdefgh/ijklmno",
            "draft-01234567..abcdef",
            "not-a-draft",
        ] {
            assert!(Key::parse(key).is_none());
        }
    }
}
