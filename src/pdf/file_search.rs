//! Read-only multi-PDF searches run in short slices on the document worker.
//! There is at most one extra PDFium document, never an extra editor tab.
use super::*;
use crate::{job::Job, page_text::search::Term};
use std::{
    collections::HashSet,
    fs::{File, Metadata},
    time::{Duration, Instant, SystemTime},
};

pub(crate) const MAX_FILES: usize = 64;
pub(crate) const MAX_ROWS: usize = 10_000;
const STALE: &str = "此檔案已變更或已關閉，請重新搜尋";
const BLOCKED: &str = "此文件禁止複製文字";
const TOO_LARGE: &str = "超過每份 128 MiB 的搜尋上限";
const UNREADABLE: &str = "無法讀取此 PDF";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    Tab(TabId, u64),
    Disk(u64, Option<SystemTime>),
}

impl Origin {
    fn disk(metadata: &Metadata) -> Self {
        Self::Disk(metadata.len(), metadata.modified().ok())
    }
}

pub(crate) struct Batch {
    pub job: Job,
    pub file: usize,
    pub origin: Option<Origin>,
    pub scanned: i32,
    pub total: i32,
    pub hits: Vec<Match>,
    pub issue: Option<&'static str>,
    pub limited: bool,
    pub done: bool,
}

struct Current<'a> {
    origin: Origin,
    external: Option<PdfDocument<'a>>,
    next: i32,
}

pub(super) struct Scan<'a> {
    job: Job,
    term: Term,
    paths: Vec<PathBuf>,
    seen: HashSet<PathBuf>,
    file: usize,
    current: Option<Current<'a>>,
    rows: usize,
}

impl<'a> Scan<'a> {
    pub(super) fn new(paths: Vec<PathBuf>, query: Query) -> Self {
        Self {
            job: query.job,
            term: query.options.term(&query.text),
            paths,
            seen: HashSet::new(),
            file: 0,
            current: None,
            rows: 0,
        }
    }

    pub(super) fn cancelled(&self) -> bool {
        self.job.cancelled()
    }

    fn open_selected(
        &mut self,
        engine: &'a Pdfium,
        docs: &Documents<'a>,
    ) -> Result<Current<'a>, &'static str> {
        let path = &self.paths[self.file];
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("pdf"))
        {
            return Err("只接受 PDF 檔案");
        }
        let key = path.canonicalize().unwrap_or_else(|_| path.clone());
        if docs.recovery.guard(&key).is_err() {
            return Err("無法搜尋復原資料夾內的檔案");
        }
        if !self.seen.insert(key) {
            return Err("重複選取，已略過");
        }
        if let Some(index) = docs.index_for_path(path) {
            let (id, doc) = &docs.tabs[index];
            if !doc.access.copy {
                return Err(BLOCKED);
            }
            if doc
                .source
                .as_ref()
                .or(doc.original.as_ref())
                .is_some_and(|s| s.len() > HISTORY_BYTES)
            {
                return Err(TOO_LARGE);
            }
            return Ok(Current {
                origin: Origin::Tab(*id, doc.revision),
                external: None,
                next: 0,
            });
        }
        if !path.is_file() {
            return Err(UNREADABLE);
        }
        let file = File::open(path).map_err(|_| UNREADABLE)?;
        let meta = file.metadata().map_err(|_| UNREADABLE)?;
        if !meta.is_file() {
            return Err(UNREADABLE);
        }
        if meta.len() > HISTORY_BYTES as u64 {
            return Err(TOO_LARGE);
        }
        let pdf = engine
            .load_pdf_from_reader(file, None)
            .map_err(|err| match err {
                PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
                    "需要密碼，請先開啟並解鎖文件"
                }
                _ => UNREADABLE,
            })?;
        if !matches!(
            pdf.permissions().security_handler_revision(),
            Ok(PdfSecurityHandlerRevision::Unprotected)
        ) {
            // Only the normal open/unlock path determines effective access.
            return Err("此文件受保護，請先開啟以確認權限");
        }
        if pdf.pages().is_empty() {
            return Err("沒有可搜尋的頁面");
        }
        Ok(Current {
            origin: Origin::disk(&meta),
            external: Some(pdf),
            next: 0,
        })
    }

    fn read(
        &mut self,
        engine: &'a Pdfium,
        docs: &Documents<'a>,
        batch: &mut Batch,
    ) -> Result<(), &'static str> {
        let start = Instant::now();
        if self.current.is_none() {
            self.current = Some(self.open_selected(engine, docs)?);
        }
        let current = self.current.as_mut().ok_or(UNREADABLE)?;
        let pdf = match current.origin {
            Origin::Tab(id, revision) => {
                let (_, doc) = docs.tabs.iter().find(|(tab, _)| *tab == id).ok_or(STALE)?;
                if doc.revision != revision || !doc.access.copy {
                    return Err(STALE);
                }
                &doc.pdf
            }
            Origin::Disk(..) => current.external.as_ref().ok_or(UNREADABLE)?,
        };
        batch.origin = Some(current.origin);
        batch.total = pdf.pages().len();
        let end = current.next.saturating_add(32).min(batch.total);
        while current.next < end && !self.job.cancelled() {
            let index = current.next;
            let page = pdf.pages().get(index).map_err(|_| "有頁面無法開啟")?;
            let text = visible_text(&page).map_err(|_| "有頁面無法讀取文字")?;
            if let Some(hit) = search_index::find_in(text, index, &self.term) {
                batch.hits.push(hit);
                self.rows += 1;
            }
            current.next += 1;
            batch.scanned = current.next;
            if self.rows >= MAX_ROWS {
                batch.limited = current.next < batch.total || self.file + 1 < self.paths.len();
                break;
            }
            if start.elapsed() >= Duration::from_millis(12) {
                break;
            }
        }
        Ok(())
    }
}

impl<'a> Documents<'a> {
    pub(super) fn scan_files(&mut self, engine: &'a Pdfium) -> Result<Event> {
        let mut scan = self.file_scan.take().context("沒有進行中的多檔搜尋")?;
        ensure!(
            (1..=MAX_FILES).contains(&scan.paths.len()),
            "請選取 1 至 64 份 PDF"
        );
        let mut batch = Batch {
            job: scan.job.clone(),
            file: scan.file,
            origin: None,
            scanned: 0,
            total: 0,
            hits: Vec::new(),
            issue: None,
            limited: false,
            done: false,
        };
        if !scan.cancelled() {
            batch.issue = scan.read(engine, self, &mut batch).err();
        }
        if batch.issue.is_some() || batch.scanned == batch.total {
            scan.current = None;
            scan.file += 1;
        }
        batch.done = scan.cancelled() || batch.limited || scan.file == scan.paths.len();
        if !batch.done {
            self.file_scan = Some(scan);
        }
        Ok(Event::FileMatches(batch))
    }

    pub(super) fn open_match(
        &mut self,
        engine: &'a Pdfium,
        path: PathBuf,
        origin: Origin,
    ) -> Result<Event> {
        let index = self.index_for_path(&path);
        match origin {
            Origin::Tab(id, revision) => {
                let index = index.context(STALE)?;
                let (tab, doc) = &self.tabs[index];
                ensure!(
                    *tab == id && doc.revision == revision && doc.access.copy,
                    STALE
                );
                self.active = Some(index);
                Ok(self.selected(None))
            }
            Origin::Disk(..) => {
                let meta = path.metadata().context(STALE)?;
                ensure!(
                    meta.len() <= HISTORY_BYTES as u64 && origin == Origin::disk(&meta),
                    STALE
                );
                if let Some(index) = index {
                    let doc = &self.tabs[index].1;
                    ensure!(
                        doc.saved_revision == Some(doc.revision) && doc.access.copy,
                        STALE
                    );
                }
                self.open(engine, path, None)
            }
        }
    }
}

#[cfg(test)]
pub(super) fn verify(engine: &Engine) -> Result<()> {
    use std::fs;
    let temp = tempfile::tempdir()?;
    let path = |name: &str| temp.path().join(format!("{name}.pdf"));
    let open = path("Open");
    let disk = path("Second");
    let restricted = path("Restricted");
    let secret = path("Secret");
    let bad = path("Bad");
    let huge = path("Huge");
    let missing = path("Missing");
    let mut example = Document::new(example(engine)?, None);
    example.save(&open)?;
    fs::copy(&open, &disk)?;
    fs::copy(&open, &restricted)?;
    example.handle(
        engine,
        Request::Protect(secret.clone(), Secret::new("verify".into())),
    )?;
    fs::write(&bad, b"invalid")?;
    File::create(&huge)?.set_len(HISTORY_BYTES as u64 + 1)?;
    let original = fs::read(&open)?;
    let mut docs = Documents::default();
    docs.handle(engine, Request::Open(open.clone()))?;
    docs.handle(
        engine,
        Request::Edit(0, Edit::InsertBlank(Default::default())),
    )?;
    docs.handle(engine, Request::Open(restricted.clone()))?;
    docs.tabs[1].1.access.copy = false;
    docs.handle(engine, Request::Example)?;
    let active = docs.active;
    let selected = vec![
        open.clone(),
        disk.clone(),
        temp.path().join(".").join("Second.pdf"),
        restricted,
        secret,
        bad,
        huge,
        missing,
    ];
    let query = || Query {
        options: crate::page_text::search::SearchOptions {
            match_case: true,
            whole_word: true,
        },
        ..Query::new("Review")
    };
    let mut request = Request::SearchFiles(selected.clone(), query());
    let mut matches = vec![];
    let mut issues = vec![];
    loop {
        let Event::FileMatches(batch) = docs.handle(engine, request)? else {
            panic!()
        };
        if let Some(issue) = batch.issue {
            issues.push((batch.file, issue));
        }
        for hit in batch.hits {
            assert!(hit.excerpt.contains("Review"));
            matches.push((batch.file, batch.origin.unwrap(), hit.page, hit.count));
        }
        if batch.done {
            break;
        }
        request = Request::MoreFiles;
    }
    assert_eq!(matches.len(), 2);
    assert_eq!((matches[0].0, matches[0].2, matches[0].3), (0, 3, 1));
    assert_eq!((matches[1].0, matches[1].2, matches[1].3), (1, 2, 1));
    assert_eq!(
        issues.iter().map(|r| r.0).collect::<Vec<_>>(),
        [2, 3, 4, 5, 6, 7]
    );
    assert_eq!(issues[1].1, BLOCKED);
    assert!(issues[2].1.contains("密碼"));
    assert_eq!(issues[4].1, TOO_LARGE);
    assert_eq!(docs.active, active);
    assert_eq!(docs.tabs.len(), 3);
    assert!(docs.file_scan.is_none());
    let Event::TabSelected {
        active: Some((id, info)),
        ..
    } = docs.handle(engine, Request::OpenMatch(open.clone(), matches[0].1))?
    else {
        panic!()
    };
    assert_eq!(id, docs.tabs[0].0);
    assert!(info.dirty && info.can_undo && info.pages == 4);
    assert_eq!(docs.tabs.len(), 3);
    let Event::TabSelected {
        active: Some((_, info)),
        ..
    } = docs.handle(engine, Request::OpenMatch(disk.clone(), matches[1].1))?
    else {
        panic!()
    };
    assert_eq!(info.path.as_ref(), Some(&disk));
    assert_eq!(docs.tabs.len(), 4);
    docs.handle(engine, Request::SelectTab(id))?;
    docs.handle(engine, Request::Undo)?;
    assert!(
        docs.handle(engine, Request::OpenMatch(open.clone(), matches[0].1))
            .is_err()
    );
    fs::write(&disk, b"changed")?;
    assert!(
        docs.handle(engine, Request::OpenMatch(disk, matches[1].1))
            .is_err()
    );
    assert_eq!(fs::read(&open)?, original);

    // Rendering and normal actions have priority. Cancelling discards both
    // the outstanding cursor and any late results, even between files.
    let long = path("Long");
    let mut book = engine.create_new_pdf()?;
    for _ in 0..40 {
        book.pages_mut()
            .create_page_at_end(PdfPagePaperSize::a4())?;
    }
    save_pdf(&book, &long)?;
    drop(book);
    let q = query();
    let job = q.job.clone();
    let Event::FileMatches(first) = docs.handle(engine, Request::SearchFiles(vec![long], q))?
    else {
        panic!()
    };
    assert!(!first.done && docs.file_scan.is_some());
    assert_eq!(first.total, 40);
    assert!((1..=32).contains(&first.scanned));
    let (tx, rx) = mpsc::channel();
    tx.send(Request::ReadText(0)).unwrap();
    assert!(matches!(docs.next_request(&rx), Some(Request::ReadText(0))));
    assert!(matches!(docs.next_request(&rx), Some(Request::MoreFiles)));
    job.cancel();
    drop(tx);
    let Event::FileMatches(stopped) = docs.handle(engine, Request::MoreFiles)? else {
        panic!()
    };
    assert!(stopped.done && stopped.job.cancelled() && stopped.hits.is_empty());
    assert!(docs.file_scan.is_none());
    let mut limited = Scan::new(vec![open], Query::new("RDF"));
    limited.rows = MAX_ROWS - 1;
    docs.file_scan = Some(limited);
    let Event::FileMatches(last) = docs.handle(engine, Request::MoreFiles)? else {
        panic!()
    };
    assert!(last.done && last.limited && last.hits.len() == 1);
    assert!(docs.file_scan.is_none());
    Ok(())
}
