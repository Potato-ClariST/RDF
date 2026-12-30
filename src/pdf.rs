#[cfg(test)]
mod benchmark;
#[cfg(test)]
mod color_verification;
pub(crate) mod comments;
pub(crate) mod compare;
mod display;
pub use display::PaperColors;
pub(crate) mod file_search;
#[cfg(test)]
mod form_rules_verification;
#[cfg(test)]
mod form_verification;
pub(crate) mod image_edit;
pub(crate) mod links;
#[cfg(test)]
mod mark_verification;
mod picture;
pub use picture::ImageSource;
#[cfg(all(windows, test))]
mod ocr_verification;
pub(crate) mod office_export;
pub(crate) mod office_import;
pub(crate) mod optimize;
pub(crate) mod organize;
pub(crate) mod organizer_io;
pub(crate) mod parts;
#[cfg(all(windows, test))]
mod print_verification;
pub(crate) mod privacy;
mod reading_order;
#[cfg(test)]
mod reading_verification;
pub(crate) mod recovery;
#[cfg(test)]
mod recovery_verification;
#[cfg(test)]
mod redaction_verification;
pub(crate) mod replace;
pub(crate) use reading_order::characters;
mod search_index;
pub use search_index::Query;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use anyhow::{Context, Result, ensure};
use eframe::egui::{ColorImage, Context as UiContext, Pos2, Rect, Vec2, pos2, vec2};
use pdfium_render::prelude::*;

use crate::annotation_edit::{self, Geometry};
use crate::bookmarks::{self, BookmarkEdit};
use crate::form_design;
use crate::page_objects;
use crate::page_text::{
    AnnotationGeometry, AnnotationMark, ChoiceField, ChoiceKind, ChoiceSelection, FormField,
    FormValue, Glyph, PageText, TextRun, TextSpan,
};
use crate::pdfium_edit::{self, FormAction, InkPoint};
use crate::placed_text;
use crate::protection::{Access, Protection, Secret};
use crate::review::{self, Review};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Render {
    pub page: i32,
    pub width: i32,
}

#[derive(Clone, Copy)]
pub struct PagePosition {
    pub x: f32,
    pub y: f32,
}

pub enum Edit {
    MarkAcross(TextSpan, review::Markup, review::Rgb),
    Rotate,
    Delete,
    InsertBlank(crate::paper::Paper),
    Move(i32),
    MovePages(organize::MovePlan),
    Import(PathBuf),
    Crop(Rect),
    Reply(comments::Reply),
    Review(Review, review::Rgb),
    Ink(Vec<Pos2>, review::Rgb),
    Recolor {
        index: usize,
        color: review::Rgb,
    },
    Bookmark(BookmarkEdit),
    Design(form_design::Change),
    AdvancedForm(Box<form_design::advanced::Plan>),
    ReplaceMatches(Box<replace::Plan>, crate::job::Job),
    FillForm {
        widget: usize,
        value: FormValue,
    },
    Comment {
        color: review::Rgb,
        position: PagePosition,
        text: String,
    },
    ChangeComment {
        index: usize,
        text: String,
    },
    MoveAnnotation {
        index: usize,
        position: PagePosition,
    },
    MoveInk {
        index: usize,
        delta: Vec2,
    },
    ResizeShape {
        index: usize,
        bounds: Rect,
    },
    RemoveAnnotation(usize),
    Object(page_objects::Edit),
    ModifyPicture(Box<image_edit::Draft>, Rect),
    PlaceMark(crate::marks::Placement),
    Image {
        position: PagePosition,
        path: PathBuf,
    },
    Text {
        position: PagePosition,
        text: String,
        style: placed_text::Style,
    },
    Paragraph(placed_text::paragraph::Change),
    ReplaceText {
        object: usize,
        original: String,
        text: String,
        local_font: bool,
    },
}

pub enum Request {
    Optimize(optimize::Task),
    InspectForm(i32),
    Organize(organizer_io::Task),
    Privacy(privacy::Task),
    OfficeExport(office_export::Task),
    OfficeImport(office_import::Task),
    Compare(compare::Task),
    ListDrafts,
    Recover(recovery::Key, Option<Secret>),
    DiscardDraft(recovery::Key),
    Checkpoint(TabId),
    Open(PathBuf),
    OpenRecent(PathBuf),
    Unlock(PathBuf, Secret),
    Comments,
    CommentSummary {
        revision: u64,
        selected: Vec<usize>,
        path: PathBuf,
    },
    Protect(PathBuf, Secret),
    Redact {
        path: PathBuf,
        mode: crate::redact::Mode,
        marks: Vec<crate::redact::Mark>,
        job: crate::job::Job,
    },
    #[cfg(windows)]
    Sign {
        certificate: PathBuf,
        password: Secret,
        path: PathBuf,
    },
    #[cfg(windows)]
    VerifySignatures,
    #[cfg(windows)]
    OcrLanguages,
    #[cfg(windows)]
    Ocr {
        first: i32,
        last: i32,
        language: crate::ocr::windows_ocr::LanguageChoice,
        direction: crate::ocr::windows_ocr::Direction,
        job: crate::job::Job,
    },
    Create(crate::paper::Paper),
    FromImages(Vec<PathBuf>),
    Example,
    SelectTab(TabId),
    CloseTab,
    Draw(Render),
    DrawView(Render, PaperColors),
    Search(Query),
    SearchFiles(Vec<PathBuf>, Query),
    MoreFiles,
    OpenMatch(PathBuf, file_search::Origin),
    PrepareSearch(Option<TabId>),
    CopyText(i32),
    CopySpan(TextSpan),
    CopyImage(i32, ImageSource, crate::job::Job),
    ReadText(i32),
    FindForm {
        page: i32,
        backwards: bool,
    },
    PageSizes,
    #[cfg(windows)]
    Print {
        owner: isize,
        current: i32,
    },
    #[cfg(windows)]
    PrintPreview {
        settings: crate::printing::Settings,
        index: usize,
        edge: usize,
        job: crate::job::Job,
    },
    #[cfg(windows)]
    PrintLayout {
        owner: isize,
        settings: crate::printing::Settings,
        job: crate::job::Job,
    },
    InspectField {
        page: i32,
        widget: usize,
        proposed: Option<Rect>,
    },
    PreviewParagraph(i32, placed_text::paragraph::Change),
    InspectPicture(i32, page_objects::Item),
    PreparePicture(i32, page_objects::Item, Option<PathBuf>),
    ReviewReplacements(replace::Options, crate::job::Job),
    Edit(i32, Edit),
    Undo,
    Redo,
    Save(PathBuf),
    Extract {
        first: i32,
        last: i32,
        path: PathBuf,
    },
    Split {
        after: i32,
        directory: PathBuf,
    },
    ExportImage {
        page: i32,
        path: PathBuf,
    },
}

pub type TabId = u64;

pub struct Info {
    pub backup: recovery::Status,
    pub recovered: Option<Box<recovery::Recovered>>,
    pub access: Access,
    pub path: Option<PathBuf>,
    pub pages: i32,
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub can_undo_move: bool,
    pub can_redo_move: bool,
    pub form_alert: Option<form_design::advanced::Alert>,
    pub outline: Vec<OutlineItem>,
}

pub struct OutlineItem {
    pub index: usize,
    pub title: String,
    pub page: Option<i32>,
    pub parent: Option<usize>,
    pub depth: usize,
}

pub struct Match {
    pub page: i32,
    pub count: usize,
    pub excerpt: String,
}

/// What remains valid in the viewer after an edit. New annotations only
/// touch the target page. Existing objects may be shared between pages.
#[derive(Clone)]
pub enum Refresh {
    Annotated(i32),
    PlacedMark(i32, page_objects::Item),
    Content,
    Layout,
    Navigate(i32),
    Reordered(organize::Focus),
}

pub enum Event {
    Optimized(Result<optimize::Reply>),
    FormPreview(Box<form_design::advanced::Preview>),
    Organized(organizer_io::Reply),
    Privacy(privacy::Reply),
    OfficeExported(Result<office_export::Reply>),
    OfficeImport(office_import::Reply),
    Compared(compare::Reply),
    MissingRecent(PathBuf),
    Drafts {
        offers: Vec<recovery::Offer>,
        startup: bool,
    },
    RecoveryPassword(recovery::Key, bool),
    Checkpointed(TabId, recovery::Status),
    PasswordRequired {
        path: PathBuf,
        retry: bool,
    },
    #[cfg(windows)]
    Signatures(Vec<crate::signature::Report>, Option<PathBuf>),
    TabSelected {
        active: Option<(TabId, Info)>,
        closed: Option<TabId>,
    },
    FieldDesign(form_design::Selection, Option<Rect>),
    ParagraphPreview(ColorImage, usize),
    PictureAccess(i32, page_objects::Item, Option<String>),
    PicturePreview(Box<image_edit::Draft>, ColorImage),
    Comments(comments::List),
    Replacements(Box<replace::Plan>),
    Updated(Info, Refresh),
    #[cfg(windows)]
    OcrLanguages(Option<crate::ocr::windows_ocr::Languages>),
    #[cfg(windows)]
    Recognized(Info, i32, usize, usize),
    Saved(Info),
    Exported(&'static str, PathBuf),
    Redacted(PathBuf, Option<crate::redact::selective::Summary>),
    Drawn(Render, Result<ColorImage>),
    ViewDrawn(Render, PaperColors, Result<ColorImage>),
    Matches(Query, Vec<Match>),
    FileMatches(file_search::Batch),
    Text(String),
    CopiedSelection(String),
    CopiedImage(ImageSource, ColorImage),
    TextLayer(i32, Result<PageText>),
    FormFound {
        field: Option<(i32, usize)>,
        backwards: bool,
    },
    PageSizes(Vec<Vec2>),
    #[cfg(windows)]
    Printed(bool),
    #[cfg(windows)]
    PrintPreview(crate::job::Job, Result<Box<crate::printing::Preview>>),
    Cancelled,
    Failure(String),
}

pub fn start(ui: UiContext, profile: Option<PathBuf>) -> (Sender<Request>, Receiver<Event>) {
    let (tx, requests) = mpsc::channel();
    let (events, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let report = |event| {
            let _ = events.send(event);
            ui.request_repaint();
        };
        let engine = match bind() {
            Ok(engine) => engine,
            Err(error) => {
                report(Event::Failure(format!("{error:#}")));
                return;
            }
        };
        let mut documents = Documents {
            recovery: recovery::Store::new(profile.as_deref()),
            ..Default::default()
        };
        if let Ok(offers) = documents.recovery.scan()
            && !offers.is_empty()
        {
            report(Event::Drafts {
                offers,
                startup: true,
            });
        }
        while let Some(request) = documents.next_request(&requests) {
            match documents.handle(&engine, request) {
                Ok(event) => report(event),
                Err(error) if error.is::<crate::job::Cancelled>() => report(Event::Cancelled),
                Err(error) => report(Event::Failure(format!("{error:#}"))),
            }
        }
    });
    (tx, rx)
}

#[derive(Default)]
struct Documents<'a> {
    recovery: recovery::Store,
    tabs: Vec<(TabId, Document<'a>)>,
    active: Option<usize>,
    next_id: TabId,
    preparing: Option<TabId>,
    continuing: Option<Query>,
    file_scan: Option<file_search::Scan<'a>>,
}

impl<'a> Documents<'a> {
    // Index one visible text layer at a time while the search box is open.
    // Check the channel between pages so drawing and edits take precedence.
    fn next_request(&mut self, rx: &Receiver<Request>) -> Option<Request> {
        loop {
            let next = self.next_checkpoint();
            if let Some((tab, wait)) = next
                && wait.is_zero()
            {
                return Some(Request::Checkpoint(tab));
            }
            let request = match rx.try_recv() {
                Ok(request) => request,
                Err(mpsc::TryRecvError::Empty) if self.continuing.is_some() => {
                    if let Some(query) = self.continuing.take().filter(|q| !q.job.cancelled()) {
                        return Some(Request::Search(query));
                    }
                    continue;
                }
                Err(mpsc::TryRecvError::Empty) if self.file_scan.is_some() => {
                    if self.file_scan.as_ref().is_some_and(|s| s.cancelled()) {
                        self.file_scan = None;
                        continue;
                    }
                    return Some(Request::MoreFiles);
                }
                Err(mpsc::TryRecvError::Empty) if self.prepare_page() => continue,
                Err(mpsc::TryRecvError::Empty) => {
                    if let Some((_, wait)) = next {
                        match rx.recv_timeout(wait) {
                            Ok(request) => request,
                            Err(mpsc::RecvTimeoutError::Timeout) => continue,
                            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
                        }
                    } else {
                        rx.recv().ok()?
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => return None,
            };
            if let Request::PrepareSearch(tab) = request {
                self.preparing = tab;
                continue;
            }
            if !matches!(
                request,
                Request::Draw(_)
                    | Request::DrawView(..)
                    | Request::PageSizes
                    | Request::ReadText(_)
            ) {
                self.preparing = None;
            }
            return Some(request);
        }
    }

    fn prepare_page(&mut self) -> bool {
        if let (Some(tab), Some(index)) = (self.preparing, self.active) {
            let (active, doc) = &mut self.tabs[index];
            if *active == tab && doc.access.copy && doc.search_index.prepare_next(&doc.pdf) {
                return true;
            }
        }
        self.preparing = None;
        false
    }

    fn selected(&self, closed: Option<TabId>) -> Event {
        Event::TabSelected {
            active: self.active.map(|index| {
                let (id, document) = &self.tabs[index];
                (*id, document.info())
            }),
            closed,
        }
    }

    fn insert(&mut self, document: Document<'a>) -> Event {
        self.active = Some(self.tabs.len());
        self.tabs.push((self.next_id, document));
        self.next_id += 1;
        self.selected(None)
    }

    fn index_for_path(&self, path: &Path) -> Option<usize> {
        let canonical = path.canonicalize().ok();
        self.tabs.iter().position(|(_, tab)| {
            tab.path.as_deref().is_some_and(|existing| {
                existing == path
                    || canonical.as_ref().is_some_and(|canonical| {
                        existing
                            .canonicalize()
                            .as_ref()
                            .is_ok_and(|other| other == canonical)
                    })
            })
        })
    }

    fn open(
        &mut self,
        engine: &'a Pdfium,
        path: PathBuf,
        password: Option<Secret>,
    ) -> Result<Event> {
        self.recovery.guard(&path)?;
        if let Some(index) = self.index_for_path(&path) {
            self.active = Some(index);
            return Ok(self.selected(None));
        }
        match open_with_password(engine, path.clone(), password.as_ref().map(|s| s.as_str())) {
            Ok(doc) => Ok(self.insert(doc)),
            Err(error)
                if matches!(
                    error.downcast_ref::<PdfiumError>(),
                    Some(PdfiumError::PdfiumLibraryInternalError(
                        PdfiumInternalError::PasswordError
                    ))
                ) =>
            {
                Ok(Event::PasswordRequired {
                    path,
                    retry: password.is_some(),
                })
            }
            Err(error) => Err(error),
        }
    }

    fn handle(&mut self, engine: &'a Engine, request: Request) -> Result<Event> {
        let mut event = self.dispatch(engine, request)?;
        self.after_change(&mut event);
        // Read and draw requests may be interleaved with a large search.
        // A tab switch or a new revision must never resume an old cursor.
        match &event {
            Event::Matches(q, _) => self.continuing = q.next.map(|_| q.clone()),
            Event::TabSelected { .. } | Event::Updated(..) => self.continuing = None,
            #[cfg(windows)]
            Event::Recognized(..) => self.continuing = None,
            _ => {}
        }
        Ok(event)
    }

    fn dispatch(&mut self, engine: &'a Engine, request: Request) -> Result<Event> {
        match request {
            Request::Optimize(task) => Ok(Event::Optimized(self.optimize_task(engine, task))),
            Request::Organize(task) => self.organize_task(engine, task).map(Event::Organized),
            Request::OfficeExport(task) => Ok(Event::OfficeExported(self.office_export(task))),
            Request::OfficeImport(task) => {
                self.office_import(engine, task).map(Event::OfficeImport)
            }
            Request::Compare(task) => self.compare(engine, task).map(Event::Compared),
            Request::ListDrafts => Ok(Event::Drafts {
                offers: self.recovery.scan()?,
                startup: false,
            }),
            Request::DiscardDraft(key) => {
                self.recovery.discard(&key)?;
                Ok(Event::Drafts {
                    offers: self.recovery.scan()?,
                    startup: false,
                })
            }
            Request::Recover(key, password) => self.recover(engine, key, password),
            Request::Checkpoint(tab) => self.checkpoint(tab),
            Request::OpenRecent(path) if !path.is_file() => Ok(Event::MissingRecent(path)),
            Request::Open(path) | Request::OpenRecent(path) => self.open(engine, path, None),
            Request::OpenMatch(path, origin) => self.open_match(engine, path, origin),
            Request::SearchFiles(paths, query) => {
                self.file_scan = Some(file_search::Scan::new(paths, query));
                self.scan_files(engine)
            }
            Request::MoreFiles => self.scan_files(engine),
            Request::Unlock(path, password) => self.open(engine, path, Some(password)),
            Request::Example => Ok(self.insert(Document::new(example(engine)?, None))),
            Request::Create(paper) => {
                let mut pdf = engine.create_new_pdf()?;
                paper.insert(&mut pdf, 0)?;
                let mut document = Document::new(pdf, None);
                document.saved_revision = None;
                Ok(self.insert(document))
            }
            Request::FromImages(paths) => {
                let mut document = Document::new(image_document(engine, &paths)?, None);
                document.saved_revision = None;
                Ok(self.insert(document))
            }
            Request::SelectTab(id) => {
                let index = self.tabs.iter().position(|(key, _)| *key == id);
                self.active = Some(index.context("找不到此分頁")?);
                Ok(self.selected(None))
            }
            Request::CloseTab => {
                let index = self.active.context("沒有開啟的 PDF")?;
                self.tabs[index].1.draft.clear()?;
                let (id, _) = self.tabs.remove(index);
                self.active = (!self.tabs.is_empty()).then(|| index.min(self.tabs.len() - 1));
                Ok(self.selected(Some(id)))
            }
            Request::Split { directory, after } => {
                self.recovery.guard(&directory.join("part-1.pdf"))?;
                let index = self.active.context("請先開啟 PDF")?;
                self.tabs[index]
                    .1
                    .handle(engine, Request::Split { directory, after })
            }
            request => {
                let index = self.active.context("沒有開啟的 PDF")?;
                if let Request::Protect(path, _)
                | Request::Redact { path, .. }
                | Request::CommentSummary { path, .. }
                | Request::ExportImage { path, .. }
                | Request::Privacy(privacy::Task::Save { path, .. })
                | Request::Extract { path, .. } = &request
                {
                    self.recovery.guard(path)?;
                    self.tabs[index].1.draft.guard(path)?;
                    ensure!(
                        self.index_for_path(path).is_none(),
                        "請選擇其他檔名，避免覆寫已開啟的文件"
                    );
                }
                #[cfg(windows)]
                if let Request::Sign { path, .. } = &request {
                    self.recovery.guard(path)?;
                    self.tabs[index].1.draft.guard(path)?;
                    ensure!(
                        self.index_for_path(path).is_none(),
                        "請選擇新檔名，保留原始文件"
                    );
                }
                if let Request::Save(path) = &request {
                    self.recovery.guard(path)?;
                    self.tabs[index].1.draft.guard(path)?;
                    ensure!(
                        self.index_for_path(path).is_none_or(|owner| owner == index),
                        "另一個分頁正在使用這個檔案名稱"
                    );
                }
                self.tabs[index].1.handle(engine, request)
            }
        }
    }
}

// A worker has a single PDFium binding. Initialize Windows OCR on demand
// and keep its apartment across language selection, jobs and tab changes.
struct Engine {
    pdfium: Pdfium,
    #[cfg(windows)]
    runtime: std::cell::OnceCell<windows::core::Result<crate::ocr::windows_ocr::Runtime>>,
}

impl std::ops::Deref for Engine {
    type Target = Pdfium;
    fn deref(&self) -> &Pdfium {
        &self.pdfium
    }
}

#[cfg(windows)]
impl Engine {
    fn ocr(&self) -> Result<&crate::ocr::windows_ocr::Runtime> {
        self.runtime
            .get_or_init(crate::ocr::windows_ocr::Runtime::init)
            .as_ref()
            .map_err(|error| anyhow::anyhow!("無法啟動 Windows OCR：{error}"))
    }
}

fn bind() -> Result<Engine> {
    let folder = std::env::var_os("RDF_PDFIUM_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::current_exe()
                .ok()?
                .parent()
                .map(Path::to_path_buf)
        })
        .context("無法找到 PDFium 所在的資料夾")?;
    let library = Pdfium::pdfium_platform_library_name_at_path(&folder);
    let bindings = Pdfium::bind_to_library(&library)
        .with_context(|| format!("無法載入 PDFium（{}）", library.display()))?;
    Ok(Engine {
        pdfium: Pdfium::new(bindings),
        #[cfg(windows)]
        runtime: Default::default(),
    })
}

#[cfg(test)]
fn open(engine: &Pdfium, path: PathBuf) -> Result<Document<'_>> {
    open_with_password(engine, path, None)
}

// A supported handler must preserve page content. In particular a decoder
// can accept a legacy owner password while yielding unusable page streams.
// Keep PDFium's original document read-only if the working copy differs.
fn same_pages(original: &PdfDocument<'_>, working: &PdfDocument<'_>) -> Result<bool> {
    if original.pages().len() != working.pages().len() {
        return Ok(false);
    }
    for page in original.pages().as_range() {
        let source = original.pages().get(page)?;
        let result = working.pages().get(page)?;
        let key = Render { page, width: 192 };
        if source.width() != result.width()
            || source.height() != result.height()
            || visible_text(&source)? != visible_text(&result)?
            || draw(original, key)? != draw(working, key)?
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn open_with_password<'a>(
    engine: &'a Pdfium,
    path: PathBuf,
    password: Option<&str>,
) -> Result<Document<'a>> {
    ensure!(
        !password.is_some_and(|s| s.contains('\0')),
        "密碼含有無效字元"
    );
    let bytes = Source::new(std::fs::read(&path).context("無法讀取檔案")?);
    let pdf = bytes
        .open(engine, password)
        .context("無法開啟 PDF，請確認檔案完整")?;
    ensure!(!pdf.pages().is_empty(), "PDF 沒有可顯示的頁面");
    let protected = !matches!(
        pdf.permissions().security_handler_revision(),
        Ok(PdfSecurityHandlerRevision::Unprotected)
    );
    let signed = !pdf.signatures().is_empty();
    let mut doc = Document::new(pdf, Some(path));
    if protected {
        let password = password.unwrap_or_default();
        doc.access = Access::for_password(engine, &bytes, password)?;
        if !signed && !doc.access.read_only() {
            if let Ok((protection, clear)) = Protection::unlock(&bytes, password)
                && let Ok(working) = engine.load_pdf_from_byte_vec(clear, None)
                && same_pages(&doc.pdf, &working).unwrap_or(false)
            {
                doc.pdf = working;
                doc.protection = Some(Box::new(protection));
            } else {
                doc.access.restrict_to_view();
            }
        }
    }
    if signed {
        doc.access.signed = true;
        doc.access.restrict_to_view();
    }
    doc.privacy.record(Some(&bytes));
    if doc.access.read_only() {
        doc.original = Some(bytes);
    } else if !protected {
        doc.source = Some(bytes);
    }
    Ok(doc)
}

// Document data is immutable between PDF worker commits. The PDFium
// reader, current revision and undo stack share the same allocation.
#[derive(Clone)]
struct Source(
    Arc<Vec<u8>>,
    std::sync::OnceLock<Option<form_design::advanced::Alert>>,
);

impl Source {
    fn new(bytes: Vec<u8>) -> Self {
        Self(Arc::new(bytes), Default::default())
    }

    fn form_alert(&self, pdf: &PdfDocument<'_>) -> Option<form_design::advanced::Alert> {
        if self.len() > HISTORY_BYTES {
            return None;
        }
        *self
            .1
            .get_or_init(|| form_design::advanced::review(self, pdf))
    }

    fn open<'a>(&self, engine: &'a Pdfium, password: Option<&str>) -> Result<PdfDocument<'a>> {
        Ok(engine.load_pdf_from_reader(std::io::Cursor::new(self.clone()), password)?)
    }
}

impl AsRef<[u8]> for Source {
    fn as_ref(&self) -> &[u8] {
        self.0.as_slice()
    }
}

impl std::ops::Deref for Source {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.as_ref()
    }
}

struct Revision {
    id: u64,
    bytes: Source,
    movement: Option<Box<organize::Movement>>,
}

struct Document<'a> {
    picture_owner: Arc<()>,
    draft: recovery::Draft,
    pdf: PdfDocument<'a>,
    access: Access,
    protection: Option<Box<Protection>>,
    // Read-only documents retain their exact original (possibly encrypted)
    // file. Editable snapshots contain only bytes usable without a password.
    original: Option<Source>,
    source: Option<Source>,
    path: Option<PathBuf>,
    revision: u64,
    next_revision: u64,
    saved_revision: Option<u64>,
    undo: Vec<Revision>,
    redo: Vec<Revision>,
    search_index: search_index::Index,
    privacy: privacy::State,
}

impl<'a> Document<'a> {
    fn new(pdf: PdfDocument<'a>, path: Option<PathBuf>) -> Self {
        Self {
            picture_owner: Arc::new(()),
            pdf,
            draft: recovery::Draft::from_path(path.as_deref()),
            access: Access::default(),
            protection: None,
            original: None,
            source: None,
            path,
            revision: 0,
            next_revision: 1,
            saved_revision: Some(0),
            undo: Vec::new(),
            redo: Vec::new(),
            search_index: Default::default(),
            privacy: Default::default(),
        }
    }

    fn info(&self) -> Info {
        let mut ancestry = std::collections::HashMap::new();
        Info {
            backup: self.draft.status.clone(),
            recovered: self.draft.recovered_info(),
            access: self.access,
            path: self.path.clone(),
            pages: self.pdf.pages().len(),
            dirty: Some(self.revision) != self.saved_revision,
            can_undo: !self.undo.is_empty(),
            can_redo: !self.redo.is_empty(),
            can_undo_move: self.undo.last().is_some_and(|r| r.movement.is_some()),
            can_redo_move: self.redo.last().is_some_and(|r| r.movement.is_some()),
            form_alert: self
                .source
                .as_ref()
                .filter(|_| form_design::advanced::permitted(self.access))
                .and_then(|s| s.form_alert(&self.pdf)),
            outline: self
                .pdf
                .bookmarks()
                .iter()
                .enumerate()
                .filter_map(|(index, bookmark)| {
                    let parent = bookmark
                        .parent()
                        .and_then(|parent| ancestry.get(&parent).copied());
                    let depth = parent.map_or(0, |(_, depth)| depth + 1);
                    let title = bookmark.title();
                    let page = bookmark
                        .destination()
                        .and_then(|destination| destination.page_index().ok())
                        .filter(|page| (0..self.pdf.pages().len()).contains(page));
                    ancestry.insert(bookmark, (index, depth));
                    Some(OutlineItem {
                        index,
                        title: title?,
                        page,
                        parent: parent.map(|(index, _)| index),
                        depth,
                    })
                })
                .collect(),
        }
    }

    fn handle(&mut self, engine: &'a Engine, request: Request) -> Result<Event> {
        match &request {
            Request::Edit(_, Edit::FillForm { .. }) => {
                ensure!(self.access.fill, "此文件禁止填寫表單")
            }
            Request::InspectForm(_) | Request::Edit(_, Edit::AdvancedForm(_)) => {
                ensure!(
                    form_design::advanced::permitted(self.access)
                        && self.protection.is_none()
                        && self.original.is_none()
                        && self.pdf.signatures().is_empty(),
                    "受保護、已簽署或不允許編輯與複製的 PDF 無法使用進階表單"
                );
            }
            Request::Edit(..)
            | Request::PreparePicture(..)
            | Request::InspectField { .. }
            | Request::PreviewParagraph(..) => {
                ensure!(self.access.edit, "此文件僅供閱讀")
            }
            Request::Undo | Request::Redo => ensure!(!self.access.read_only(), "此文件僅供閱讀"),
            #[cfg(windows)]
            Request::Ocr { .. } => {
                ensure!(self.access.edit && self.access.copy, "此文件禁止辨識文字")
            }
            #[cfg(windows)]
            Request::Print { .. } | Request::PrintPreview { .. } | Request::PrintLayout { .. } => {
                ensure!(self.access.print, "此文件禁止高品質列印")
            }
            Request::CopyText(_)
            | Request::CopySpan(_)
            | Request::CopyImage(..)
            | Request::ExportImage { .. } => {
                ensure!(self.access.copy, "此文件禁止複製內容")
            }
            Request::Extract { .. } | Request::Split { .. } => {
                ensure!(
                    organizer_io::permitted(self.access),
                    "已簽署或受限制的文件不能擷取或分割"
                );
            }
            Request::Redact { .. } | Request::Protect(..) => {
                ensure!(
                    !self.access.protected && !self.access.signed,
                    "受保護或已簽署的文件不能執行此操作"
                );
            }
            _ => {}
        }
        match request {
            Request::Draw(key) => Ok(Event::Drawn(key, draw(&self.pdf, key))),
            Request::Privacy(task) => self.handle_privacy(engine, task).map(Event::Privacy),
            Request::DrawView(key, colors) => Ok(Event::ViewDrawn(
                key,
                colors,
                display::draw(&self.pdf, key, colors),
            )),
            #[cfg(windows)]
            Request::VerifySignatures => {
                ensure!(!self.access.protected, "不支援驗證加密文件的簽章");
                let source = self.original.as_ref().context("本文件沒有簽章")?;
                Ok(Event::Signatures(
                    crate::signature::inspect(source, &self.pdf),
                    None,
                ))
            }
            #[cfg(windows)]
            Request::Sign {
                certificate,
                password,
                path,
            } => {
                ensure!(
                    !self.access.protected && !self.access.signed,
                    "僅支援尚未簽署且未加密的文件"
                );
                let data =
                    crate::signature::sign(&self.pdf.save_to_bytes()?, &certificate, &password)?;
                let signed = engine.load_pdf_from_byte_slice(&data, None)?;
                let reports = crate::signature::inspect(&data, &signed);
                ensure!(
                    reports.len() == 1 && reports[0].complete && reports[0].identity.is_some(),
                    "簽署後無法驗證內容，未儲存副本"
                );
                ensure!(
                    same_pages(&self.pdf, &signed)?,
                    "簽署後的頁面內容有差異，未儲存副本"
                );
                write_new_file(&path, &data)?;
                Ok(Event::Signatures(reports, Some(path)))
            }
            Request::Redact {
                path,
                mode,
                marks,
                job,
            } => {
                use crate::redact::{Mode, export, selective};
                job.check()?;
                ensure!(self.access.edit && self.access.copy, "此文件禁止修改或複製");
                ensure!(
                    path.extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
                        && !path.try_exists()?,
                    "請為遮蔽副本選擇尚未使用的 PDF 檔名"
                );
                let (data, summary) = match mode {
                    Mode::Image => (export(engine, &self.pdf, &marks, &job)?, None),
                    Mode::Selective => {
                        let (data, summary) = selective::export(engine, &self.pdf, &marks, &job)?;
                        (data, Some(summary))
                    }
                };
                job.check()?;
                let file = staged_file(&path, &data)?;
                publish_redaction(file, &path, &job)?;
                Ok(Event::Redacted(path, summary))
            }
            Request::Protect(path, password) => {
                let output = Protection::new(&password)?.seal(&self.pdf.save_to_bytes()?)?;
                ensure!(
                    engine.load_pdf_from_byte_slice(&output, None).is_err(),
                    "無法確認密碼保護"
                );
                {
                    let check = engine.load_pdf_from_byte_slice(&output, Some(&password))?;
                    ensure!(
                        same_pages(&self.pdf, &check)?,
                        "加密後的頁面內容有差異，未儲存副本"
                    );
                }
                write_new_file(&path, &output)?;
                Ok(Event::Exported("已建立密碼保護副本", path))
            }
            Request::FindForm { page, backwards } => {
                let field = if backwards {
                    (0..page)
                        .rev()
                        .find_map(|page| self.page_form_field(page, true))
                } else {
                    (page + 1..self.pdf.pages().len())
                        .find_map(|page| self.page_form_field(page, false))
                };
                Ok(Event::FormFound { field, backwards })
            }
            #[cfg(windows)]
            Request::PrintPreview {
                settings,
                index,
                edge,
                job,
            } => {
                // Cancellation belongs to this preview, not to a later request
                // that may already be showing a progress dialog.
                let result =
                    crate::printing::preview(&self.pdf, &settings, index, edge, &job).map(Box::new);
                Ok(Event::PrintPreview(job, result))
            }
            #[cfg(windows)]
            Request::PrintLayout {
                owner,
                settings,
                job,
            } => Ok(Event::Printed(crate::printing::print_layout(
                &self.pdf,
                owner,
                self.print_title(),
                &settings,
                &job,
            )?)),
            #[cfg(windows)]
            Request::Print { owner, current } => Ok(Event::Printed(crate::printing::print(
                &self.pdf,
                owner,
                current,
                self.print_title(),
            )?)),
            Request::Search(mut query) => {
                let budget =
                    std::time::Duration::from_millis(if query.next == Some(0) { 8 } else { 16 });
                let mut hits = self.search_index.batch(&self.pdf, &mut query, budget);
                if !self.access.copy {
                    for hit in &mut hits {
                        hit.excerpt.clear();
                    }
                }
                Ok(Event::Matches(query, hits))
            }
            Request::CopyText(index) => {
                let text = visible_text(&self.pdf.pages().get(index)?)?;
                Ok(Event::Text(text))
            }
            Request::CopyImage(index, source, job) => {
                job.start_page(index)?;
                let image = source.render(engine, &self.pdf, index, &job)?;
                job.check()?;
                Ok(Event::CopiedImage(source, image))
            }
            Request::CopySpan(span) => {
                let mut text = String::new();
                self.for_each_selected_page(span, |_, layer, range| {
                    let selected = layer.copied_text(range);
                    let part = selected.trim_matches(['\r', '\n']);
                    if !part.trim().is_empty() {
                        if !text.is_empty() {
                            text.push('\n');
                        }
                        text.push_str(part);
                    }
                })?;
                Ok(Event::CopiedSelection(text))
            }
            Request::ReadText(index) => Ok(Event::TextLayer(
                index,
                read_layer(
                    &self.pdf,
                    index,
                    self.source.as_deref().map(|data| (&engine.pdfium, data)),
                ),
            )),
            Request::PageSizes => {
                let sizes = self
                    .pdf
                    .pages()
                    .as_range()
                    .map(|index| {
                        self.pdf
                            .pages()
                            .page_size(index)
                            .ok()
                            .map(|rect| vec2(rect.width().value, rect.height().value))
                            .filter(|size| size.is_finite() && size.x > 0.0 && size.y > 0.0)
                            .unwrap_or(vec2(595.0, 842.0))
                    })
                    .collect();
                Ok(Event::PageSizes(sizes))
            }
            #[cfg(windows)]
            Request::OcrLanguages => Ok(Event::OcrLanguages(
                engine
                    .ocr()
                    .and_then(|runtime| runtime.available_languages())
                    .ok(),
            )),
            #[cfg(windows)]
            Request::Ocr {
                first,
                last,
                language,
                direction,
                job,
            } => {
                let recognizer = engine.ocr()?.recognizer(language)?;
                let changed = self.recognize(engine, first, last, &job, |page| {
                    recognizer.recognize(page, direction, &job)
                })?;
                Ok(Event::Recognized(
                    self.info(),
                    changed[0],
                    changed.len(),
                    (last - first + 1) as usize - changed.len(),
                ))
            }
            Request::InspectForm(index) => {
                let page = self.pdf.pages().get(index)?;
                let plan = form_design::advanced::Plan::inspect(
                    &self.snapshot()?.bytes,
                    &page,
                    index,
                    self.revision,
                )?;
                let width = (plan.size.x * 1.75)
                    .min(1300.)
                    .min(1500. * plan.size.x / plan.size.y)
                    .max(1.) as i32;
                let image = render_page(&page, width)?;
                Ok(Event::FormPreview(Box::new(
                    form_design::advanced::Preview { plan, image },
                )))
            }
            Request::InspectField {
                page,
                widget,
                proposed,
            } => {
                let selection = form_design::inspect(
                    &self.snapshot()?.bytes,
                    &self.pdf.pages().get(page)?,
                    page,
                    widget,
                )?;
                Ok(Event::FieldDesign(selection, proposed))
            }
            Request::ReviewReplacements(options, job) => {
                Ok(Event::Replacements(Box::new(options.plan(self, &job)?)))
            }
            Request::PreviewParagraph(index, change) => {
                self.preview_paragraph(engine, index, change)
            }
            Request::InspectPicture(index, item) => Ok(Event::PictureAccess(
                index,
                item,
                self.inspect_picture(engine, index, item)
                    .err()
                    .map(|e| e.to_string()),
            )),
            Request::PreparePicture(index, item, path) => {
                self.prepare_picture(engine, index, item, path)
            }
            Request::Comments => Ok(Event::Comments(self.comments()?)),
            Request::CommentSummary {
                revision,
                selected,
                path,
            } => self.summary(revision, &selected, path),
            Request::Edit(index, edit) => {
                let refresh = match &edit {
                    Edit::PlaceMark(mark) => Refresh::PlacedMark(
                        index,
                        page_objects::Item {
                            index: self.pdf.pages().get(index)?.objects().len(),
                            bounds: mark.bounds,
                            kind: page_objects::Kind::Image,
                        },
                    ),
                    Edit::Move(to) => Refresh::Navigate(*to),
                    Edit::MovePages(plan) => Refresh::Reordered(plan.focus(index)?),
                    Edit::InsertBlank(_) => Refresh::Navigate(index + 1),
                    Edit::Delete | Edit::Import(_) | Edit::Crop(_) | Edit::Rotate => {
                        Refresh::Layout
                    }
                    Edit::Reply(_) | Edit::Review(..) | Edit::Comment { .. } | Edit::Ink(..) => {
                        Refresh::Annotated(index)
                    }
                    _ => Refresh::Content,
                };
                self.edit(engine, index, edit)?;
                Ok(Event::Updated(self.info(), refresh))
            }
            Request::Undo | Request::Redo => {
                let refresh = self.restore(engine, matches!(request, Request::Undo))?;
                Ok(Event::Updated(self.info(), refresh))
            }
            Request::Save(path) => {
                self.save(&path).map_err(|e| {
                    anyhow::anyhow!("儲存失敗（{e}）。請確認寫入權限或另選資料夾。")
                })?;
                self.draft.stamp = recovery::stamp(&path);
                self.path = Some(path);
                self.saved_revision = Some(self.revision);
                self.privacy.record(self.source.as_deref());
                Ok(Event::Saved(self.info()))
            }
            Request::Extract { first, last, path } => {
                if let Some(source) = &self.path {
                    let target = path.canonicalize().ok();
                    ensure!(
                        target.is_none() || target != source.canonicalize().ok(),
                        "請選擇不同的輸出檔案，避免覆寫原始 PDF"
                    );
                }
                ensure!(
                    path.extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf")),
                    "請使用 .pdf 副檔名"
                );
                ensure!(!path.try_exists()?, "名稱已使用，請選擇新檔名");
                ensure!(
                    first >= 1 && first <= last && last <= self.pdf.pages().len(),
                    "頁面範圍無效"
                );
                let extracted = parts::extract(&self.export_source()?, first - 1, last - 1)?;
                organizer_io::write_piece(
                    engine,
                    &extracted,
                    (last - first + 1) as usize,
                    &crate::job::Job::default(),
                    &path,
                )?;
                Ok(Event::Exported("已擷取頁面", path))
            }
            Request::Split { after, directory } => {
                let count = self.pdf.pages().len();
                ensure!(after > 0 && after < count, "分割位置必須在兩頁之間");
                let source = parts::Split::new(&self.export_source()?)?;
                let job = crate::job::Job::default();
                let output = tempfile::Builder::new()
                    .prefix("RDF-split-")
                    .tempdir_in(directory)?;
                for (name, pages) in [
                    ("part-1.pdf", 0..after as usize),
                    ("part-2.pdf", after as usize..count as usize),
                ] {
                    let part = source.extract(pages.clone())?;
                    organizer_io::write_piece(
                        engine,
                        &part,
                        pages.len(),
                        &job,
                        &output.path().join(name),
                    )?;
                }
                Ok(Event::Exported("已分割 PDF", output.keep()))
            }
            Request::ExportImage { page, path } => {
                let page = self.pdf.pages().get(page)?;
                let bitmap = page.render_with_config(
                    &PdfRenderConfig::new()
                        .set_target_width(2400)
                        .set_maximum_height(4096)
                        .render_annotations(true),
                )?;
                let mut encoded = std::io::Cursor::new(Vec::new());
                bitmap
                    .as_image()?
                    .write_to(&mut encoded, image::ImageFormat::Png)?;
                write_file(&path, &encoded.into_inner())?;
                Ok(Event::Exported("已匯出頁面圖片", path))
            }
            Request::Optimize(_)
            | Request::Organize(_)
            | Request::OfficeExport(_)
            | Request::OfficeImport(_)
            | Request::Compare(_)
            | Request::Checkpoint(_)
            | Request::Recover(..)
            | Request::ListDrafts
            | Request::DiscardDraft(_)
            | Request::Open(_)
            | Request::OpenRecent(_)
            | Request::OpenMatch(..)
            | Request::SearchFiles(..)
            | Request::MoreFiles
            | Request::Unlock(..)
            | Request::Create(_)
            | Request::FromImages(_)
            | Request::Example
            | Request::SelectTab(_)
            | Request::PrepareSearch(_)
            | Request::CloseTab => unreachable!(),
        }
    }

    #[cfg(any(windows, test))]
    fn recognize(
        &mut self,
        engine: &'a Pdfium,
        first: i32,
        last: i32,
        job: &crate::job::Job,
        recognize: impl Fn(&PdfPage<'_>) -> Result<Vec<crate::ocr::Word>>,
    ) -> Result<Vec<i32>> {
        ensure!(
            first >= 0 && first <= last && last < self.pdf.pages().len(),
            "請選擇有效的頁碼"
        );
        let before = self.snapshot()?;
        let mut working = lopdf::Document::load_mem(&before.bytes)?;
        let pages = working.get_pages();
        let mut changed = Vec::new();
        let mut expected = Vec::new();
        for index in first..=last {
            job.start_page(index)?;
            let page = self.pdf.pages().get(index)?;
            if !visible_text(&page)?.trim().is_empty() {
                continue;
            }
            let mut words = recognize(&page)?;
            job.check()?;
            if words.is_empty() {
                continue;
            }
            let id = *pages.get(&(index as u32 + 1)).context("找不到掃描頁")?;
            crate::ocr::insert(&mut working, id, &page, &mut words)?;
            expected.push(
                words
                    .iter()
                    .flat_map(|w| w.text.chars())
                    .filter(|c| !c.is_whitespace())
                    .collect::<String>(),
            );
            changed.push(index);
        }
        ensure!(
            !changed.is_empty(),
            "沒有新增文字。所選頁面已有文字，或未偵測到可辨識的內容。"
        );
        let mut bytes = Vec::new();
        working.save_to(&mut bytes)?;
        ensure!(bytes.len() <= HISTORY_BYTES, "編輯結果超過 128 MiB");
        let bytes = Source::new(bytes);
        let result = bytes.open(engine, None)?;
        for (&index, expected) in changed.iter().zip(expected) {
            job.check()?;
            let text = visible_text(&result.pages().get(index)?)?;
            // Readers may reorder columns or words geometrically. Check that
            // each mapped character survived, including repeated characters.
            let characters = |s: &str| {
                let mut chars: Vec<_> = s.chars().filter(|c| !c.is_whitespace()).collect();
                chars.sort_unstable();
                chars
            };
            ensure!(
                characters(&text) == characters(&expected),
                "無法確認第 {} 頁的文字層，文件未變更",
                index + 1
            );
        }
        job.check()?;
        self.commit(result, bytes, before);
        Ok(changed)
    }

    #[cfg(windows)]
    fn print_title(&self) -> &str {
        self.path
            .as_deref()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .unwrap_or("RDF document")
    }

    fn page_form_field(&self, index: i32, backwards: bool) -> Option<(i32, usize)> {
        let page = self.pdf.pages().get(index).ok()?;
        let mut fields =
            page.annotations()
                .iter()
                .enumerate()
                .filter_map(|(widget, annotation)| {
                    let field = annotation.as_form_field()?;
                    form_value(field).map(|_| (index, widget))
                });
        if backwards {
            fields.last()
        } else {
            fields.next()
        }
    }

    fn snapshot(&self) -> Result<Revision> {
        let bytes = match &self.source {
            Some(bytes) if bytes.len() <= HISTORY_BYTES => bytes.clone(),
            // A first edit on a newly created, decrypted or very large PDF
            // may still require the PDFium-normalized representation.
            _ => Source::new(self.pdf.save_to_bytes().context("無法建立編輯快照")?),
        };
        ensure!(
            bytes.len() <= HISTORY_BYTES,
            "此檔案超過可復原編輯的大小上限（128 MiB）"
        );
        Ok(Revision {
            id: self.revision,
            bytes,
            movement: None,
        })
    }

    fn preview_paragraph(
        &self,
        engine: &Engine,
        index: i32,
        change: placed_text::paragraph::Change,
    ) -> Result<Event> {
        let before = self.snapshot()?;
        let mut working = engine.load_pdf_from_byte_slice(&before.bytes, None)?;
        let layout = change.apply(engine, &mut working, index)?;
        ensure!(layout.bytes.len() <= HISTORY_BYTES, "編輯結果超過 128 MiB");
        let reopened = engine.load_pdf_from_byte_slice(&layout.bytes, None)?;
        let page = reopened.pages().get(index)?;
        change.verify(&self.pdf.pages().get(index)?, &page, &layout.lines)?;
        let count = layout.lines.lines().filter(|s| !s.is_empty()).count();
        let mut bounds = Rect::NOTHING;
        for i in 0..count {
            let item = page.objects().get(change.start + i)?;
            bounds = bounds.union(viewport_bounds(&page, item.bounds()?.to_rect())?);
            bounds = bounds.union(viewport_bounds(&page, change.preview_span(&item)?)?);
        }
        let size = vec2(page.width().value, page.height().value);
        let width = (size.x * 2.5).clamp(640., 2048.) as i32;
        drop(page);
        let image = draw(&reopened, Render { page: index, width })?;
        let pixels = vec2(image.width() as f32, image.height() as f32);
        let padding = vec2(14., 9.) / size;
        let bounds = bounds
            .expand2(padding)
            .intersect(Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)));
        let crop = Rect::from_min_max(
            (bounds.min.to_vec2() * pixels).floor().to_pos2(),
            (bounds.max.to_vec2() * pixels).ceil().min(pixels).to_pos2(),
        );
        ensure!(crop.is_positive(), "無法取得段落預覽");
        Ok(Event::ParagraphPreview(
            image.region(&crop, None),
            layout.lines.lines().count(),
        ))
    }

    fn for_each_selected_page(
        &self,
        span: TextSpan,
        mut visit: impl FnMut(i32, &PageText, crate::page_text::Selection),
    ) -> Result<()> {
        let pages = span.pages();
        ensure!(
            *pages.start() >= 0 && *pages.end() < self.pdf.pages().len(),
            "選取範圍超出文件"
        );
        for index in pages {
            let layer = read_layer(&self.pdf, index, None)?;
            if let Some(range) = span.on_page(index, &layer) {
                visit(index, &layer, range);
            }
        }
        Ok(())
    }

    fn edit(&mut self, engine: &'a Pdfium, index: i32, edit: Edit) -> Result<()> {
        if let Edit::ModifyPicture(draft, crop) = edit {
            return self.modify_picture(engine, index, *draft, crop);
        }
        if let Edit::MovePages(plan) = edit {
            return self.reorder(engine, index, plan);
        }
        if let Edit::ReplaceMatches(plan, job) = edit {
            return plan.apply(self, engine, &job);
        }
        let before = self.snapshot()?;
        if let Edit::Reply(reply) = edit {
            return self.reply(engine, index, reply, before);
        }
        if let Edit::MarkAcross(span, kind, color) = edit {
            let mut ranges = Vec::new();
            self.for_each_selected_page(span, |page, layer, range| {
                if layer.glyphs[range.range()]
                    .iter()
                    .any(|g| g.bounds.is_some() && !g.text.is_whitespace())
                {
                    ranges.push((page, range));
                }
            })?;
            ensure!(!ranges.is_empty(), "請先選取文字");
            let bytes = Source::new(review::add_across_pages(
                &before.bytes,
                &self.pdf,
                &ranges,
                kind,
                color,
            )?);
            ensure!(bytes.len() <= HISTORY_BYTES, "編輯結果超過 128 MiB");
            let reopened = bytes.open(engine, None)?;
            for (page, range) in ranges {
                let count = self.pdf.pages().get(page)?.annotations().len();
                let check = reopened.pages().get(page)?;
                ensure!(
                    check.annotations().len() == count + 1
                        && check.annotations().get(count)?.annotation_type()
                            == Review::Text(kind, range).kind(),
                    "第 {} 頁的標記未通過驗證",
                    page + 1
                );
            }
            self.commit(reopened, bytes, before);
            return Ok(());
        }
        if let Edit::FillForm { widget, value } = edit {
            return self.fill_form(engine, index, widget, value, before);
        }
        if let Edit::ChangeComment { index: mark, .. }
        | Edit::MoveAnnotation { index: mark, .. }
        | Edit::RemoveAnnotation(mark) = &edit
        {
            if matches!(&edit, Edit::RemoveAnnotation(..)) {
                comments::require_removable(&before.bytes, index, *mark)?;
            } else {
                annotation_edit::require_writable(&before.bytes, index, *mark)?;
            }
        }
        let mark_bounds = match &edit {
            Edit::PlaceMark(mark) => Some(mark.bounds),
            _ => None,
        };
        let object_edit = if let Edit::Object(action) = &edit {
            Some(*action)
        } else {
            None
        };
        let replacement = match &edit {
            Edit::ReplaceText { object, text, .. } => Some((Some(*object), text.clone())),
            Edit::Text { text, .. } => Some((None, text.clone())),
            _ => None,
        };
        let new_annotation = match &edit {
            Edit::Review(action, _) => Some(action.kind()),
            Edit::Comment { .. } => Some(PdfPageAnnotationType::Text),
            Edit::Ink(..) => Some(PdfPageAnnotationType::Ink),
            _ => None,
        };
        let mut design = None;
        let mut form_plan = None;
        let mut paragraph = None;
        let bytes = match edit {
            Edit::PlaceMark(mark) => {
                let page = self.pdf.pages().get(index)?;
                mark.validate(vec2(page.width().value, page.height().value))?;
                let (bounds, image) = picture_on_page(&page, mark.bounds, mark.art.image())?;
                pdfium_edit::visual_marks::insert(
                    engine,
                    &before.bytes,
                    index,
                    bounds,
                    image.into_rgba8(),
                    HISTORY_BYTES,
                )?
            }
            Edit::AdvancedForm(plan) => {
                let bytes = plan.apply(
                    &before.bytes,
                    &self.pdf.pages().get(index)?,
                    index,
                    before.id,
                )?;
                form_plan = Some(plan);
                bytes
            }
            Edit::Design(change) => {
                let mut result =
                    change.apply(&before.bytes, &self.pdf.pages().get(index)?, index)?;
                let bytes = std::mem::take(&mut result.bytes);
                design = Some(result);
                bytes
            }
            Edit::Paragraph(change) => {
                let mut working = engine.load_pdf_from_byte_slice(&before.bytes, None)?;
                let result = change.apply(engine, &mut working, index)?;
                paragraph = Some((change, result.lines));
                result.bytes
            }
            Edit::Recolor { index: mark, color } => {
                let page = self.pdf.pages().get(index)?;
                let annotation = page.annotations().get(mark)?;
                ensure!(can_edit_annotation(&annotation), "此標記已鎖定");
                annotation_edit::recolor(&before.bytes, index, mark, color)?
            }
            Edit::Comment {
                position,
                text,
                color,
            } => {
                let page = self.pdf.pages().get(index)?;
                review::add_note(&before.bytes, &page, index, position, &text, color)?
            }
            Edit::Review(action, color) => {
                let page = self.pdf.pages().get(index)?;
                review::add(&before.bytes, &page, index, action, color)?
            }
            Edit::Text {
                position,
                text,
                style,
            } => {
                let page = self.pdf.pages().get(index)?;
                placed_text::insert(&before.bytes, &page, index, position, &text, style)?
            }
            Edit::ReplaceText {
                object,
                original,
                text,
                local_font: true,
            } => {
                let mut working = engine.load_pdf_from_byte_slice(&before.bytes, None)?;
                placed_text::retype(&mut working, index, object, &original, &text)?
            }
            Edit::Move(to) => {
                pdfium_edit::move_pages(engine, &before.bytes, &[index], to, HISTORY_BYTES)?
            }
            Edit::Bookmark(edit) => bookmarks::edit(&before.bytes, index, edit)?,
            Edit::Ink(points, color) => {
                let page = self.pdf.pages().get(index)?;
                let points = points
                    .into_iter()
                    .map(|point| {
                        document_point(&page, point).map(|(x, y)| InkPoint {
                            x: x.value,
                            y: y.value,
                        })
                    })
                    .collect::<Result<Vec<_>>>()?;
                pdfium_edit::add_ink(engine, &before.bytes, index, &points, color, HISTORY_BYTES)?
            }
            Edit::MoveInk { index: mark, delta } => {
                let page = self.pdf.pages().get(index)?;
                let annotation = page.annotations().get(mark)?;
                ensure!(can_edit_annotation(&annotation), "此標記已鎖定");
                let (ax, ay) = document_point(&page, (-delta).max(Vec2::ZERO).to_pos2())?;
                let (bx, by) = document_point(&page, delta.max(Vec2::ZERO).to_pos2())?;
                annotation_edit::edit(
                    &before.bytes,
                    index,
                    mark,
                    Geometry::MoveInk {
                        dx: (bx - ax).value,
                        dy: (by - ay).value,
                    },
                )?
            }
            Edit::ResizeShape {
                index: mark,
                bounds,
            } => {
                let page = self.pdf.pages().get(index)?;
                let annotation = page.annotations().get(mark)?;
                ensure!(can_edit_annotation(&annotation), "此標記已鎖定");
                let bounds = document_rect(&page, bounds)?;
                annotation_edit::edit(&before.bytes, index, mark, Geometry::ResizeShape(bounds))?
            }
            edit => {
                let mut working = engine.load_pdf_from_byte_slice(&before.bytes, None)?;
                apply_edit(engine, &mut working, index, edit, &before.bytes)?;
                working.save_to_bytes().context("無法寫入編輯結果")?
            }
        };
        ensure!(bytes.len() <= HISTORY_BYTES, "編輯結果超過 128 MiB");
        let bytes = Source::new(bytes);
        let reopened = bytes.open(engine, None)?;
        if let Some(kind) = new_annotation {
            let count = self.pdf.pages().get(index)?.annotations().len();
            let page = reopened.pages().get(index)?;
            ensure!(
                page.annotations().len() == count + 1
                    && page.annotations().get(count)?.annotation_type() == kind,
                "重新開啟後無法驗證標記"
            );
        }
        if let Some(bounds) = mark_bounds {
            let count = self.pdf.pages().get(index)?.objects().len();
            let page = reopened.pages().get(index)?;
            let object = page.objects().get(count)?;
            let actual = viewport_bounds(&page, object.bounds()?.to_rect())?;
            ensure!(
                pdfium_edit::visual_marks::tagged(engine, &bytes, index, count + 1, &[count])
                    == [count],
                "無法識別新加入的標記，文件未更改"
            );
            ensure!(
                page.objects().len() == count + 1
                    && page_objects::kind_of(&object, actual) == Some(page_objects::Kind::Image)
                    && (bounds.min - actual.min)
                        .abs()
                        .max((bounds.max - actual.max).abs())
                        .max_elem()
                        < 0.0004,
                "無法確認頁面標記的位置，文件未更改"
            );
        }
        if let Some(action) = object_edit {
            let page = reopened.pages().get(index)?;
            let original = self.pdf.pages().get(index)?;
            action.verify(&original, &page)?;
        }
        if let Some(design) = design {
            design.verify(&self.pdf.pages().get(index)?, &reopened.pages().get(index)?)?;
        }
        if let Some(plan) = form_plan {
            plan.verify(
                &bytes,
                &self.pdf.pages().get(index)?,
                &reopened.pages().get(index)?,
            )?;
        }
        if let Some((change, lines)) = paragraph {
            change.verify(
                &self.pdf.pages().get(index)?,
                &reopened.pages().get(index)?,
                &lines,
            )?;
        }
        if let Some((object, expected)) = replacement {
            let page = reopened.pages().get(index)?;
            placed_text::verify(&page, &expected, object)?;
            let original = self.pdf.pages().get(index)?;
            placed_text::verify_neighbors(&original, &page, object)?;
            if let Some(index) = object {
                placed_text::paragraph::check_space(&original, &page, index, 1, 1)?;
            }
        }
        self.commit(reopened, bytes, before);
        Ok(())
    }

    fn fill_form(
        &mut self,
        engine: &'a Pdfium,
        index: i32,
        widget: usize,
        value: FormValue,
        before: Revision,
    ) -> Result<()> {
        let bytes = {
            let page = self.pdf.pages().get(index)?;
            let annotation = page.annotations().get(widget)?;
            let mut field = annotation
                .as_form_field()
                .and_then(form_value)
                .context("無法修改此表單欄位")?;
            if let Some(text) = custom_choice(&mut field) {
                *text =
                    saved_choice_text(&lopdf::Document::load_mem(&before.bytes)?, index, widget)?;
            }
            let bounds = annotation.bounds()?;
            let x = f64::from((bounds.left().value + bounds.right().value) / 2.0);
            let y = f64::from((bounds.bottom().value + bounds.top().value) / 2.0);
            if field == value {
                return Ok(());
            }
            form_design::advanced::validate_fill(
                annotation.as_form_field().context("無法取得表單欄位")?,
                &value,
            )?;
            let action = match (&field, &value) {
                (FormValue::Text { .. }, FormValue::Text { value, .. }) => {
                    ensure!(!value.contains('\0'), "表單文字含有無效字元");
                    FormAction::Text(value)
                }
                (FormValue::Checkbox(current), FormValue::Checkbox(next)) if current != next => {
                    FormAction::Toggle
                }
                (FormValue::Radio(false), FormValue::Radio(true)) => FormAction::Toggle,
                (FormValue::Choice(current), FormValue::Choice(next)) => {
                    choice_action(current, next)?
                }
                _ => anyhow::bail!("表單欄位已變更，請重新選擇"),
            };
            let (bytes, update_appearance) = pdfium_edit::fill_form(
                engine,
                &before.bytes,
                index,
                i32::try_from(widget)?,
                (x, y),
                action,
                HISTORY_BYTES,
            )?;
            let bytes = if update_appearance {
                form_design::refresh_variable(&bytes, &page, index, widget)?
            } else {
                bytes
            };
            if matches!(&value, FormValue::Text { .. }) {
                form_design::advanced::refresh(bytes, &page, index, widget)?
            } else {
                bytes
            }
        };
        ensure!(bytes.len() <= HISTORY_BYTES, "編輯結果超過 128 MiB");
        let saved_custom = if matches!(
            &value,
            FormValue::Choice(ChoiceField {
                selection: ChoiceSelection::Custom(_),
                ..
            })
        ) {
            Some(saved_choice_text(
                &lopdf::Document::load_mem(&bytes)?,
                index,
                widget,
            )?)
        } else {
            None
        };
        let bytes = Source::new(bytes);
        let reopened = bytes.open(engine, None)?;
        {
            let page = reopened.pages().get(index)?;
            let annotation = page.annotations().get(widget)?;
            let mut actual = annotation.as_form_field().and_then(form_value);
            if let Some(text) = actual.as_mut().and_then(custom_choice)
                && let Some(saved) = saved_custom
            {
                *text = saved;
            }
            ensure!(actual.as_ref() == Some(&value), "PDF 表單無法儲存指定的值");
        }
        self.commit(reopened, bytes, before);
        Ok(())
    }

    fn commit(&mut self, reopened: PdfDocument<'a>, bytes: Source, before: Revision) {
        self.pdf = reopened;
        self.source = Some(bytes);
        self.search_index = Default::default();
        self.revision = self.next_revision;
        self.next_revision += 1;
        self.redo.clear();
        push_history(&mut self.undo, before);
    }

    fn restore(&mut self, engine: &'a Pdfium, undo: bool) -> Result<Refresh> {
        let mut current = self.snapshot()?;
        let (source, destination) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some(previous) = source.last() else {
            return Ok(Refresh::Layout);
        };
        let refresh = if let Some(movement) = &previous.movement {
            Refresh::Reordered(movement.arrival(current.id, previous.id)?)
        } else {
            Refresh::Layout
        };
        let restored = previous.bytes.open(engine, None)?;
        let previous = source.pop().context("無法取回原文件")?;
        self.pdf = restored;
        self.source = Some(previous.bytes);
        self.search_index = Default::default();
        self.revision = previous.id;
        current.movement = previous.movement;
        push_history(destination, current);
        Ok(refresh)
    }

    fn save(&self, path: &Path) -> Result<()> {
        if let Some(original) = &self.original {
            return write_file(path, original);
        }
        if self.access.protected {
            let protection = self
                .protection
                .as_ref()
                .context("無法保留密碼保護，未儲存")?;
            let output = protection.seal(&self.pdf.save_to_bytes()?)?;
            return write_file(path, &output);
        }
        if let Some(bytes) = &self.source {
            return write_file(path, bytes);
        }
        save_pdf(&self.pdf, path)
    }
}

fn save_pdf(pdf: &PdfDocument<'_>, path: &Path) -> Result<()> {
    write_file(path, &pdf.save_to_bytes().context("無法產生 PDF")?)
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    staged_file(path, bytes)?
        .persist(path)
        .map_err(|error| error.error)
        .context("無法取代目的檔案")?;
    Ok(())
}

fn write_new_file(path: &Path, bytes: &[u8]) -> Result<()> {
    staged_file(path, bytes)?
        .persist_noclobber(path)
        .map_err(|error| error.error)
        .context("請為副本選擇新的檔名")?;
    Ok(())
}

fn publish_redaction(
    file: tempfile::NamedTempFile,
    path: &Path,
    job: &crate::job::Job,
) -> Result<()> {
    job.check()?;
    file.persist_noclobber(path)
        .map_err(|error| error.error)
        .context("未能儲存遮蔽副本，請選擇新檔名")?;
    Ok(())
}

fn staged_file(path: &Path, bytes: &[u8]) -> Result<tempfile::NamedTempFile> {
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(folder).context("無法建立暫存檔")?;
    file.write_all(bytes).context("無法寫入檔案")?;
    file.as_file().sync_all().context("無法同步檔案")?;
    Ok(file)
}

const HISTORY_BYTES: usize = 128 * 1024 * 1024;

fn push_history(history: &mut Vec<Revision>, revision: Revision) {
    history.push(revision);
    while history.len() > 16
        || history
            .iter()
            .map(|item| item.bytes.len() + item.movement.as_ref().map_or(0, |m| m.bytes()))
            .sum::<usize>()
            > HISTORY_BYTES
    {
        history.remove(0);
    }
}

fn can_edit_annotation(annotation: &PdfPageAnnotation<'_>) -> bool {
    !annotation.is_locked() && !annotation.is_read_only() && annotation.is_editable()
}

fn picture_on_page(
    page: &PdfPage<'_>,
    area: Rect,
    image: image::DynamicImage,
) -> Result<(PdfRect, image::DynamicImage)> {
    let bounds = document_rect(page, area)?;
    Ok((bounds, orient_picture(page.rotation()?, image)))
}

fn orient_picture(
    rotation: PdfPageRenderRotation,
    image: image::DynamicImage,
) -> image::DynamicImage {
    match rotation {
        PdfPageRenderRotation::None => image,
        PdfPageRenderRotation::Degrees90 => image.rotate270(),
        PdfPageRenderRotation::Degrees180 => image.rotate180(),
        PdfPageRenderRotation::Degrees270 => image.rotate90(),
    }
}

fn apply_edit(
    engine: &Pdfium,
    pdf: &mut PdfDocument<'_>,
    index: i32,
    edit: Edit,
    source: &[u8],
) -> Result<()> {
    match edit {
        Edit::Move(_)
        | Edit::ModifyPicture(..)
        | Edit::MovePages(_)
        | Edit::PlaceMark(_)
        | Edit::Ink(..)
        | Edit::Comment { .. }
        | Edit::Recolor { .. }
        | Edit::Reply(_)
        | Edit::Bookmark(_)
        | Edit::FillForm { .. }
        | Edit::MarkAcross(..)
        | Edit::Review(..)
        | Edit::MoveInk { .. }
        | Edit::ResizeShape { .. } => {
            unreachable!("native edits operate on the preserved document snapshot")
        }
        Edit::Rotate => {
            use PdfPageRenderRotation::*;
            let mut page = pdf.pages().get(index)?;
            page.set_rotation(match page.rotation()? {
                None => Degrees90,
                Degrees90 => Degrees180,
                Degrees180 => Degrees270,
                Degrees270 => None,
            });
        }
        Edit::Delete => {
            ensure!(pdf.pages().len() > 1, "文件必須保留至少一頁");
            pdf.pages().get(index)?.delete()?;
        }
        Edit::InsertBlank(paper) => paper.insert(pdf, index + 1)?,
        Edit::Import(path) => {
            let source = engine
                .load_pdf_from_file(&path, None)
                .context("無法開啟要合併的 PDF")?;
            ensure!(
                matches!(
                    source.permissions().security_handler_revision(),
                    Ok(PdfSecurityHandlerRevision::Unprotected)
                ),
                "不支援合併受密碼保護的 PDF"
            );
            let pages = source.pages().len();
            ensure!(pages > 0, "要合併的 PDF 沒有頁面");
            let expected = pdf.pages().len() + pages;
            pdf.pages_mut()
                .copy_pages_from_document(&source, &format!("1-{pages}"), index + 1)?;
            ensure!(pdf.pages().len() == expected, "合併的頁數不符");
        }
        Edit::Crop(bounds) => {
            let mut page = pdf.pages().get(index)?;
            let crop = document_rect(&page, bounds)?;
            ensure!(
                crop.width().value > 5.0 && crop.height().value > 5.0,
                "裁切範圍太小"
            );
            page.boundaries_mut().set_crop(crop)?;
        }
        Edit::ChangeComment {
            index: annotation_index,
            text,
        } => {
            let page = pdf.pages().get(index)?;
            let mut annotation = page.annotations().get(annotation_index)?;
            ensure!(can_edit_annotation(&annotation), "此標記已鎖定");
            ensure!(
                annotation.annotation_type() == PdfPageAnnotationType::Text,
                "此物件不是註解"
            );
            annotation.set_contents(&text)?;
        }
        Edit::MoveAnnotation {
            index: annotation_index,
            position,
        } => {
            let page = pdf.pages().get(index)?;
            let mut annotation = page.annotations().get(annotation_index)?;
            ensure!(can_edit_annotation(&annotation), "此標記已鎖定");
            ensure!(
                matches!(
                    annotation.annotation_type(),
                    PdfPageAnnotationType::Text
                        | PdfPageAnnotationType::Square
                        | PdfPageAnnotationType::Circle
                ),
                "此類標記暫不支援移動"
            );
            let (x, y) = document_point(&page, pos2(position.x, position.y))?;
            let bounds = annotation.bounds()?;
            annotation.set_position(x - bounds.width() / 2.0, y - bounds.height() / 2.0)?;
        }
        Edit::RemoveAnnotation(annotation_index) => {
            let mut page = pdf.pages().get(index)?;
            let annotations = page.annotations_mut();
            let annotation = annotations.get(annotation_index)?;
            ensure!(can_edit_annotation(&annotation), "此標記已鎖定");
            ensure!(
                matches!(
                    annotation.annotation_type(),
                    PdfPageAnnotationType::Text
                        | PdfPageAnnotationType::Square
                        | PdfPageAnnotationType::Circle
                        | PdfPageAnnotationType::Highlight
                        | PdfPageAnnotationType::Underline
                        | PdfPageAnnotationType::Strikeout
                        | PdfPageAnnotationType::Ink
                ),
                "此類標記暫不支援刪除"
            );
            annotations.delete_annotation(annotation)?;
        }
        Edit::Object(action) => {
            let mut page = pdf.pages().get(index)?;
            let count = page.objects().len();
            let i = action.item.index;
            action.apply(&mut page, || {
                pdfium_edit::visual_marks::tagged(engine, source, index, count, &[i]) == [i]
            })?;
        }
        Edit::Image { position, path } => {
            let image = image::open(&path).context("無法讀取圖片")?;
            let mut page = pdf.pages().get(index)?;
            let image_size = vec2(image.width() as f32, image.height() as f32);
            let page_size = vec2(page.width().value, page.height().value);
            let space = (Vec2::splat(1.0) - vec2(position.x, position.y)) * page_size;
            let width = space
                .x
                .min(200.0)
                .min(space.y * image_size.x / image_size.y);
            ensure!(width > 5.0, "請選擇遠離頁面邊緣的位置");
            let display = vec2(width, width * image_size.y / image_size.x) / page_size;
            let from = pos2(position.x, position.y);
            let (bounds, image) =
                picture_on_page(&page, Rect::from_min_size(from, display), image)?;
            page.objects_mut().create_image_object(
                bounds.left(),
                bounds.bottom(),
                &image,
                Some(bounds.width()),
                Some(bounds.height()),
            )?;
        }
        Edit::Text { .. }
        | Edit::Design(_)
        | Edit::AdvancedForm(_)
        | Edit::ReplaceMatches(..)
        | Edit::Paragraph(_)
        | Edit::ReplaceText {
            local_font: true, ..
        } => unreachable!("font replacement uses the original snapshot"),
        Edit::ReplaceText {
            object,
            original,
            text,
            local_font: false,
        } => {
            ensure!(!text.trim().is_empty(), "請輸入替換文字");
            let mut page = pdf.pages().get(index)?;
            let mut object = page.objects().get(object)?;
            let text_object = object
                .as_text_object_mut()
                .context("此物件不是可編輯的文字")?;
            ensure!(
                page.text()?.for_object(text_object) == original,
                "原文已變更，請重新選取"
            );
            text_object.set_text(text).context("無法用原字型替換文字")?;
            drop(object);
            page.regenerate_content()?;
        }
    }
    Ok(())
}

fn image_document<'a>(engine: &'a Pdfium, paths: &[PathBuf]) -> Result<PdfDocument<'a>> {
    ensure!(!paths.is_empty(), "請選擇圖片");
    let mut document = engine.create_new_pdf()?;
    for path in paths {
        let image =
            image::open(path).with_context(|| format!("無法讀取圖片（{}）", path.display()))?;
        let mut page = document
            .pages_mut()
            .create_page_at_end(PdfPagePaperSize::a4())?;
        let (width, height) = (page.width().value, page.height().value);
        let pixels = vec2(image.width() as f32, image.height() as f32);
        let size = pixels * ((width - 48.0) / pixels.x).min((height - 48.0) / pixels.y);
        page.objects_mut().create_image_object(
            PdfPoints::new((width - size.x) / 2.0),
            PdfPoints::new((height - size.y) / 2.0),
            &image,
            Some(PdfPoints::new(size.x)),
            Some(PdfPoints::new(size.y)),
        )?;
    }
    Ok(document)
}

const PAGE_GRID: i32 = 10_000;

fn page_grid() -> PdfRenderConfig {
    PdfRenderConfig::new().set_target_size(PAGE_GRID, PAGE_GRID)
}

pub(crate) fn document_rect(page: &PdfPage<'_>, rect: Rect) -> Result<PdfRect> {
    let (x1, y1) = document_point(page, rect.min)?;
    let (x2, y2) = document_point(page, rect.max)?;
    Ok(PdfRect::new(y1.min(y2), x1.min(x2), y1.max(y2), x1.max(x2)))
}

pub(crate) fn document_point(page: &PdfPage<'_>, point: Pos2) -> Result<(PdfPoints, PdfPoints)> {
    Ok(page.pixels_to_points(
        (point.x.clamp(0.0, 1.0) * PAGE_GRID as f32).round() as i32,
        (point.y.clamp(0.0, 1.0) * PAGE_GRID as f32).round() as i32,
        &page_grid(),
    )?)
}

pub(crate) fn viewport_bounds(page: &PdfPage<'_>, rect: PdfRect) -> Result<Rect> {
    let grid = page_grid();
    let normalized = |x, y| -> Result<Pos2> {
        let (x, y) = page.points_to_pixels(x, y, &grid)?;
        Ok(pos2(
            x as f32 / PAGE_GRID as f32,
            y as f32 / PAGE_GRID as f32,
        ))
    };
    Ok(Rect::from_two_pos(
        normalized(rect.left(), rect.bottom())?,
        normalized(rect.right(), rect.top())?,
    ))
}

// The page-to-screen transform is affine. Sample PDFium's actual grid
// (including crop, media box offset and rotation) once per text layer instead
// of asking the renderer to recompute its settings for every glyph corner.
struct GlyphTransform {
    origin: Pos2,
    right: Vec2,
    down: Vec2,
}

impl GlyphTransform {
    fn from_page(page: &PdfPage<'_>) -> Option<Self> {
        let corner = |point| {
            let (x, y) = document_point(page, point).ok()?;
            Some(pos2(x.value, y.value))
        };
        let origin = corner(Pos2::ZERO)?;
        let x = corner(pos2(1., 0.))? - origin;
        let y = corner(pos2(0., 1.))? - origin;
        let det = x.x * y.y - x.y * y.x;
        if !det.is_finite() || det.abs() < f32::EPSILON {
            return None;
        }
        Some(Self {
            origin,
            right: vec2(y.y, -y.x) / det,
            down: vec2(-x.y, x.x) / det,
        })
    }

    fn point(&self, point: Pos2) -> Pos2 {
        let delta = point - self.origin;
        let quantize = |v: f32| (v * PAGE_GRID as f32).round() / PAGE_GRID as f32;
        pos2(
            quantize(delta.dot(self.right)),
            quantize(delta.dot(self.down)),
        )
    }

    fn bounds(&self, rect: PdfRect) -> Rect {
        let normalize = |x: PdfPoints, y: PdfPoints| self.point(pos2(x.value, y.value));
        Rect::from_two_pos(
            normalize(rect.left(), rect.bottom()),
            normalize(rect.right(), rect.top()),
        )
    }
}

#[cfg(test)]
fn text_layer(pdf: &PdfDocument<'_>, index: i32) -> Result<PageText> {
    read_layer(pdf, index, None)
}

fn read_layer(
    pdf: &PdfDocument<'_>,
    index: i32,
    source: Option<(&Pdfium, &[u8])>,
) -> Result<PageText> {
    let page = pdf.pages().get(index)?;
    let size = vec2(page.width().value, page.height().value);
    let text = page.text()?;
    let grid = page_grid();
    let normalized = |x, y| -> Option<Pos2> {
        let (x, y) = page.points_to_pixels(x, y, &grid).ok()?;
        Some(pos2(
            x as f32 / PAGE_GRID as f32,
            y as f32 / PAGE_GRID as f32,
        ))
    };
    let clip = |rect: Rect| {
        (rect.is_positive() && rect.intersects(Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))))
            .then_some(rect)
    };
    let bounds = |pdf: PdfRect| clip(viewport_bounds(&page, pdf).ok()?);
    let transform = GlyphTransform::from_page(&page);
    let glyph_bounds = |rect| match &transform {
        Some(grid) => Some(grid.bounds(rect)),
        None => viewport_bounds(&page, rect).ok(),
    };
    let mut tilted_scan = false;
    let mut objects = Vec::new();
    let mut pictures = Vec::new();
    let mut invisible = Vec::new();
    let runs = page
        .objects()
        .iter()
        .enumerate()
        .filter_map(|(object, item)| {
            if item.as_text_object().is_none() && item.as_image_object().is_none() {
                return None;
            }
            let raw = item.bounds().ok()?.to_rect();
            let bounds = bounds(raw)?;
            // Cropped scans can extend past the page. They can still be
            // recognized even when moving the underlying image is unsafe.
            if item.as_image_object().is_some() && item.is_active().unwrap_or(false) {
                let visible = bounds.intersect(Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)));
                if visible.is_positive() {
                    pictures.push(crate::page_text::Picture {
                        index: object,
                        bounds: visible,
                    });
                }
            }
            let kind = page_objects::kind_of(&item, bounds);
            if let Some(kind) = kind {
                objects.push(page_objects::Item {
                    index: object,
                    bounds,
                    kind,
                });
            }
            let text_object = item.as_text_object()?;
            let mode = text_object.render_mode();
            if mode == PdfPageTextRenderMode::Invisible {
                if !tilted_scan {
                    tilted_scan = text_object
                        .matrix()
                        .is_ok_and(|m| m.a() != 0.0 && m.b() != 0.0);
                }
                invisible.push(bounds);
                return None;
            }
            let value = text.for_object(text_object);
            if value.trim().is_empty() {
                return None;
            }
            let layout = if kind == Some(page_objects::Kind::Text)
                && mode == PdfPageTextRenderMode::FilledUnstroked
            {
                placed_text::paragraph::Line::from_unclipped(text_object, raw)
            } else {
                placed_text::paragraph::Line::read(&item)
            };
            Some(TextRun {
                layout,
                object,
                text: value,
                bounds,
            })
        })
        .collect();
    // Only tilted scans need extra geometry. Avoid both per-character
    // matrix calls and extra allocations for ordinary page text.
    let mut tilted = Vec::new();
    let mut glyphs = Vec::new();
    for (ch, glyph) in characters(&page, &text.chars()) {
        let raw = (!ch.is_control())
            .then(|| glyph.loose_bounds().ok())
            .flatten();
        let rect = raw.and_then(glyph_bounds);
        // Only a valid, fully off-page box proves cropping. Keep unboxed and
        // zero-width characters (ligatures, combining marks and separators)
        // in the shared selection, reading and speech sequence.
        if rect.is_some_and(|r| r.is_finite() && r.is_positive() && clip(r).is_none()) {
            continue;
        }
        let rect = rect.and_then(clip);
        if tilted_scan
            && rect.is_some()
            && let (Some(bounds), Some(map)) = (raw, &transform)
            && glyph.render_mode().ok() == Some(PdfPageTextRenderMode::Invisible)
            && let Ok(matrix) = glyph.matrix()
            && let Some(quad) = review::tilted_quad(bounds, matrix)
        {
            tilted.push((glyphs.len(), quad.map(|p| map.point(p))));
        }
        glyphs.push(Glyph {
            text: ch,
            bounds: rect,
        });
    }
    // Mirrors the worker guard. Moving only the scan would leave the
    // invisible text at its old position and break selection and search.
    if !invisible.is_empty() {
        let overlaps = objects
            .iter()
            .filter(|item| {
                item.kind == page_objects::Kind::Image
                    && invisible.iter().any(|b| b.intersects(item.bounds))
            })
            .map(|item| item.index)
            .collect::<Vec<_>>();
        if !overlaps.is_empty() {
            let marks = source
                .map(|(engine, data)| {
                    pdfium_edit::visual_marks::tagged(
                        engine,
                        data,
                        index,
                        page.objects().len(),
                        &overlaps,
                    )
                })
                .unwrap_or_default();
            objects.retain(|item| {
                overlaps.binary_search(&item.index).is_err()
                    || marks.binary_search(&item.index).is_ok()
            });
        }
    }
    let mut links = Vec::new();
    let mut annotations: Vec<_> = page
        .annotations()
        .iter()
        .enumerate()
        .filter_map(|(index, annotation)| {
            if annotation.is_hidden() || annotation.is_printable_but_not_viewable() {
                return None;
            }
            if let Some(link) = annotation.as_link_annotation() {
                let rect = bounds(annotation.bounds().ok()?)?;
                let quads = if annotation.has_attachment_points() {
                    annotation
                        .attachment_points()
                        .iter()
                        .filter_map(|q| bounds(q.to_rect()))
                        .collect()
                } else {
                    Vec::new()
                };
                links.push(links::Link {
                    bounds: rect,
                    quads,
                    target: links::target(pdf, link.link().ok()?),
                });
                return None;
            }
            let kind = annotation.annotation_type();
            if !matches!(
                kind,
                PdfPageAnnotationType::Text
                    | PdfPageAnnotationType::Square
                    | PdfPageAnnotationType::Circle
                    | PdfPageAnnotationType::Highlight
                    | PdfPageAnnotationType::Underline
                    | PdfPageAnnotationType::Strikeout
                    | PdfPageAnnotationType::Ink
            ) {
                return None;
            }
            let editable = can_edit_annotation(&annotation);
            Some(AnnotationMark {
                index,
                color: None,
                highlight: kind == PdfPageAnnotationType::Highlight,
                bounds: bounds(annotation.bounds().ok()?)?,
                quads: if annotation.has_attachment_points() {
                    annotation
                        .attachment_points()
                        .iter()
                        .filter_map(|points| bounds(points.to_rect()))
                        .collect()
                } else {
                    Vec::new()
                },
                note: (kind == PdfPageAnnotationType::Text)
                    .then(|| annotation.contents().unwrap_or_default()),
                editable,
                movable: editable
                    && matches!(
                        kind,
                        PdfPageAnnotationType::Text
                            | PdfPageAnnotationType::Square
                            | PdfPageAnnotationType::Circle
                    ),
                geometry: if editable {
                    match kind {
                        PdfPageAnnotationType::Ink => Some(AnnotationGeometry::Ink(Vec::new())),
                        PdfPageAnnotationType::Square => Some(AnnotationGeometry::Rectangle),
                        PdfPageAnnotationType::Circle => Some(AnnotationGeometry::Ellipse),
                        _ => None,
                    }
                } else {
                    None
                },
            })
        })
        .collect();
    let mut fields: Vec<_> = page
        .annotations()
        .iter()
        .enumerate()
        .filter_map(|(index, annotation)| {
            let field = annotation.as_form_field()?;
            Some(FormField {
                index,
                required: field.is_required(),
                description: annotation.contents().unwrap_or_default(),
                name: field.name().unwrap_or_default(),
                bounds: bounds(annotation.bounds().ok()?)?,
                value: form_value(field)?,
            })
        })
        .collect();
    let has_custom = fields
        .iter_mut()
        .any(|field| custom_choice(&mut field.value).is_some());
    let inspect_marks = annotations.iter().any(|mark| mark.editable);
    let has_ink = annotations
        .iter()
        .any(|mark| matches!(mark.geometry, Some(AnnotationGeometry::Ink(_))));
    if inspect_marks
        && !has_custom
        && !has_ink
        && let Some((engine, bytes)) = source
        && let Some(styles) =
            pdfium_edit::annotation_styles(engine, bytes, index, page.annotations().len())
    {
        for mark in &mut annotations {
            let style = styles.get(mark.index);
            mark.color = style.and_then(|s| s.color);
            if !style.is_some_and(|s| annotation_edit::writable_flags(i64::from(s.flags))) {
                mark.editable = false;
                mark.movable = false;
                mark.geometry = None;
            }
        }
    } else if has_custom || inspect_marks {
        // Inherited form values and ink paths need the raw dictionaries.
        // If raw import fails use PDFium's normalized view as before.
        let serialized: Result<lopdf::Document> =
            match source.and_then(|(_, bytes)| lopdf::Document::load_mem(bytes).ok()) {
                Some(document) => Ok(document),
                None => pdf
                    .save_to_bytes()
                    .map_err(anyhow::Error::from)
                    .and_then(|bytes| Ok(lopdf::Document::load_mem(&bytes)?)),
            };
        if has_custom && let Err(error) = serialized.as_ref() {
            anyhow::bail!("無法讀取表單欄位：{error}");
        }
        for mark in &mut annotations {
            let inspected = serialized.as_ref().ok().and_then(|pdf| {
                let dict = annotation_edit::annotation(pdf, index, mark.index).ok()?;
                annotation_edit::writable(pdf, dict).then_some((pdf, dict))
            });
            let Some((pdf, dict)) = inspected else {
                mark.editable = false;
                mark.movable = false;
                mark.geometry = None;
                continue;
            };
            mark.color = annotation_edit::color(pdf, dict);
            if let Some(AnnotationGeometry::Ink(strokes)) = &mut mark.geometry
                && let Ok(paths) = annotation_edit::ink_strokes(pdf, dict)
            {
                *strokes = paths
                    .into_iter()
                    .map(|path| {
                        path.into_iter()
                            .filter_map(|[x, y]| normalized(PdfPoints::new(x), PdfPoints::new(y)))
                            .collect()
                    })
                    .filter(|path: &Vec<_>| !path.is_empty())
                    .collect();
            }
        }
        if let Ok(serialized) = serialized {
            for field in &mut fields {
                if let Some(text) = custom_choice(&mut field.value) {
                    *text = saved_choice_text(&serialized, index, field.index)?;
                }
            }
        }
    }
    Ok(PageText {
        links,
        pictures,
        size,
        glyphs,
        tilted,
        runs,
        objects,
        annotations,
        fields,
    })
}

pub(crate) fn form_value(field: &PdfFormField<'_>) -> Option<FormValue> {
    if field.is_read_only() {
        return None;
    }
    if let Some(field) = field
        .as_text_field()
        .filter(|field| !field.is_password() && !field.is_file_select() && !field.is_rich_text())
    {
        Some(FormValue::Text {
            // PDF writers store line endings as CR, LF or CRLF. The editor uses LF.
            value: form_design::line_breaks(&field.value().unwrap_or_default()),
            multiline: field.is_multiline(),
        })
    } else if let Some(field) = field.as_checkbox_field() {
        Some(FormValue::Checkbox(field.is_checked().ok()?))
    } else if let Some(field) = field.as_radio_button_field() {
        // pdfium-render falls back to comparing /V with /AS. An empty
        // group has /Off for both, which does not select every button.
        let chosen = field
            .group_value()
            .is_some_and(|s| !s.is_empty() && s != "Off");
        Some(FormValue::Radio(chosen && field.is_checked().ok()?))
    } else {
        let (kind, options) = if let Some(combo) = field.as_combo_box_field() {
            let kind = if combo.has_editable_text_box() {
                ChoiceKind::EditableDropdown
            } else {
                ChoiceKind::Dropdown
            };
            (kind, combo.options())
        } else {
            let list = field.as_list_box_field()?;
            let kind = if list.is_multiselect() {
                ChoiceKind::MultiList
            } else {
                ChoiceKind::List
            };
            (kind, list.options())
        };
        let mut selected = Vec::new();
        let mut labels = Vec::new();
        for index in options.as_range() {
            let option = options.get(index).ok()?;
            if option.is_set() {
                selected.push(index);
            }
            labels.push(option.label().cloned().unwrap_or_default());
        }
        let selection = if kind == ChoiceKind::EditableDropdown && selected.is_empty() {
            ChoiceSelection::Custom(String::new())
        } else {
            ChoiceSelection::Options(selected)
        };
        Some(FormValue::Choice(ChoiceField {
            kind,
            labels,
            selection,
        }))
    }
}

fn custom_choice(value: &mut FormValue) -> Option<&mut String> {
    match value {
        FormValue::Choice(ChoiceField {
            selection: ChoiceSelection::Custom(text),
            ..
        }) => Some(text),
        _ => None,
    }
}

fn saved_choice_text(pdf: &lopdf::Document, page: i32, widget: usize) -> Result<String> {
    let mut node = annotation_edit::annotation(pdf, page, widget)?;
    let mut visited = std::collections::HashSet::new();
    loop {
        if node.has(b"V") {
            let value = node.get_deref(b"V", pdf)?;
            return if matches!(value, lopdf::Object::Null) {
                Ok(String::new())
            } else {
                Ok(lopdf::decode_text_string(value)?)
            };
        }
        let Ok(parent) = node.get(b"Parent") else {
            return Ok(String::new());
        };
        let (id, parent) = pdf.dereference(parent)?;
        ensure!(
            id.is_none_or(|id| visited.insert(id)),
            "表單欄位的上層項目有循環"
        );
        node = parent.as_dict()?;
    }
}

fn choice_action<'a>(current: &ChoiceField, next: &'a ChoiceField) -> Result<FormAction<'a>> {
    ensure!(
        current.kind == next.kind && current.labels == next.labels,
        "表單選項已變更，請重新選擇"
    );
    let selected = match &next.selection {
        ChoiceSelection::Options(selected) => selected,
        ChoiceSelection::Custom(text) => {
            ensure!(
                next.kind == ChoiceKind::EditableDropdown && !text.contains('\0'),
                "無法輸入自訂選項"
            );
            return Ok(FormAction::EditableChoice(text));
        }
    };
    let dropdown = matches!(
        next.kind,
        ChoiceKind::Dropdown | ChoiceKind::EditableDropdown
    );
    ensure!(
        selected.iter().all(|&index| index < next.labels.len())
            && selected.windows(2).all(|pair| pair[0] < pair[1])
            && (next.kind == ChoiceKind::MultiList || selected.len() <= 1)
            && (!dropdown || selected.len() == 1),
        "選項超出欄位允許的範圍"
    );
    let old = match &current.selection {
        ChoiceSelection::Options(indices) => indices.as_slice(),
        ChoiceSelection::Custom(_) => &[],
    };
    let mut changes = Vec::new();
    if !dropdown {
        for &index in old.iter().filter(|index| !selected.contains(index)) {
            changes.push((i32::try_from(index)?, false));
        }
    }
    for &index in selected.iter().filter(|index| !old.contains(index)) {
        changes.push((i32::try_from(index)?, true));
    }
    Ok(FormAction::Options(changes))
}

// PDFium writes directly to the buffer uploaded by egui. Retain the
// renderer's width scaling and 4096 px cap, including the rounded height.
fn draw(pdf: &PdfDocument<'_>, key: Render) -> Result<ColorImage> {
    let page = pdf.pages().get(key.page)?;
    render_page(&page, key.width)
}

fn render_page(page: &PdfPage<'_>, target_width: i32) -> Result<ColorImage> {
    use eframe::egui::Color32;
    let size = vec2(page.width().value, page.height().value);
    ensure!(
        size.is_finite() && size.min_elem() > 0.0 && (1..=4096).contains(&target_width),
        "無法讀取頁面尺寸"
    );
    let mut scale = target_width as f32 / size.x;
    if size.y * scale > 4096.0 {
        scale = 4096.0 / size.y;
    }
    let width = (size.x * scale).round() as i32;
    let height = (size.y * scale).round() as i32;
    ensure!(
        (1..=4096).contains(&width) && (1..=4096).contains(&height),
        "無效的頁面尺寸"
    );
    let mut image = ColorImage::filled([width as usize, height as usize], Color32::WHITE);
    {
        // from_bytes checks the stride and keeps the buffer borrowed through rendering.
        let mut bitmap =
            PdfBitmap::from_bytes(width, height, PdfBitmapFormat::BGRA, image.as_raw_mut())?;
        page.render_into_bitmap_with_config(
            &mut bitmap,
            &PdfRenderConfig::new()
                .set_target_width(target_width)
                .set_maximum_height(4096)
                .set_format(PdfBitmapFormat::BGRA)
                .set_reverse_byte_order(true)
                .clear_before_rendering(false)
                .render_annotations(true),
        )?;
    }
    // Pages have an opaque white backdrop. Preserve the old conversion for
    // any non-opaque pixel a form renderer or annotation might supply.
    for pixel in &mut image.pixels {
        if pixel.a() != 255 {
            let [r, g, b, a] = pixel.to_array();
            *pixel = Color32::from_rgba_unmultiplied(r, g, b, a);
        }
    }
    Ok(image)
}

#[cfg(test)]
fn draw_reference(pdf: &PdfDocument<'_>, key: Render) -> Result<ColorImage> {
    let page = pdf.pages().get(key.page)?;
    let bitmap = page.render_with_config(
        &PdfRenderConfig::new()
            .set_target_width(key.width)
            .set_maximum_height(4096)
            .render_annotations(true),
    )?;
    let rgba = bitmap.as_image()?.into_rgba8();
    Ok(ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    ))
}

// PDFium's all() uses a zero-origin, display-sized rectangle in unrotated
// coordinates. Use the actual visible crop for both searching and copying.
fn visible_text(page: &PdfPage<'_>) -> Result<String> {
    let bounds = document_rect(page, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)))?;
    Ok(page.text()?.inside_rect(bounds))
}

#[cfg(test)]
fn search(pdf: &PdfDocument<'_>, query: &str) -> Vec<Match> {
    search_index::Index::default().search(pdf, query)
}

fn example(engine: &Pdfium) -> Result<PdfDocument<'_>> {
    let mut pdf = engine.create_new_pdf()?;
    let regular = pdf.fonts_mut().helvetica();
    let bold = pdf.fonts_mut().helvetica_bold();
    for (title, sections) in [
        (
            "A practical guide to paper",
            [
                (
                    "01   Choose a paper size",
                    "A4 measures 210 by 297 millimetres and suits most office documents.",
                ),
                (
                    "02   Account for binding",
                    "Leave extra room on the inside edge for the part hidden by the binding.",
                ),
                (
                    "03   Print a proof",
                    "Check one copy at actual size before printing the full set.",
                ),
            ],
        ),
        (
            "Prepare a document for print",
            [
                (
                    "01   Check orientation",
                    "Rotate landscape pages so they read in the correct direction.",
                ),
                (
                    "02   Inspect fine detail",
                    "Zoom in to check small type and thin rules.",
                ),
                (
                    "03   Share a review copy",
                    "Save a separate copy for annotations and review.",
                ),
            ],
        ),
        (
            "Review a PDF on screen",
            [
                (
                    "01   Navigate the document",
                    "Use page thumbnails to move between sections.",
                ),
                (
                    "02   Find a topic",
                    "Search for a word or phrase across the document.",
                ),
                (
                    "03   Add a note",
                    "Place text in the margin so it does not obscure the original.",
                ),
            ],
        ),
    ] {
        let page_index = pdf.pages().len();
        let mut page = pdf.pages_mut().create_page_at_end(PdfPagePaperSize::a4())?;
        let mut line = |y, text: &str, pt, font, rgb: [u8; 3]| -> Result<()> {
            let mut object = page.objects_mut().create_text_object(
                PdfPoints::new(52.0),
                PdfPoints::new(y),
                text,
                font,
                PdfPoints::new(pt),
            )?;
            object.set_fill_color(PdfColor::new(rgb[0], rgb[1], rgb[2], 255))?;
            Ok(())
        };
        line(775.0, "RDF  /  SAMPLE DOCUMENT", 10.0, bold, [0, 47, 167])?;
        line(722.0, title, 35.0, bold, [19, 27, 44])?;
        for (index, (heading, body)) in sections.iter().enumerate() {
            let y = 636.0 - index as f32 * 103.0;
            line(y, heading, 18.0, bold, [19, 27, 44])?;
            line(y - 29.0, body, 12.0, regular, [61, 70, 89])?;
        }
        line(
            49.0,
            &format!("Sample document  /  {}", page_index + 1),
            10.0,
            regular,
            [61, 70, 89],
        )?;
    }
    Ok(pdf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verify_annotation_geometry(engine: &Engine) -> Result<()> {
        let fixture = include_bytes!("../tests/fixtures/phase3-annotations.pdf");
        let directory = tempfile::tempdir()?;
        let key = Render {
            page: 0,
            width: 550,
        };
        let near = |a: Pos2, b: Pos2| assert!(a.distance(b) < 0.001, "{a:?} vs {b:?}");
        for rotated in [false, true] {
            let mut document = Document::new(engine.load_pdf_from_byte_slice(fixture, None)?, None);
            if rotated {
                document.edit(
                    engine,
                    0,
                    Edit::Crop(Rect::from_min_max(pos2(0.05, 0.06), pos2(0.96, 0.94))),
                )?;
                document.edit(engine, 0, Edit::Rotate)?;
            }
            let before = text_layer(&document.pdf, 0)?;
            let before_render = draw(&document.pdf, key)?.pixels;
            let delta = vec2(0.18, 0.09);
            document.edit(engine, 0, Edit::MoveInk { index: 2, delta })?;
            let moved_render = draw(&document.pdf, key)?.pixels;
            assert_ne!(moved_render, before_render);

            for index in [0, 1] {
                let bounds = before.annotations[index].bounds;
                let target = Rect::from_min_max(bounds.min, bounds.max + vec2(0.06, 0.05));
                document.edit(
                    engine,
                    0,
                    Edit::ResizeShape {
                        index,
                        bounds: target,
                    },
                )?;
                let resized = text_layer(&document.pdf, 0)?.annotations[index].bounds;
                near(resized.min, target.min);
                near(resized.max, target.max);
            }
            let final_render = draw(&document.pdf, key)?.pixels;
            assert_ne!(final_render, moved_render);
            document.restore(engine, true)?;
            assert_ne!(draw(&document.pdf, key)?.pixels, final_render);
            document.restore(engine, true)?;
            assert_eq!(draw(&document.pdf, key)?.pixels, moved_render);
            document.restore(engine, true)?;
            assert_eq!(draw(&document.pdf, key)?.pixels, before_render);
            for _ in 0..3 {
                document.restore(engine, false)?;
            }
            let path = directory.path().join("resized.pdf");
            document.save(&path)?;
            let reopened = open(engine, path)?;
            assert_eq!(draw(&reopened.pdf, key)?.pixels, final_render);
            let actual = text_layer(&reopened.pdf, 0)?;
            near(
                actual.annotations[2].bounds.min,
                before.annotations[2].bounds.min + delta,
            );
            near(
                actual.annotations[2].bounds.max,
                before.annotations[2].bounds.max + delta,
            );
            let (Some(AnnotationGeometry::Ink(initial)), Some(AnnotationGeometry::Ink(saved))) = (
                &before.annotations[2].geometry,
                &actual.annotations[2].geometry,
            ) else {
                panic!("the existing ink annotation should remain editable");
            };
            assert_eq!(initial.len(), 2);
            assert_eq!(initial.len(), saved.len());
            for (start, end) in initial.iter().zip(saved) {
                assert_eq!(start.len(), end.len());
                for (&a, &b) in start.iter().zip(end) {
                    near(a + delta, b);
                }
            }
            if !rotated && let Some(output) = std::env::var_os("RDF_VERIFY_ANNOTATION_OUTPUT") {
                document.save(Path::new(&output))?;
            }
        }
        Ok(())
    }

    #[cfg(windows)]
    fn verify_signatures(engine: &Engine) -> Result<()> {
        use crate::signature;
        signature::verification::pdfium(engine)?;
        let Some(dir) = std::env::var_os("RDF_VERIFY_PHASE5") else {
            return Ok(());
        };
        let dir = Path::new(&dir);
        let mut doc = open(engine, dir.join("Ledger.pdf"))?;
        let certificate = dir.join("TestSigner.pfx");
        let out = tempfile::tempdir()?;
        let output = out.path().join("Signed.pdf");
        let sign = |password: &str| Request::Sign {
            certificate: certificate.clone(),
            password: Secret::new(password.into()),
            path: output.clone(),
        };
        assert!(doc.handle(engine, sign("incorrect")).is_err());
        let Event::Signatures(reports, _) = doc.handle(engine, sign("rdftest"))? else {
            panic!("sign")
        };
        assert_eq!(reports.len(), 1);
        let identity = reports[0].identity.as_ref().unwrap();
        assert!(reports[0].complete && identity.current && !identity.chain_ok);
        assert_eq!(identity.name, "RDF Test Signer");
        let mut reopened = open(engine, output.clone())?;
        assert!(reopened.access.signed && reopened.access.read_only());
        assert!(
            reopened
                .handle(engine, Request::Edit(0, Edit::Delete))
                .is_err()
        );
        let Event::Signatures(reports, _) = reopened.handle(engine, Request::VerifySignatures)?
        else {
            panic!("inspect")
        };
        assert!(reports[0].complete && reports[0].identity.is_some());
        assert!(doc.handle(engine, sign("rdftest")).is_err());
        let mut bytes = std::fs::read(&output)?;
        std::fs::copy(&output, dir.join("Signed.pdf"))?;
        reopened.save(&dir.join("signed-copy.pdf"))?;
        assert_eq!(bytes, std::fs::read(dir.join("signed-copy.pdf"))?);
        let mut appended = bytes.clone();
        appended.extend_from_slice(b"\n% a later change\n");
        let loaded = engine.load_pdf_from_byte_slice(&appended, None)?;
        let reports = signature::inspect(&appended, &loaded);
        assert!(!reports[0].complete && reports[0].identity.is_some());
        std::fs::write(dir.join("Appended.pdf"), &appended)?;
        let marker = b"/MediaBox[0 0 600";
        let offset = bytes
            .windows(marker.len())
            .position(|s| s == marker)
            .context("missing sample page")?;
        bytes[offset + marker.len() - 3] = b'5';
        let loaded = engine.load_pdf_from_byte_slice(&bytes, None)?;
        assert!(signature::inspect(&bytes, &loaded)[0].identity.is_none());
        std::fs::write(dir.join("Modified.pdf"), &bytes)?;
        for file in ["External.pdf", "External-Cades.pdf"] {
            if dir.join(file).is_file() {
                let mut signed = open(engine, dir.join(file))?;
                let Event::Signatures(reports, _) =
                    signed.handle(engine, Request::VerifySignatures)?
                else {
                    panic!("external signature")
                };
                assert_eq!(reports.len(), 1);
                assert!(reports[0].complete && reports[0].identity.is_some());
                assert!(signed.access.signed && signed.access.read_only());
            }
        }
        Ok(())
    }

    fn verify_page_objects(engine: &Engine) -> Result<()> {
        use page_objects::{Change, Item, Kind};
        if let Some(dir) = std::env::var_os("RDF_VERIFY_PHASE5") {
            let dir = Path::new(&dir);
            let mut doc = open(engine, dir.join("Ledger.pdf"))?;
            let layer = text_layer(&doc.pdf, 0)?;
            let value = layer
                .runs
                .iter()
                .find(|r| r.text == "Sample Client")
                .unwrap();
            let item = *layer
                .objects
                .iter()
                .find(|o| o.index == value.object)
                .unwrap();
            let moved = item.bounds.translate(vec2(0.096, -0.175));
            doc.edit(
                engine,
                0,
                Edit::Object(page_objects::Edit {
                    item,
                    change: Change::Transform(moved),
                }),
            )?;
            doc.save(&dir.join("Ledger-move.pdf"))?;
            let layer = text_layer(&doc.pdf, 0)?;
            let next = *layer
                .objects
                .iter()
                .find(|o| o.index == value.object)
                .unwrap();
            doc.edit(
                engine,
                0,
                Edit::Object(page_objects::Edit {
                    item: next,
                    change: Change::Remove,
                }),
            )?;
            doc.save(&dir.join("Ledger-remove.pdf"))?;
            assert!(search(&doc.pdf, "Sample Client").is_empty());
            doc.restore(engine, true)?;
            assert_eq!(search(&doc.pdf, "Sample Client")[0].page, 0);
        }

        let dir = tempfile::tempdir()?;
        let image = dir.path().join("symbol.png");
        image::RgbImage::from_fn(150, 60, |x, y| {
            if x < 30 || y < 12 {
                image::Rgb([10, 80, 180])
            } else {
                image::Rgb([253, 209, 125])
            }
        })
        .save(&image)?;
        let path = dir.path().join("object.pdf");
        let change = |item: Item, change| Edit::Object(page_objects::Edit { item, change });
        let render = Render {
            page: 1,
            width: 640,
        };
        for turn in 0..4 {
            let mut doc = Document::new(example(engine)?, None);
            doc.edit(engine, 0, Edit::InsertBlank(Default::default()))?;
            doc.edit(
                engine,
                1,
                Edit::Crop(Rect::from_min_max(pos2(0.08, 0.12), pos2(0.95, 0.91))),
            )?;
            for _ in 0..turn {
                doc.edit(engine, 1, Edit::Rotate)?;
            }
            doc.edit(
                engine,
                1,
                Edit::Image {
                    position: PagePosition { x: 0.1, y: 0.13 },
                    path: image.clone(),
                },
            )?;
            for (y, value) in [(0.52, "Move this"), (0.83, "Keep this")] {
                doc.edit(
                    engine,
                    1,
                    Edit::Text {
                        position: PagePosition { x: 0.12, y },
                        text: value.into(),
                        style: placed_text::Style {
                            size: 24.,
                            ..Default::default()
                        },
                    },
                )?;
            }
            let layer = text_layer(&doc.pdf, 1)?;
            assert_eq!(
                layer.objects.len(),
                3,
                "rotation {turn} {:?}",
                layer.objects
            );
            let [picture, line, other] = layer.objects[..] else {
                unreachable!()
            };
            assert_eq!(picture.kind, Kind::Image);
            assert_eq!(line.kind, Kind::Text);
            let stage1 = draw(&doc.pdf, render)?;
            let invalid = picture.bounds.translate(vec2(0.99, 0.));
            let revision = doc.revision;
            assert!(
                doc.edit(engine, 1, change(picture, Change::Transform(invalid)))
                    .is_err()
            );
            assert!(
                doc.edit(
                    engine,
                    1,
                    change(
                        Item {
                            kind: Kind::Text,
                            ..picture
                        },
                        Change::Remove
                    )
                )
                .is_err()
            );
            assert_eq!(doc.revision, revision);
            let target = picture.bounds.translate(vec2(0.32, 0.08));
            doc.edit(engine, 1, change(picture, Change::Transform(target)))?;
            let stage2 = draw(&doc.pdf, render)?;
            assert_ne!(stage1, stage2);
            doc.restore(engine, true)?;
            assert_eq!(draw(&doc.pdf, render)?, stage1);
            doc.restore(engine, false)?;
            assert_eq!(draw(&doc.pdf, render)?, stage2);
            let moved = text_layer(&doc.pdf, 1)?.objects[0];
            assert!((moved.bounds.min - target.min).length() < 0.0005);
            let larger = Rect::from_min_size(moved.bounds.min, moved.bounds.size() * 1.2);
            doc.edit(engine, 1, change(moved, Change::Transform(larger)))?;
            let letter_target = Rect::from_min_size(pos2(0.42, 0.5), line.bounds.size() * 1.32);
            doc.edit(engine, 1, change(line, Change::Transform(letter_target)))?;
            let final_view = draw(&doc.pdf, render)?;
            doc.save(&path)?;
            let mut saved = open(engine, path.clone())?;
            assert_eq!(draw(&saved.pdf, render)?, final_view);
            let layer = text_layer(&saved.pdf, 1)?;
            assert_eq!(layer.objects[2], other);
            assert!((layer.objects[0].bounds.max - larger.max).length() < 0.0005);
            assert!((layer.objects[1].bounds.max - letter_target.max).length() < 0.0005);
            assert_eq!(layer.runs[0].text, "Move this");
            if let Some(dir) = std::env::var_os("RDF_VERIFY_PHASE5") {
                std::fs::copy(&path, Path::new(&dir).join(format!("Objects-{turn}.pdf")))?;
            }
            saved.edit(engine, 1, change(layer.objects[1], Change::Remove))?;
            assert!(search(&saved.pdf, "Move this").is_empty());
            saved.edit(engine, 1, change(layer.objects[0], Change::Remove))?;
            saved.save(&path)?;
            let reopened = open(engine, path.clone())?;
            assert_eq!(text_layer(&reopened.pdf, 1)?.objects.len(), 1);
            assert_eq!(search(&reopened.pdf, "Keep this")[0].page, 1);
            saved.restore(engine, true)?;
            saved.restore(engine, true)?;
            assert_eq!(draw(&saved.pdf, render)?, final_view);
        }
        Ok(())
    }

    fn verify_custom_pages(engine: &Engine) -> Result<()> {
        use crate::paper::Paper;
        let mut documents = Documents::default();
        documents.handle(engine, Request::Example)?;
        let first = documents.active;
        let paper = Paper {
            width_mm: 279.4,
            height_mm: 215.9,
            count: 2,
        };
        assert!(
            documents
                .handle(engine, Request::Create(Paper { count: 0, ..paper }))
                .is_err()
        );
        assert_eq!(documents.active, first);
        documents.handle(engine, Request::Create(paper))?;
        assert_ne!(documents.active, first);
        let doc = &mut documents.tabs[documents.active.unwrap()].1;
        assert!(doc.info().dirty);
        assert_eq!(doc.info().pages, 2);
        let label = |text: &str| Edit::Text {
            position: PagePosition { x: 0.12, y: 0.22 },
            text: text.to_owned(),
            style: placed_text::Style::default(),
        };
        doc.edit(engine, 0, label("Original first"))?;
        doc.edit(engine, 1, label("Original last"))?;
        let inserted = Paper {
            width_mm: 148.5,
            height_mm: 200.0,
            count: 3,
        };
        let event = doc.handle(engine, Request::Edit(0, Edit::InsertBlank(inserted)))?;
        assert!(matches!(event, Event::Updated(_, Refresh::Navigate(1))));
        assert_eq!(doc.info().pages, 5);
        doc.restore(engine, true)?;
        assert_eq!(doc.info().pages, 2);
        doc.restore(engine, false)?;
        doc.edit(engine, 2, label("Inserted page"))?;
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("pages.pdf");
        doc.handle(engine, Request::Save(path.clone()))?;
        assert!(!doc.info().dirty);
        let reopened = open(engine, path.clone())?;
        assert_eq!(reopened.info().pages, 5);
        for (index, expected) in [paper, inserted, inserted, inserted, paper]
            .into_iter()
            .enumerate()
        {
            let page = reopened.pdf.pages().get(index as i32)?;
            assert!((page.width().to_mm() - expected.width_mm).abs() < 0.02);
            assert!((page.height().to_mm() - expected.height_mm).abs() < 0.02);
        }
        for (page, text) in [
            (0, "Original first"),
            (2, "Inserted page"),
            (4, "Original last"),
        ] {
            assert_eq!(search(&reopened.pdf, text)[0].page, page);
        }
        if let Some(output) = std::env::var_os("RDF_VERIFY_PHASE5") {
            std::fs::copy(path, Path::new(&output).join("Custom-pages.pdf"))?;
        }
        Ok(())
    }

    fn verify_across_pages(engine: &Engine) -> Result<()> {
        use crate::review::Markup;
        let bytes = include_bytes!("../tests/fixtures/schedule.pdf");
        let dir = tempfile::tempdir()?;
        for kind in [Markup::Highlight, Markup::Underline, Markup::Strikeout] {
            let mut doc = Document::new(engine.load_pdf_from_byte_slice(bytes, None)?, None);
            doc.edit(engine, 0, Edit::InsertBlank(Default::default()))?;
            let a = text_layer(&doc.pdf, 0)?.matches("Monday")[0].anchor;
            let b = text_layer(&doc.pdf, 3)?.matches("Monday")[0].end;
            let range = TextSpan {
                anchor: (3, b),
                end: (0, a),
            };
            let Event::CopiedSelection(text) = doc.handle(engine, Request::CopySpan(range))? else {
                anyhow::bail!("Expected a selection")
            };
            assert!(
                text.starts_with("Monday")
                    && text.contains("Shoreline walk")
                    && text.ends_with("Monday"),
                "{text}"
            );
            doc.access.copy = false;
            assert!(doc.handle(engine, Request::CopySpan(range)).is_err());
            doc.access.copy = true;
            let before = doc.revision;
            let apply = |s| Request::Edit(3, Edit::MarkAcross(s, kind, [17, 128, 201]));
            assert!(
                doc.handle(
                    engine,
                    apply(TextSpan {
                        end: (5, 0),
                        ..range
                    })
                )
                .is_err()
            );
            assert_eq!(doc.revision, before);
            doc.handle(engine, apply(range))?;
            let after = doc.revision;
            doc.handle(engine, Request::Undo)?;
            assert_eq!(doc.revision, before);
            for i in 0..4 {
                assert!(doc.pdf.pages().get(i)?.annotations().is_empty());
            }
            doc.handle(engine, Request::Redo)?;
            assert_eq!(doc.revision, after);
            let path = dir.path().join(format!("across-{kind:?}.pdf"));
            doc.save(&path)?;
            let reopened = engine.load_pdf_from_file(&path, None)?;
            for i in 0..4 {
                let page = reopened.pages().get(i)?;
                assert_eq!(page.annotations().len(), usize::from(i != 1));
            }
        }
        Ok(())
    }

    fn verify_review(engine: &Engine) -> Result<()> {
        use crate::page_text::Selection;
        use crate::review::{Markup, Outline};
        let key = Render {
            page: 1,
            width: 600,
        };
        let temp = tempfile::tempdir()?;
        for turn in 0..4 {
            let mut doc = Document::new(example(engine)?, None);
            doc.edit(engine, 0, Edit::InsertBlank(Default::default()))?;
            doc.edit(
                engine,
                1,
                Edit::Crop(Rect::from_min_max(pos2(0.07, 0.04), pos2(0.96, 0.94))),
            )?;
            for _ in 0..turn {
                doc.edit(engine, 1, Edit::Rotate)?;
            }
            doc.edit(
                engine,
                1,
                Edit::Text {
                    position: PagePosition { x: 0.14, y: 0.22 },
                    text: "First row\nSecond row\nUnderlined\nStrike this".into(),
                    style: placed_text::Style {
                        size: 24.0,
                        ..Default::default()
                    },
                },
            )?;
            let layer = text_layer(&doc.pdf, 1)?;
            let select = |query| layer.matches(query)[0];
            let first = Selection {
                anchor: select("Second row").end,
                end: select("First row").anchor,
            };
            let before = draw(&doc.pdf, key)?.pixels;
            let ellipse = Rect::from_min_max(pos2(0.08, 0.55), pos2(0.42, 0.77));
            let mut previous = before.clone();
            for review in [
                Review::Text(Markup::Highlight, first),
                Review::Text(Markup::Underline, select("Underlined")),
                Review::Text(Markup::Strikeout, select("Strike this")),
                Review::Shape(Outline::Ellipse, ellipse),
            ] {
                let color = match review {
                    Review::Text(Markup::Highlight, _) => review::YELLOW,
                    Review::Text(Markup::Strikeout, _) => review::RED,
                    _ => review::BLUE,
                };
                doc.edit(engine, 1, Edit::Review(review, color))?;
                let pixels = draw(&doc.pdf, key)?.pixels;
                assert!(
                    pixels.iter().zip(&previous).filter(|(a, b)| a != b).count() > 40,
                    "turn {turn} {:?}",
                    review.kind()
                );
                previous = pixels;
            }
            for _ in 0..4 {
                doc.restore(engine, true)?;
            }
            assert_eq!(draw(&doc.pdf, key)?.pixels, before);
            for _ in 0..4 {
                doc.restore(engine, false)?;
            }
            let path = temp.path().join(format!("Review-{turn}.pdf"));
            doc.save(&path)?;
            let mut saved = open(engine, path.clone())?;
            assert_eq!(draw(&saved.pdf, key)?.pixels, previous);
            let items = text_layer(&saved.pdf, 1)?.annotations;
            assert_eq!(items.len(), 4);
            assert!(items.iter().all(|mark| mark.editable));
            assert_eq!(items[0].quads.len(), 2);
            let gap = pos2(
                items[0].bounds.right() - 0.001,
                items[0].quads[0].center().y,
            );
            assert!(!items[0].hits_geometry(gap, layer.size));
            assert!(items[3].bounds.min.distance(ellipse.min) < 0.001);
            let bytes = std::fs::read(path)?;
            let parsed = lopdf::Document::load_mem(&bytes)?;
            for (i, expected) in [16, 8, 8].into_iter().enumerate() {
                let annotation = annotation_edit::annotation(&parsed, 1, i)?;
                assert_eq!(annotation.get(b"QuadPoints")?.as_array()?.len(), expected);
                assert!(annotation.get(b"AP")?.as_dict()?.has(b"N"));
                assert_eq!(annotation.get(b"F")?.as_i64()?, 4);
            }
            if let Some(output) = std::env::var_os("RDF_VERIFY_PHASE5") {
                std::fs::write(Path::new(&output).join(format!("Review-{turn}.pdf")), bytes)?;
            }
            for i in (0..4).rev() {
                saved.edit(engine, 1, Edit::RemoveAnnotation(i))?;
            }
            assert_eq!(draw(&saved.pdf, key)?.pixels, before);
        }
        Ok(())
    }

    fn verify_annotation_locks(engine: &Engine) -> Result<()> {
        for flag in [64, 128, 512] {
            let mut doc = Document::new(example(engine)?, None);
            let position = PagePosition { x: 0.4, y: 0.5 };
            doc.edit(
                engine,
                0,
                Edit::Comment {
                    color: review::YELLOW,
                    position,
                    text: "Locked".into(),
                },
            )?;
            // Write the real PDF bits without using the same wrapper that
            // reads them. Include an indirect annotation in a direct array.
            let mut raw = lopdf::Document::load_mem(&doc.snapshot()?.bytes)?;
            let mut annotation = annotation_edit::annotation(&raw, 0, 0)?.clone();
            annotation.set("F", flag | 4);
            let id = raw.add_object(annotation);
            let page = raw.get_pages()[&1];
            raw.get_dictionary_mut(page)?
                .set("Annots", vec![lopdf::Object::Reference(id)]);
            let mut bytes = Vec::new();
            raw.save_to(&mut bytes)?;
            let source = Source::new(bytes);
            let mut locked = Document::new(source.open(engine, None)?, None);
            locked.source = Some(source);
            let Event::TextLayer(0, Ok(layer)) = locked.handle(engine, Request::ReadText(0))?
            else {
                anyhow::bail!("missing annotations");
            };
            assert!(!layer.annotations[0].editable && !layer.annotations[0].movable);
            let items = text_layer(&locked.pdf, 0)?.annotations;
            assert!(!items[0].editable && !items[0].movable);
            let before = locked.revision;
            for edit in [
                Edit::RemoveAnnotation(0),
                Edit::Recolor {
                    index: 0,
                    color: [35, 156, 202],
                },
                Edit::MoveAnnotation { index: 0, position },
                Edit::ChangeComment {
                    index: 0,
                    text: "Updated".into(),
                },
            ] {
                assert!(locked.edit(engine, 0, edit).is_err());
                assert_eq!(locked.revision, before);
            }
            assert_eq!(
                text_layer(&locked.pdf, 0)?.annotations[0].note.as_deref(),
                Some("Locked")
            );
        }
        Ok(())
    }

    fn verify_paragraphs(engine: &Engine) -> Result<()> {
        use placed_text::{
            Style,
            paragraph::{Alignment, Change, Group},
        };
        let mut doc = Document::new(example(engine)?, None);
        doc.edit(engine, 0, Edit::InsertBlank(Default::default()))?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("changed.pdf");
        let output = std::env::var_os("RDF_VERIFY_EDIT").map(PathBuf::from);
        let sample = |x, y, text: &str, size, bold, color| Edit::Text {
            position: PagePosition { x, y },
            text: text.to_string(),
            style: Style { size, bold, color },
        };
        let ink = [30, 45, 72];
        let accent = [20, 96, 151];
        doc.edit(
            engine,
            1,
            sample(0.11, 0.12, "RDF / FIELD NOTES 01", 12., true, accent),
        )?;
        doc.edit(
            engine,
            1,
            sample(0.11, 0.20, "Harbour survey", 26., true, ink),
        )?;
        doc.edit(
            engine,
            1,
            sample(
                0.11,
                0.265,
                "The team recorded the morning tide.\nObservations continue on Wednesday.",
                14.,
                false,
                ink,
            ),
        )?;
        doc.edit(
            engine,
            1,
            sample(0.68, 0.265, "EAST PIER", 12., true, accent),
        )?;
        doc.edit(
            engine,
            1,
            sample(0.11, 0.62, "Next review", 16., true, accent),
        )?;
        doc.edit(
            engine,
            1,
            sample(
                0.11,
                0.66,
                "The final chart will be available on Friday.",
                13.,
                false,
                ink,
            ),
        )?;
        if let Some(root) = &output {
            doc.save(&root.join("Harbour.pdf"))?;
        }
        for turn in 0..4 {
            if turn != 0 {
                doc.edit(engine, 1, Edit::Rotate)?;
            }
            let layer = text_layer(&doc.pdf, 1)?;
            let group = Group::at(&layer.runs, layer.runs[3].object).context("missing group")?;
            assert_eq!(group.originals.len(), 2);
            assert_eq!(group.start, layer.runs[2].object);
            let mut change = Change {
                start: group.start,
                originals: group.originals,
                text: "The team mapped the shoreline before sunrise. We will compare the new readings with the spring survey.\n\nNext visit on Thursday.".into(),
                width: 233.,
                leading: 1.45,
                alignment: Alignment::Left,
                source: group.alignment,
                local_font: false,
            };
            let revision = doc.revision;
            let Event::ParagraphPreview(crop, rows) =
                doc.preview_paragraph(engine, 1, change.clone())?
            else {
                unreachable!()
            };
            assert!(rows >= 4 && crop.pixels.iter().any(|c| c.r() < 100));
            assert_eq!(revision, doc.revision);
            if turn == 0 {
                for (alignment, range) in [
                    (Alignment::Left, 0.04..0.25),
                    (Alignment::Center, 0.47..0.53),
                    (Alignment::Right, 0.75..0.96),
                ] {
                    let mut short = change.clone();
                    short.text = "Tide".into();
                    short.alignment = alignment;
                    let Event::ParagraphPreview(shot, 1) =
                        doc.preview_paragraph(engine, 1, short)?
                    else {
                        unreachable!()
                    };
                    let mut xs = shot
                        .pixels
                        .iter()
                        .enumerate()
                        .filter(|(_, p)| p.r() < 110)
                        .map(|(i, _)| i % shot.width());
                    let left = xs.clone().min().unwrap();
                    let right = xs.by_ref().max().unwrap();
                    let fraction = (left + right) as f32 / (2. * shot.width() as f32);
                    assert!(range.contains(&fraction), "{alignment:?} {fraction}");
                    assert_eq!(revision, doc.revision);
                }
            }
            let mut conflict = change.clone();
            conflict.width = 420.;
            assert!(
                doc.edit(engine, 1, Edit::Paragraph(conflict))
                    .unwrap_err()
                    .to_string()
                    .contains("蓋住")
            );
            assert_eq!(revision, doc.revision);
            assert!(
                doc.edit(
                    engine,
                    1,
                    Edit::ReplaceText {
                        object: change.start,
                        original: change.originals[0].clone(),
                        text: "The team mapped the entire shoreline before sunrise today.".into(),
                        local_font: false,
                    }
                )
                .unwrap_err()
                .to_string()
                .contains("蓋住")
            );
            assert_eq!(revision, doc.revision);
            doc.edit(engine, 1, Edit::Paragraph(change.clone()))?;
            let updated = text_layer(&doc.pdf, 1)?;
            let after = &updated.runs;
            assert!(after.len() >= 9);
            assert_eq!(after[after.len() - 3].text.trim(), "EAST PIER");
            assert_eq!(
                after[after.len() - 4].text.trim(),
                "Next visit on Thursday."
            );
            assert!(search(&doc.pdf, "Wednesday").is_empty());
            let words = after[2..after.len() - 3]
                .iter()
                .flat_map(|r| r.text.split_whitespace())
                .collect::<Vec<_>>();
            assert_eq!(words, change.text.split_whitespace().collect::<Vec<_>>());
            doc.restore(engine, true)?;
            assert!(!search(&doc.pdf, "Wednesday").is_empty());
            doc.restore(engine, false)?;
            doc.save(&path)?;
            let mut reopened = open(engine, path.clone())?;
            assert!(!search(&reopened.pdf, "Thursday").is_empty());
            assert!(search(&reopened.pdf, "Wednesday").is_empty());
            if let Some(root) = &output {
                std::fs::copy(&path, root.join(format!("Reflow-{turn}.pdf")))?;
            }
            if turn == 0 {
                // Re-edit the first wrapped paragraph in a saved file. An
                // explicit blank line separates the following paragraph.
                for local_font in [true, false] {
                    let layer = text_layer(&reopened.pdf, 1)?;
                    let runs = &layer.runs;
                    let group =
                        Group::at(runs, runs[2].object).context("missing re-opened lines")?;
                    assert_eq!(group.originals.len(), runs.len() - 6);
                    let replacement = if local_font {
                        "The northern crossing has reopened. We can start the new survey early."
                    } else {
                        "Please check the latest map before the team meets at the pier."
                    };
                    reopened.edit(
                        engine,
                        1,
                        Edit::Paragraph(Change {
                            start: group.start,
                            originals: group.originals,
                            text: replacement.to_owned(),
                            width: 215.,
                            leading: 1.4,
                            alignment: Alignment::Left,
                            source: group.alignment,
                            local_font,
                        }),
                    )?;
                    assert!(!search(&reopened.pdf, "Thursday").is_empty());
                    assert!(search(&reopened.pdf, "shoreline").is_empty());
                    assert!(
                        !search(
                            &reopened.pdf,
                            if local_font { "crossing" } else { "latest" }
                        )
                        .is_empty()
                    );
                }
                if let Some(root) = &output {
                    reopened.save(&root.join("Reedited.pdf"))?;
                }
            }
            doc.restore(engine, true)?;
            for alignment in [Alignment::Center, Alignment::Right] {
                for local_font in [false, true] {
                    let mut aligned = change.clone();
                    aligned.alignment = alignment;
                    aligned.local_font = local_font;
                    aligned.text = if local_font
                        && cfg!(windows)
                        && Path::new("C:/Windows/Fonts/msjh.ttc").exists()
                    {
                        "晨早潮汐記錄。\n小組\nThe next checkpoint.".into()
                    } else {
                        "The morning tide.\nShort note\nThe next checkpoint.".into()
                    };
                    let revision = doc.revision;
                    let Event::ParagraphPreview(crop, rows) =
                        doc.preview_paragraph(engine, 1, aligned.clone())?
                    else {
                        unreachable!()
                    };
                    assert_eq!(rows, 3);
                    assert!(crop.pixels.iter().any(|c| c.r() < 100));
                    assert_eq!(revision, doc.revision);
                    doc.edit(engine, 1, Edit::Paragraph(aligned.clone()))?;
                    doc.restore(engine, true)?;
                    assert!(!search(&doc.pdf, "Wednesday").is_empty());
                    doc.restore(engine, false)?;
                    doc.save(&path)?;
                    let mut revised = open(engine, path.clone())?;
                    let layer = text_layer(&revised.pdf, 1)?;
                    let group = Group::at(&layer.runs, layer.runs[3].object)
                        .context("aligned paragraph")?;
                    assert_eq!(group.alignment, alignment);
                    assert_eq!(group.originals.len(), 3);
                    assert_eq!(group.originals.join("\n"), aligned.text);
                    assert_eq!(layer.runs[5].text.trim(), "EAST PIER");
                    if let Some(root) = &output {
                        std::fs::copy(
                            &path,
                            root.join(format!("{alignment:?}-{local_font}-{turn}.pdf")),
                        )?;
                    }
                    aligned.source = alignment;
                    aligned.originals = group.originals;
                    aligned.alignment = Alignment::Left;
                    aligned.text = "The next checkpoint.\nThe next tide.".into();
                    aligned.local_font = true;
                    revised.edit(engine, 1, Edit::Paragraph(aligned))?;
                    let layer = text_layer(&revised.pdf, 1)?;
                    assert_eq!(
                        Group::at(&layer.runs, layer.runs[3].object)
                            .unwrap()
                            .alignment,
                        Alignment::Left
                    );
                    doc.restore(engine, true)?;
                }
            }
            change.local_font = true;
            change.text = if cfg!(windows) && Path::new("C:/Windows/Fonts/msjh.ttc").exists() {
                "小組清晨到達碼頭，並記錄海岸線的變化。下一次測量將於星期四進行。\n\n請帶備最新的海圖。".into()
            } else {
                "Initial draft.\nSecond line.".into()
            };
            doc.edit(engine, 1, Edit::Paragraph(change.clone()))?;
            let revised = text_layer(&doc.pdf, 1)?;
            assert_eq!(
                revised.runs[revised.runs.len() - 4].text.trim(),
                change.text.lines().last().unwrap()
            );
            if let Some(root) = &output {
                doc.save(&root.join(format!("Local-{turn}.pdf")))?;
            }
            doc.restore(engine, true)?;
        }
        Ok(())
    }

    fn verify_inserted_text(engine: &Engine) -> Result<()> {
        use placed_text::Style;
        let mut doc = Document::new(example(engine)?, None);
        doc.edit(engine, 0, Edit::InsertBlank(Default::default()))?;
        doc.edit(
            engine,
            1,
            Edit::Crop(Rect::from_min_max(pos2(0.10, 0.08), pos2(0.94, 0.96))),
        )?;
        let first = PagePosition { x: 0.12, y: 0.24 };
        let style = Style {
            size: 22.0,
            bold: true,
            color: [17, 68, 166],
        };
        let insert = |position, value: &str| Edit::Text {
            position,
            text: value.into(),
            style,
        };
        let unicode = cfg!(windows) && Path::new("C:/Windows/Fonts/msjhbd.ttc").exists();
        let (line, second, new) = if unicode {
            ("審閱記錄 2026", "版本 02 / 已確認", "確認完成 2026")
        } else {
            ("Review 2026", "Version 02 / Approved", "Reviewed 2026")
        };
        let add = format!("{line}\n{second}");
        let original = doc.revision;
        assert!(
            doc.edit(
                engine,
                1,
                insert(PagePosition { x: 0.99, y: 0.1 }, "Out of bounds")
            )
            .is_err()
        );
        assert!(doc.edit(engine, 1, insert(first, "\u{10ffff}")).is_err());
        assert_eq!(doc.revision, original);
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.pdf");
        for turn in 0..4 {
            if turn > 0 {
                doc.edit(engine, 1, Edit::Rotate)?;
            }
            let before = draw(
                &doc.pdf,
                Render {
                    page: 1,
                    width: 580,
                },
            )?;
            doc.edit(engine, 1, insert(first, &add))?;
            let layer = text_layer(&doc.pdf, 1)?;
            let run = layer
                .runs
                .iter()
                .find(|run| run.text == line)
                .context("missing first line")?;
            assert!(
                (run.bounds.left() - first.x).abs() < 0.02,
                "{turn} {:?}",
                run.bounds
            );
            assert!(
                (run.bounds.bottom() - first.y).abs() < 0.03,
                "{turn} {:?}",
                run.bounds
            );
            assert!(layer.runs.iter().any(|run| run.text == second));
            assert!(
                layer
                    .nearest(run.bounds.center(), layer.size, 8.0)
                    .is_some()
            );
            let after = draw(
                &doc.pdf,
                Render {
                    page: 1,
                    width: 580,
                },
            )?;
            assert_ne!(before.pixels, after.pixels);
            assert!(
                after
                    .pixels
                    .iter()
                    .filter(|c| c.b().saturating_sub(c.r()) > 60)
                    .count()
                    > 40
            );
            doc.restore(engine, true)?;
            assert!(search(&doc.pdf, line).is_empty());
            doc.restore(engine, false)?;
            doc.save(&path)?;
            let mut reopened = open(engine, path.clone())?;
            assert_eq!(search(&reopened.pdf, line)[0].page, 1);
            if let Some(output) = std::env::var_os("RDF_VERIFY_PHASE5") {
                std::fs::copy(
                    &path,
                    Path::new(&output).join(format!("Inserted-{turn}.pdf")),
                )?;
            }
            reopened.edit(
                engine,
                1,
                Edit::ReplaceText {
                    object: run.object,
                    original: line.to_string(),
                    text: new.to_string(),
                    local_font: true,
                },
            )?;
            assert!(search(&reopened.pdf, line).is_empty());
            assert_eq!(search(&reopened.pdf, new)[0].page, 1);
            let corrected = text_layer(&reopened.pdf, 1)?;
            assert_eq!(corrected.runs[0].text, new);
            assert_eq!(corrected.runs[1].text, second);
            assert_eq!(search(&reopened.pdf, second)[0].page, 1);
            if let Some(output) = std::env::var_os("RDF_VERIFY_PHASE5") {
                reopened.save(&Path::new(&output).join(format!("Retyped-{turn}.pdf")))?;
            }
            reopened.restore(engine, true)?;
            assert_eq!(search(&reopened.pdf, line)[0].page, 1);
            reopened.restore(engine, false)?;
            reopened.edit(
                engine,
                1,
                Edit::ReplaceText {
                    object: run.object,
                    original: new.to_string(),
                    text: "Approved (final)".into(),
                    local_font: true,
                },
            )?;
            reopened.save(&path)?;
            let final_copy = open(engine, path.clone())?;
            let layer = text_layer(&final_copy.pdf, 1)?;
            assert_eq!(layer.runs[0].text, "Approved (final)");
            assert_eq!(layer.runs[1].text, second);
            doc.restore(engine, true)?;
        }
        Ok(())
    }

    fn verify_redaction(engine: &Engine) -> Result<()> {
        use crate::job::Job;
        use crate::redact::{Mark, export};
        let mut doc = Document::new(example(engine)?, None);
        doc.edit(
            engine,
            0,
            Edit::Crop(Rect::from_min_max(pos2(0.02, 0.02), pos2(0.97, 0.92))),
        )?;
        doc.edit(engine, 0, Edit::Rotate)?;
        let mask = Mark {
            page: 0,
            bounds: Rect::from_min_max(pos2(0.2, 0.15), pos2(0.6, 0.38)),
        };
        let job = Job::default();
        assert!(export(engine, &doc.pdf, &[], &job).is_err());
        assert!(export(engine, &doc.pdf, &[Mark { page: 3, ..mask }], &job).is_err());
        job.cancel();
        assert!(export(engine, &doc.pdf, &[mask], &job).is_err());
        let bytes = export(engine, &doc.pdf, &[mask], &Job::default())?;
        let output = engine.load_pdf_from_byte_slice(&bytes, None)?;
        let image = draw(
            &output,
            Render {
                page: 0,
                width: 600,
            },
        )?;
        assert!(image.width() > image.height());
        let at = |x: f32, y: f32| {
            image[(
                (x * image.width() as f32) as usize,
                (y * image.height() as f32) as usize,
            )]
        };
        assert_eq!(at(0.50, 0.20), eframe::egui::Color32::BLACK);
        assert_ne!(at(0.50, 0.65), eframe::egui::Color32::BLACK);
        assert!(!text_layer(&doc.pdf, 0)?.glyphs.is_empty());
        let raw = lopdf::Document::load_mem(&bytes)?;
        assert_eq!(raw.get_pages().len(), 3);
        assert!(!raw.trailer.has(b"Prev") && !raw.trailer.has(b"Info"));
        for (_, id) in raw.get_pages() {
            let page = raw.get_dictionary(id)?;
            assert!(!page.has(b"Annots"));
            assert!(!page.get_deref(b"Resources", &raw)?.as_dict()?.has(b"Font"));
        }
        if let Some(dir) = std::env::var_os("RDF_VERIFY_PHASE5") {
            let dir = Path::new(&dir);
            std::fs::write(dir.join("Redacted-rotated.pdf"), &bytes)?;
            let mut doc = open(engine, dir.join("Ledger.pdf"))?;
            let marks = vec![
                Mark {
                    page: 0,
                    bounds: Rect::from_min_max(pos2(0.46, 0.46), pos2(0.83, 0.54)),
                },
                Mark {
                    page: 0,
                    bounds: Rect::from_min_max(pos2(0.46, 0.55), pos2(0.83, 0.63)),
                },
                Mark {
                    page: 0,
                    bounds: Rect::from_min_max(pos2(0.46, 0.65), pos2(0.83, 0.73)),
                },
                Mark {
                    page: 1,
                    bounds: Rect::from_min_max(pos2(0.07, 0.27), pos2(0.83, 0.36)),
                },
            ];
            let out = tempfile::tempdir()?;
            let path = out.path().join("Redacted.pdf");
            let redact = || Request::Redact {
                path: path.clone(),
                mode: crate::redact::Mode::Image,
                marks: marks.clone(),
                job: Job::default(),
            };
            doc.handle(engine, redact())?;
            assert!(doc.handle(engine, redact()).is_err());
            assert!(!doc.info().dirty);
            std::fs::copy(&path, dir.join("Redacted.pdf"))?;
            if dir.join("Versions.pdf").is_file() {
                let file = dir.join("Versions.pdf");
                let source = std::fs::read(&file)?;
                assert!(source.windows(5).any(|w| w == b"/Prev"));
                let mut previous = open(engine, file.clone())?;
                let clean = out.path().join("clean.pdf");
                previous.handle(
                    engine,
                    Request::Redact {
                        path: clean.clone(),
                        mode: crate::redact::Mode::Image,
                        marks,
                        job: Job::default(),
                    },
                )?;
                let bytes = std::fs::read(&clean)?;
                for marker in [
                    b"/Prev".as_slice(),
                    b"/EmbeddedFiles",
                    b"PRIVATE-8492",
                    b"/Annots",
                    b"/Outlines",
                    b"/Names",
                ] {
                    assert!(!bytes.windows(marker.len()).any(|w| w == marker));
                }
                assert_eq!(std::fs::read(&file)?, source);
                std::fs::copy(&clean, dir.join("Redacted-versions.pdf"))?;
            }
        }
        Ok(())
    }

    fn verify_passwords(engine: &Engine) -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("protected.pdf");
        let password = "archive 2026";
        let mut document = Document::new(example(engine)?, None);
        document.handle(
            engine,
            Request::Protect(path.clone(), Secret::new(password.into())),
        )?;
        assert!(
            document
                .handle(
                    engine,
                    Request::Protect(path.clone(), Secret::new("different".into()))
                )
                .is_err()
        );
        let mut tabs = Documents::default();
        assert!(matches!(
            tabs.handle(engine, Request::Open(path.clone()))?,
            Event::PasswordRequired { retry: false, .. }
        ));
        assert!(matches!(
            tabs.handle(
                engine,
                Request::Unlock(path.clone(), Secret::new("wrong".into()))
            )?,
            Event::PasswordRequired { retry: true, .. }
        ));
        assert!(tabs.tabs.is_empty());
        tabs.handle(
            engine,
            Request::Unlock(path.clone(), Secret::new(password.into())),
        )?;
        // Protect a second document, attempting to use the open first tab's path.
        tabs.handle(engine, Request::Example)?;
        let conflict = tabs
            .handle(
                engine,
                Request::Protect(path.clone(), Secret::new("other".into())),
            )
            .err()
            .unwrap();
        assert!(conflict.to_string().contains("已開啟"));
        tabs.handle(engine, Request::CloseTab)?;
        let doc = &mut tabs.tabs[0].1;
        assert!(doc.access.edit && doc.access.protected && doc.access.copy);
        doc.handle(
            engine,
            Request::Edit(0, Edit::InsertBlank(Default::default())),
        )?;
        doc.handle(engine, Request::Undo)?;
        doc.handle(engine, Request::Redo)?;
        doc.handle(engine, Request::Save(path.clone()))?;
        assert!(open(engine, path.clone()).is_err());
        let reopened = open_with_password(engine, path, Some(password))?;
        assert_eq!(reopened.info().pages, 4);
        assert_eq!(search(&reopened.pdf, "binding")[0].page, 0);
        assert!(reopened.access.protected && reopened.access.edit);
        assert!(Protection::new("").is_err());
        if let Some(dir) = std::env::var_os("RDF_VERIFY_PHASE5") {
            let dir = Path::new(&dir);
            for file in ["Protected", "Protected128"] {
                let mut doc =
                    open_with_password(engine, dir.join(format!("{file}.pdf")), Some("reader123"))?;
                assert!(
                    doc.access.protected && doc.access.edit,
                    "{file} {:?}",
                    doc.access
                );
                doc.handle(
                    engine,
                    Request::Edit(
                        0,
                        Edit::Comment {
                            color: review::YELLOW,
                            position: PagePosition { x: 0.5, y: 0.6 },
                            text: "保留密碼與權限".to_string(),
                        },
                    ),
                )?;
                let out = dir.join(format!("{file}-saved.pdf"));
                doc.save(&out)?;
                assert!(open(engine, out.clone()).is_err());
                for pass in ["reader123", "owner123"] {
                    let reopened = open_with_password(engine, out.clone(), Some(pass))?;
                    assert!(reopened.access.protected);
                    assert_eq!(search(&reopened.pdf, "Sample Client").len(), 1, "{file}");
                    assert!(
                        text_layer(&reopened.pdf, 0)?
                            .annotations
                            .iter()
                            .any(|a| a.note.as_deref() == Some("保留密碼與權限"))
                    );
                }
            }
            let mut limited =
                open_with_password(engine, dir.join("Limited.pdf"), Some("reader123"))?;
            assert!(limited.access.read_only() && !limited.access.copy);
            assert!(limited.handle(engine, Request::CopyText(0)).is_err());
            assert!(
                limited
                    .handle(engine, Request::Edit(0, Edit::Delete))
                    .is_err()
            );
            let owner = open_with_password(engine, dir.join("Limited.pdf"), Some("owner123"))?;
            assert_eq!(search(&owner.pdf, "Sample Client").len(), 1);
            if owner.access.read_only() {
                let copy = dir.join("Limited-copy.pdf");
                owner.save(&copy)?;
                assert_eq!(
                    std::fs::read(copy)?,
                    std::fs::read(dir.join("Limited.pdf"))?
                );
            }
            let public = open(engine, dir.join("PublicRestricted.pdf"))?;
            assert!(public.access.protected && public.access.read_only());
        }
        Ok(())
    }

    fn verify_search_priority(engine: &Engine) -> Result<()> {
        let mut docs = Documents::default();
        docs.insert(Document::new(example(engine)?, None));
        let (tx, rx) = mpsc::channel();
        // Force one page per batch so this also runs on fast machines.
        let mut query = Query::new("paper");
        let doc = &mut docs.tabs[0].1;
        let mut all = Vec::new();
        while query.next.is_some() {
            all.extend(
                doc.search_index
                    .batch(&doc.pdf, &mut query, std::time::Duration::ZERO),
            );
        }
        assert_eq!(
            all.iter().map(|m| (m.page, m.count)).collect::<Vec<_>>(),
            search(&doc.pdf, "paper")
                .iter()
                .map(|m| (m.page, m.count))
                .collect::<Vec<_>>()
        );
        doc.search_index = Default::default();
        let mut pending = Query::new("paper");
        pending.next = Some(1);
        docs.continuing = Some(pending.clone());
        tx.send(Request::ReadText(0)).unwrap();
        assert!(matches!(docs.next_request(&rx), Some(Request::ReadText(0))));
        assert!(matches!(docs.next_request(&rx),Some(Request::Search(q)) if q.next==Some(1)));
        let cancelled = pending.job.clone();
        docs.continuing = Some(pending);
        cancelled.cancel();
        assert!(matches!(
            docs.handle(engine, Request::SelectTab(0))?,
            Event::TabSelected { .. }
        ));
        assert!(docs.continuing.is_none());

        tx.send(Request::PrepareSearch(Some(0))).unwrap();
        tx.send(Request::ReadText(1)).unwrap();
        assert!(matches!(docs.next_request(&rx), Some(Request::ReadText(1))));
        assert_eq!(docs.tabs[0].1.search_index.prepared(), 0);
        assert!(docs.prepare_page());
        assert_eq!(docs.tabs[0].1.search_index.prepared(), 1);
        tx.send(Request::PrepareSearch(None)).unwrap();
        tx.send(Request::PageSizes).unwrap();
        assert!(matches!(docs.next_request(&rx), Some(Request::PageSizes)));
        assert!(!docs.prepare_page());

        docs.preparing = Some(0);
        docs.insert(Document::new(example(engine)?, None));
        assert!(!docs.prepare_page());
        assert_eq!(docs.tabs[1].1.search_index.prepared(), 0);
        docs.preparing = Some(1);
        while docs.prepare_page() {}
        let doc = &mut docs.tabs[1].1;
        assert_eq!(doc.search_index.prepared(), 3);
        let found = doc.search_index.search(&doc.pdf, "paper");
        assert_eq!(found.len(), search(&doc.pdf, "paper").len());
        assert!(!found.is_empty());
        doc.edit(engine, 0, Edit::Rotate)?;
        assert_eq!(doc.search_index.prepared(), 0);
        assert!(doc.search_index.prepare_next(&doc.pdf));
        doc.restore(engine, true)?;
        assert_eq!(doc.search_index.prepared(), 0);
        doc.access.copy = false;
        let Event::Matches(_, hits) = doc.handle(engine, Request::Search(Query::new("paper")))?
        else {
            unreachable!()
        };
        assert!(!hits.is_empty() && hits.iter().all(|m| m.excerpt.is_empty()));
        docs.preparing = Some(1);
        assert!(!docs.prepare_page());
        Ok(())
    }

    fn verify_glyph_transform(engine: &Engine) -> Result<()> {
        let mut doc = Document::new(example(engine)?, None);
        for cropped in [false, true] {
            if cropped {
                doc.edit(
                    engine,
                    0,
                    Edit::Crop(Rect::from_min_max(pos2(0.067, 0.14), pos2(0.87, 0.972))),
                )?;
            }
            for _ in 0..4 {
                {
                    let page = doc.pdf.pages().get(0)?;
                    let transform = GlyphTransform::from_page(&page).unwrap();
                    let text = page.text()?;
                    let mut checked = 0;
                    for ch in text.chars().iter() {
                        if let Ok(rect) = ch.loose_bounds() {
                            let direct = viewport_bounds(&page, rect)?;
                            let mapped = transform.bounds(rect);
                            for delta in [direct.min - mapped.min, direct.max - mapped.max] {
                                assert!(
                                    delta.abs().max_elem() < 1.1 / PAGE_GRID as f32,
                                    "{direct:?} != {mapped:?}"
                                );
                            }
                            checked += 1;
                        }
                    }
                    assert!(checked > 60);
                    let layer = text_layer(&doc.pdf, 0)?;
                    let copied = layer.copied_text(crate::page_text::Selection {
                        anchor: 0,
                        end: layer.glyphs.len() - 1,
                    });
                    assert_eq!(copied.contains("SAMPLE DOCUMENT"), !cropped);
                    assert!(copied.contains("Account for binding"));
                    let hit = layer.matches("Account for binding")[0];
                    assert_eq!(layer.copied_text(hit), "Account for binding");
                }
                doc.edit(engine, 0, Edit::Rotate)?;
            }
        }
        Ok(())
    }

    fn verify_rendering(engine: &Engine) -> Result<()> {
        let mut document = Document::new(example(engine)?, None);
        let compare = |doc: &PdfDocument<'_>, index, width| -> Result<()> {
            let key = Render { page: index, width };
            let before = draw_reference(doc, key)?;
            let after = draw(doc, key)?;
            assert_eq!(before.size, after.size);
            assert!(
                before.pixels == after.pixels,
                "changed pixels on page {index} at width {width}"
            );
            Ok(())
        };
        for _ in 0..4 {
            for width in [176, 512, 1152] {
                compare(&document.pdf, 0, width)?;
            }
            document.edit(engine, 0, Edit::Rotate)?;
        }
        let form = engine.load_pdf_from_byte_slice(
            include_bytes!("../tests/fixtures/acroform-basics.pdf"),
            None,
        )?;
        compare(&form, 0, 720)?;
        verify_search_priority(engine)?;
        if let Some(root) = std::env::var_os("RDF_VERIFY_PHASE5") {
            let root = PathBuf::from(root);
            for name in [
                "Ledger.pdf",
                "ReviewNotes.pdf",
                "Archive.pdf",
                "perf/Ledger-270.pdf",
            ] {
                if root.join(name).is_file() {
                    let copy = open(engine, root.join(name))?;
                    compare(&copy.pdf, 0, 1088)?;
                    let mut cached = search_index::Index::default();
                    while cached.prepare_next(&copy.pdf) {}
                    let find = |hits: Vec<Match>| {
                        hits.into_iter()
                            .map(|m| (m.page, m.excerpt, m.count))
                            .collect::<Vec<_>>()
                    };
                    for q in ["review", "FR-0174", "繁體中文", "missing_phrase"] {
                        assert_eq!(
                            find(cached.search(&copy.pdf, q)),
                            find(search(&copy.pdf, q))
                        );
                    }
                }
            }
            if root.join("Ledger.pdf").is_file() {
                let copy = open(engine, root.join("Ledger.pdf"))?;
                compare(&copy.pdf, 0, 3584)?;
            }
        }
        Ok(())
    }

    fn verify_ocr(engine: &Engine) -> Result<()> {
        use crate::job::Job;
        use crate::ocr::Word;
        use crate::page_text::Selection;
        let hits = |doc: &mut Document<'_>, phrase: &str| {
            doc.search_index
                .search(&doc.pdf, phrase)
                .into_iter()
                .map(|m| m.page)
                .collect::<Vec<_>>()
        };

        let mut doc = Document::new(example(engine)?, None);
        doc.edit(engine, 0, Edit::InsertBlank(Default::default()))?;
        for rotation in 0..4 {
            if rotation > 0 {
                doc.edit(engine, 1, Edit::Rotate)?;
            }
            let job = Job::default();
            let key = Render {
                page: 1,
                width: 480,
            };
            let before = draw(&doc.pdf, key)?;
            let line = Rect::from_min_max(pos2(0.2, 0.32), pos2(0.68, 0.39));
            assert!(hits(&mut doc, "繁體中文").is_empty());
            let changed = doc.recognize(engine, 0, 3, &job, |_| {
                Ok(vec![Word {
                    text: "繁體中文RDF".into(),
                    bounds: line,
                    line: 0,
                    turns: 0,
                    tilt: 0.0,
                }])
            })?;
            assert_eq!(changed, [1]);
            assert_eq!(job.page(), 4);
            assert_eq!(draw(&doc.pdf, key)?, before);
            assert_eq!(hits(&mut doc, "繁體中文"), [1]);
            let layer = text_layer(&doc.pdf, 1)?;
            assert!(
                layer.runs.is_empty(),
                "invisible OCR text must not be double-click editable"
            );
            assert_eq!(
                layer.copied_text(Selection { anchor: 0, end: 6 }),
                "繁體中文RDF"
            );
            let hit = layer
                .nearest(line.center(), layer.size, 2.0)
                .context("OCR hit")?;
            assert!(line.contains(layer.glyphs[hit].bounds.unwrap().center()));
            assert!(
                doc.recognize(engine, 1, 1, &job, |_| panic!("already searchable"))
                    .is_err()
            );
            doc.restore(engine, true)?;
            assert!(text_layer(&doc.pdf, 1)?.glyphs.is_empty());
            assert!(hits(&mut doc, "繁體中文").is_empty());
            doc.restore(engine, false)?;
            assert_eq!(hits(&mut doc, "繁體中文"), [1]);
            doc.restore(engine, true)?;
            job.cancel();
            assert!(
                doc.recognize(engine, 1, 1, &job, |_| panic!("cancelled"))
                    .is_err()
            );
        }
        // The entire line has one text object, but a narrow word and a
        // wide word (even a repeated one) must have distinct bounds.
        for (turns, tilt) in
            (0..4).flat_map(|turns| [0.0, 0.12, -0.08].map(move |tilt| (turns, tilt)))
        {
            let samples = [
                ("limit", 0.10, 0.20),
                ("amount", 0.206, 0.446),
                ("limit", 0.48, 0.63),
            ];
            doc.recognize(engine, 1, 1, &Job::default(), |_| {
                Ok(samples
                    .into_iter()
                    .map(|(text, left, right)| Word {
                        text: text.into(),
                        bounds: Rect::from_min_max(pos2(left, 0.32), pos2(right, 0.36)),
                        line: 0,
                        turns,
                        tilt,
                    })
                    .collect())
            })?;
            let layer = text_layer(&doc.pdf, 1)?;
            let phrase = "limit amount limit";
            let matches = layer.matches(phrase);
            assert_eq!(matches.len(), 1, "turn {turns}");
            let selection = matches[0];
            assert_eq!(layer.copied_text(selection), phrase);
            if tilt != 0.0 {
                use crate::page_text::{Selection, TextHighlight};
                let check = |range: Selection, width: f32| {
                    let mut shapes = layer.highlight_shapes(range);
                    let Some(TextHighlight::Tilted([start, end, _, _])) = shapes.next() else {
                        panic!("expected tilted selection, turn={turns} tilt={tilt}");
                    };
                    assert!(
                        shapes.next().is_none(),
                        "visible seams at turn={turns} tilt={tilt}"
                    );
                    let length = ((end - start) * layer.size).length();
                    let axis = if turns % 2 == 0 {
                        layer.size.x
                    } else {
                        layer.size.y
                    };
                    assert!((length / axis - width).abs() < 0.001);
                };
                check(selection, 0.53);
                // A reverse drag selecting three letters within 'amount'.
                let start = selection.anchor + 7;
                let part = Selection {
                    anchor: start + 2,
                    end: start,
                };
                assert_eq!(layer.copied_text(part), "mou");
                check(part, 0.12);
            } else {
                assert!(layer.tilted.is_empty());
            }
            // Check exact word boundaries on axis-aligned scans. Tilted
            // glyphs have axis-aligned hit boxes that also include the slope.
            if tilt == 0.0 {
                let mut start = selection.anchor;
                for (text, left, right) in [
                    samples[0],
                    (" ", samples[0].2, samples[1].1),
                    samples[1],
                    (" ", samples[1].2, samples[2].1),
                    samples[2],
                ] {
                    let end = start + text.chars().count() - 1;
                    let rect = layer.glyphs[start..=end]
                        .iter()
                        .map(|g| g.bounds.unwrap())
                        .reduce(Rect::union)
                        .unwrap();
                    let (a, b) = match turns {
                        0 => (rect.left(), rect.right()),
                        1 => (1.0 - rect.bottom(), 1.0 - rect.top()),
                        2 => (1.0 - rect.right(), 1.0 - rect.left()),
                        _ => (rect.top(), rect.bottom()),
                    };
                    assert!(
                        (a - left).abs() < 0.0005 && (b - right).abs() < 0.0005,
                        "turn {turns} {text} expected {left}..{right} got {a}..{b}"
                    );
                    start = end + 1;
                }
            }
            // The OCR box is tight around the printed ink. A saved underline
            // must be below that box, even if the image is already rotated.
            let key = Render {
                page: 1,
                width: 1200,
            };
            let before = draw(&doc.pdf, key)?;
            doc.edit(
                engine,
                1,
                Edit::Review(
                    Review::Text(crate::review::Markup::Underline, selection),
                    review::BLUE,
                ),
            )?;
            let after = draw(&doc.pdf, key)?;
            let [w, h] = after.size;
            let mut changed = Rect::NOTHING;
            let center = pos2(w as f32 * 0.5, h as f32 * 0.5);
            let deskew = eframe::egui::emath::Rot2::from_angle(-tilt);
            for (i, (a, b)) in before.pixels.iter().zip(&after.pixels).enumerate() {
                if a != b {
                    let pixel = pos2((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
                    let p = center + deskew * (pixel - center);
                    let x = p.x / w as f32;
                    let y = p.y / h as f32;
                    changed.extend_with(match turns {
                        1 => pos2(1.0 - y, x),
                        2 => pos2(1.0 - x, 1.0 - y),
                        3 => pos2(y, 1.0 - x),
                        _ => pos2(x, y),
                    });
                }
            }
            assert!(
                (changed.left() - 0.10).abs() < 0.002
                    && (changed.right() - 0.63).abs() < 0.002
                    && changed.top() > 0.36
                    && changed.bottom() < 0.37,
                "turn {turns}, tilt {tilt}, underline {changed:.5?} overlaps or misses OCR text"
            );
            doc.restore(engine, true)?;
            assert_eq!(draw(&doc.pdf, key)?, before);
            doc.restore(engine, true)?;
        }
        // Engines can return all descriptions before the quantities, then
        // all amounts. A drag must cover only the three cells on its row.
        for turns in 0..4 {
            let rows = [
                ["Item", "Count", "Total"],
                ["藍色鉛筆", "12", "15.90"],
                ["Folders", "32", "56.00"],
                ["Staples", "18", "22.10"],
            ];
            doc.recognize(engine, 1, 1, &Job::default(), |_| {
                let mut words = Vec::new();
                for (col, (x, right)) in [(0.1, 0.24), (0.51, 0.56), (0.74, 0.85)]
                    .into_iter()
                    .enumerate()
                {
                    for (idx, row) in rows.iter().enumerate() {
                        let y = 0.2 + idx as f32 * 0.075;
                        words.push(Word {
                            text: row[col].into(),
                            bounds: Rect::from_min_max(pos2(x, y), pos2(right, y + 0.025)),
                            line: words.len(),
                            turns,
                            tilt: 0.0,
                        });
                    }
                }
                Ok(words)
            })?;
            let layer = text_layer(&doc.pdf, 1)?;
            let all = layer.copied_text(Selection {
                anchor: 0,
                end: layer.glyphs.len() - 1,
            });
            let table = rows.map(|row| row.join(" ")).join("\n");
            assert_eq!(all.trim(), table, "all rows, turn {turns}");
            for (row, items) in rows.iter().enumerate() {
                let y = 0.2125 + row as f32 * 0.075;
                let pick = |x: f32| {
                    let p = match turns {
                        1 => pos2(y, 1.0 - x),
                        2 => pos2(1.0 - x, 1.0 - y),
                        3 => pos2(1.0 - y, x),
                        _ => pos2(x, y),
                    };
                    layer.nearest(p, layer.size, 2.0).unwrap()
                };
                let expected = items.join(" ");
                let left = pick(0.103);
                let right = pick(0.847);
                for (anchor, end) in [(left, right), (right, left)] {
                    assert_eq!(
                        layer.copied_text(Selection { anchor, end }),
                        expected,
                        "turn {turns}, row {row}"
                    );
                }
                assert_eq!(hits(&mut doc, &expected), [1]);
                assert_eq!(layer.matches(&expected).len(), 1);
            }
            // The same indices must mark the requested cells after reading
            // order correction. This row is neither first nor last.
            let first = layer.matches("藍色鉛筆")[0];
            let last = layer.matches("15.90")[0];
            let selected = Selection {
                anchor: last.end,
                end: first.anchor,
            };
            doc.edit(
                engine,
                1,
                Edit::Review(
                    Review::Text(crate::review::Markup::Highlight, selected),
                    review::YELLOW,
                ),
            )?;
            let annotated = text_layer(&doc.pdf, 1)?;
            let quads = &annotated.annotations[0].quads;
            assert_eq!(quads.len(), 3);
            for query in ["藍色鉛筆", "12", "15.90"] {
                let cell = layer.matches(query)[0];
                for glyph in layer.highlights(cell) {
                    assert!(
                        quads.iter().any(|quad| quad.contains(glyph.center())),
                        "{turns}/{query}"
                    );
                }
            }
            doc.restore(engine, true)?;
            assert!(text_layer(&doc.pdf, 1)?.annotations.is_empty());
            doc.restore(engine, true)?;
        }
        // A 180-degree PDF page must keep the entire English heading in
        // order when dragging across it, including the space between words.
        for _ in 0..3 {
            doc.edit(engine, 1, Edit::Rotate)?;
        }
        doc.recognize(engine, 1, 1, &Job::default(), |_| {
            Ok([("Project", 0.08, 0.27), ("Archive", 0.29, 0.50)]
                .into_iter()
                .map(|(text, left, right)| Word {
                    text: text.into(),
                    bounds: Rect::from_min_max(pos2(left, 0.17), pos2(right, 0.21)),
                    line: 0,
                    turns: 2,
                    tilt: 0.0,
                })
                .collect())
        })?;
        assert_eq!(hits(&mut doc, "Project Archive"), [1]);
        let layer = text_layer(&doc.pdf, 1)?;
        let pick = |x| layer.nearest(pos2(x, 0.81), layer.size, 4.0).unwrap();
        assert_eq!(
            layer.copied_text(Selection {
                anchor: pick(0.91),
                end: pick(0.51)
            }),
            "Project Archive"
        );
        #[cfg(windows)]
        ocr_verification::verify_installed(engine)?;
        #[cfg(windows)]
        if let Some(root) = std::env::var_os("RDF_OCR_MATRIX") {
            ocr_verification::verify(engine, root.into())?;
        }
        #[cfg(windows)]
        if let Some(path) = std::env::var_os("RDF_OCR_SAMPLE") {
            use crate::ocr::windows_ocr::LanguageChoice;
            let mut doc = open(engine, path.into())?;
            for (page, language, phrase) in [
                (0, LanguageChoice::English, "Project"),
                (1, LanguageChoice::TraditionalChinese, "繁體中文"),
            ] {
                assert!(hits(&mut doc, phrase).is_empty());
                let image = text_layer(&doc.pdf, page)?.objects[0];
                assert_eq!(image.kind, page_objects::Kind::Image);
                let key = Render { page, width: 900 };
                let before = draw(&doc.pdf, key)?;
                doc.handle(
                    engine,
                    Request::Ocr {
                        first: page,
                        last: page,
                        language,
                        direction: Default::default(),
                        job: Job::default(),
                    },
                )?;
                assert_eq!(draw(&doc.pdf, key)?, before);
                let text = doc.pdf.pages().get(page)?.text()?.all();
                assert!(text.contains(phrase));
                assert_eq!(hits(&mut doc, phrase), [page]);
                let layer = text_layer(&doc.pdf, page)?;
                assert!(layer.objects.is_empty());
                assert!(
                    layer
                        .copied_text(Selection {
                            anchor: 0,
                            end: layer.glyphs.len() - 1
                        })
                        .contains(phrase)
                );
                doc.restore(engine, true)?;
                assert!(hits(&mut doc, phrase).is_empty());
                assert_eq!(draw(&doc.pdf, key)?, before);
                doc.restore(engine, false)?;
                assert_eq!(hits(&mut doc, phrase), [page]);
                let remove = Edit::Object(page_objects::Edit {
                    item: image,
                    change: page_objects::Change::Remove,
                });
                assert!(doc.edit(engine, page, remove).is_err());
                assert_eq!(draw(&doc.pdf, key)?, before);
            }
            let path = doc.path.as_ref().unwrap().with_file_name("ocr-saved.pdf");
            doc.save(&path)?;
            let reopened = open(engine, path)?;
            assert_eq!(search(&reopened.pdf, "Project")[0].page, 0);
            assert_eq!(search(&reopened.pdf, "繁體中文")[0].page, 1);
        }
        Ok(())
    }

    #[test]
    fn edited_pdf_reopens_and_history_restores_content() -> Result<()> {
        use crate::review::{Markup, Outline};
        let engine = bind()?;
        form_rules_verification::verify(&engine)?;
        #[cfg(windows)]
        verify_signatures(&engine)?;
        #[cfg(windows)]
        print_verification::verify(&engine)?;
        form_verification::verify(&engine)?;
        mark_verification::verify(&engine)?;
        verify_paragraphs(&engine)?;
        replace::verify_replacements(&engine)?;
        file_search::verify(&engine)?;
        organize::verify(&engine)?;
        parts::verify(&engine)?;
        organizer_io::verification::verify(&engine)?;
        privacy::verification::verify(&engine)?;
        office_export::verification::verify(&engine)?;
        office_import::verification::verify(&engine)?;
        compare::verification::verify(&engine)?;
        verify_inserted_text(&engine)?;
        verify_page_objects(&engine)?;
        image_edit::verification::verify(&engine)?;
        picture::verify(&engine)?;
        display::verify(&engine)?;
        verify_redaction(&engine)?;
        redaction_verification::verify(&engine)?;
        verify_ocr(&engine)?;
        verify_passwords(&engine)?;
        verify_annotation_geometry(&engine)?;
        verify_custom_pages(&engine)?;
        verify_glyph_transform(&engine)?;
        optimize::verification::verify(&engine)?;
        verify_rendering(&engine)?;
        reading_verification::verify(&engine)?;
        recovery_verification::verify(&engine)?;
        verify_across_pages(&engine)?;
        verify_review(&engine)?;
        comments::verify(&engine)?;
        color_verification::verify(&engine)?;
        verify_annotation_locks(&engine)?;
        let original = example(&engine)?;
        let mut document = Document::new(original, None);
        assert_eq!(document.info().pages, 3);
        assert_eq!(search(&document.pdf, "binding")[0].page, 0);
        let original = text_layer(&document.pdf, 0)?;
        let heading = original
            .runs
            .iter()
            .find(|run| run.text == "A practical guide to paper")
            .unwrap();
        let initial_bounds = heading.bounds;
        let title_index = original
            .nearest(heading.bounds.center(), original.size, 6.0)
            .unwrap();
        assert!(
            heading
                .bounds
                .contains(original.glyphs[title_index].bounds.unwrap().center())
        );
        document.edit(
            &engine,
            0,
            Edit::ReplaceText {
                object: heading.object,
                original: heading.text.clone(),
                local_font: false,
                text: "A guide to PDF editing".into(),
            },
        )?;
        assert_eq!(search(&document.pdf, "A guide to PDF editing")[0].page, 0);
        assert!(search(&document.pdf, "A practical guide to paper").is_empty());
        document.restore(&engine, true)?;
        assert_eq!(
            search(&document.pdf, "A practical guide to paper")[0].page,
            0
        );
        assert!(
            draw(
                &document.pdf,
                Render {
                    page: 0,
                    width: 320
                }
            )?
            .size[1]
                > 320
        );

        let key = Render {
            page: 0,
            width: 320,
        };
        let before_highlight = draw(&document.pdf, key)?;
        let selected = original.matches("A practical guide to paper")[0];
        document.edit(
            &engine,
            0,
            Edit::Review(Review::Text(Markup::Highlight, selected), review::YELLOW),
        )?;
        assert_eq!(document.pdf.pages().get(0)?.annotations().len(), 1);
        assert_ne!(draw(&document.pdf, key)?.pixels, before_highlight.pixels);
        document.restore(&engine, true)?;
        document.edit(&engine, 0, Edit::Rotate)?;
        let rotated = text_layer(&document.pdf, 0)?;
        let rotated_heading = rotated
            .runs
            .iter()
            .find(|run| run.text == "A practical guide to paper")
            .unwrap();
        assert!(rotated.size.x > rotated.size.y);
        assert!((initial_bounds.center() - rotated_heading.bounds.center()).length() > 0.1);
        assert!(
            rotated
                .nearest(rotated_heading.bounds.center(), rotated.size, 6.0)
                .is_some()
        );
        document.edit(&engine, 0, Edit::InsertBlank(Default::default()))?;
        document.edit(
            &engine,
            1,
            Edit::Text {
                position: PagePosition { x: 0.2, y: 0.2 },
                text: "Saved revision check".into(),
                style: placed_text::Style::default(),
            },
        )?;
        assert_eq!(search(&document.pdf, "Saved revision check")[0].page, 1);
        document.restore(&engine, true)?;
        assert!(search(&document.pdf, "Saved revision check").is_empty());
        document.restore(&engine, false)?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("edited.pdf");
        document.handle(&engine, Request::Save(path.clone()))?;
        assert!(!document.info().dirty);
        let saved = open(&engine, path.clone())?;
        assert_eq!(saved.info().pages, 4);
        assert_eq!(search(&saved.pdf, "Saved revision check")[0].page, 1);
        assert_eq!(
            saved.pdf.pages().get(0)?.rotation()?,
            PdfPageRenderRotation::Degrees90
        );
        document.edit(&engine, 1, Edit::Delete)?;
        assert_eq!(document.info().pages, 3);
        let crop = Rect::from_min_max(pos2(0.0, 0.0), pos2(0.8, 0.8));
        document.edit(&engine, 0, Edit::Crop(crop))?;
        assert!(document.pdf.pages().get(0)?.width().value < rotated.size.x);
        document.restore(&engine, true)?;
        let excerpt = dir.path().join("extracted.pdf");
        document.handle(
            &engine,
            Request::Extract {
                first: 2,
                last: 3,
                path: excerpt.clone(),
            },
        )?;
        let extracted = open(&engine, excerpt.clone())?;
        assert_eq!(extracted.info().pages, 2);
        assert_eq!(
            search(&extracted.pdf, "Prepare a document for print")[0].page,
            0
        );
        document.edit(&engine, 0, Edit::Import(excerpt))?;
        assert_eq!(document.info().pages, 5);
        assert_eq!(
            search(&document.pdf, "Prepare a document for print")[0].page,
            1
        );
        let image_path = dir.path().join("image.png");
        image::RgbImage::from_pixel(12, 8, image::Rgb([190, 25, 18])).save(&image_path)?;
        let from_image = image_document(&engine, std::slice::from_ref(&image_path))?;
        assert_eq!(from_image.pages().len(), 1);
        let raster = draw(&from_image, key)?;
        let center = raster.pixels[(raster.size[1] / 2) * raster.size[0] + raster.size[0] / 2];
        assert!(center.r() > 150 && center.g() < 60);
        let png = dir.path().join("page.png");
        document.handle(
            &engine,
            Request::ExportImage {
                page: 0,
                path: png.clone(),
            },
        )?;
        assert!(image::open(png)?.width() > 1000);
        let Event::Exported(_, split) = document.handle(
            &engine,
            Request::Split {
                after: 2,
                directory: dir.path().to_path_buf(),
            },
        )?
        else {
            panic!("expected a split folder");
        };
        assert_eq!(open(&engine, split.join("part-1.pdf"))?.info().pages, 2);
        assert_eq!(open(&engine, split.join("part-2.pdf"))?.info().pages, 3);
        let first_before_move = document.pdf.pages().get(0)?.text()?.all();
        let Event::Updated(_, Refresh::Navigate(4)) =
            document.handle(&engine, Request::Edit(0, Edit::Move(4)))?
        else {
            panic!("expected the moved page to be focused");
        };
        assert_eq!(
            document.pdf.pages().get(4)?.text()?.all(),
            first_before_move
        );
        assert_eq!(
            document.pdf.pages().get(4)?.rotation()?,
            PdfPageRenderRotation::Degrees90
        );
        assert!(document.edit(&engine, 0, Edit::Move(5)).is_err());
        assert_eq!(
            document.pdf.pages().get(4)?.text()?.all(),
            first_before_move
        );
        document.restore(&engine, true)?;
        assert_eq!(
            document.pdf.pages().get(0)?.text()?.all(),
            first_before_move
        );
        let note_position = PagePosition { x: 0.35, y: 0.45 };
        document.edit(
            &engine,
            0,
            Edit::Comment {
                color: review::YELLOW,
                position: note_position,
                text: "繁體中文註解".into(),
            },
        )?;
        let layer = text_layer(&document.pdf, 0)?;
        let mark = layer
            .annotations
            .iter()
            .find(|mark| mark.note.as_deref() == Some("繁體中文註解"))
            .unwrap();
        let note_index = mark.index;
        document.edit(
            &engine,
            0,
            Edit::ChangeComment {
                index: note_index,
                text: "Revised comment".into(),
            },
        )?;
        document.edit(
            &engine,
            0,
            Edit::MoveAnnotation {
                index: note_index,
                position: PagePosition { x: 0.55, y: 0.62 },
            },
        )?;
        let after_edit = text_layer(&document.pdf, 0)?;
        assert_eq!(
            after_edit.annotations[0].note.as_deref(),
            Some("Revised comment")
        );
        assert!((after_edit.annotations[0].bounds.center() - mark.bounds.center()).length() > 0.1);
        document.edit(&engine, 0, Edit::RemoveAnnotation(note_index))?;
        assert!(document.pdf.pages().get(0)?.annotations().is_empty());
        document.edit(
            &engine,
            0,
            Edit::Review(
                Review::Shape(
                    Outline::Rectangle,
                    Rect::from_min_max(pos2(0.3, 0.4), pos2(0.5, 0.55)),
                ),
                review::BLUE,
            ),
        )?;
        assert_eq!(document.pdf.pages().get(0)?.annotations().len(), 1);
        document.edit(
            &engine,
            0,
            Edit::Image {
                position: note_position,
                path: image_path,
            },
        )?;
        assert!(
            document
                .pdf
                .pages()
                .get(0)?
                .objects()
                .iter()
                .any(|item| item.as_image_object().is_some())
        );
        let before_ink = draw(&document.pdf, key)?;
        document.edit(
            &engine,
            0,
            Edit::Ink(
                vec![pos2(0.12, 0.68), pos2(0.22, 0.76), pos2(0.38, 0.7)],
                review::INK,
            ),
        )?;
        assert_eq!(document.pdf.pages().get(0)?.annotations().len(), 2);
        assert_ne!(draw(&document.pdf, key)?.pixels, before_ink.pixels);
        if let Some(path) = std::env::var_os("RDF_VERIFY_PDF_PATH") {
            document.edit(
                &engine,
                0,
                Edit::Comment {
                    color: review::YELLOW,
                    position: PagePosition { x: 0.59, y: 0.33 },
                    text: "繁體中文註解".into(),
                },
            )?;
            document.save(Path::new(&path))?;
        }
        verify_document_tabs(&engine, &path, dir.path())?;
        let mut outlined = Document::new(example(&engine)?, None);
        outlined.edit(
            &engine,
            1,
            Edit::Bookmark(BookmarkEdit::Add("列印準備".into())),
        )?;
        outlined.edit(
            &engine,
            2,
            Edit::Bookmark(BookmarkEdit::Add("Review".into())),
        )?;
        outlined.edit(
            &engine,
            0,
            Edit::Bookmark(BookmarkEdit::Rename {
                index: 0,
                original: "列印準備".into(),
                title: "準備列印".into(),
            }),
        )?;
        let outline = outlined.info().outline;
        assert_eq!(outline.len(), 2);
        assert_eq!((&*outline[0].title, outline[0].page), ("準備列印", Some(1)));
        assert_eq!((&*outline[1].title, outline[1].page), ("Review", Some(2)));
        outlined.restore(&engine, true)?;
        assert_eq!(outlined.info().outline[0].title, "列印準備");
        outlined.restore(&engine, false)?;
        assert_eq!(outlined.info().outline[0].title, "準備列印");
        if let Some(input_path) = std::env::var_os("RDF_VERIFY_OUTLINE_INPUT") {
            let mut nested = open(&engine, PathBuf::from(input_path))?;
            nested.edit(
                &engine,
                1,
                Edit::Bookmark(BookmarkEdit::Rename {
                    index: 1,
                    original: "Child".into(),
                    title: "子書籤".into(),
                }),
            )?;
            nested.edit(
                &engine,
                2,
                Edit::Bookmark(BookmarkEdit::Add("Added".into())),
            )?;
            let output = dir.path().join("outline-verified.pdf");
            let output =
                std::env::var_os("RDF_VERIFY_OUTLINE_OUTPUT").map_or(output, PathBuf::from);
            nested.save(&output)?;
        }
        verify_forms(&engine)?;
        verify_phase4_navigation(&engine)?;
        if let Some(path) = std::env::var_os("RDF_VERIFY_NAVIGATION_INPUT") {
            let mut mixed = open(&engine, PathBuf::from(path))?;
            assert_eq!(mixed.info().pages, 270);
            let text: String = text_layer(&mixed.pdf, 0)?
                .glyphs
                .iter()
                .map(|glyph| glyph.text)
                .collect();
            assert!(text.contains("繁體中文文件審閱"));
            assert!(text.contains("English and Traditional Chinese"));
            let scanned = text_layer(&mixed.pdf, 1)?;
            assert!(scanned.glyphs.is_empty() && scanned.fields.is_empty());
            assert!(scanned.size.x > scanned.size.y);
            let Event::PageSizes(sizes) = mixed.handle(&engine, Request::PageSizes)? else {
                anyhow::bail!("Missing page sizes");
            };
            assert_eq!(sizes.len(), 270);
            assert!(
                sizes[0].x < sizes[0].y && sizes[269].x < sizes[269].y && sizes[0] != sizes[269]
            );
            assert!(
                draw(
                    &mixed.pdf,
                    Render {
                        page: 269,
                        width: 420
                    }
                )?
                .size[1]
                    > 420
            );
        }
        #[cfg(windows)]
        if let Some(path) = std::env::var_os("RDF_VERIFY_PRINT_PATH") {
            crate::printing::verify_print(&document.pdf, Path::new(&path))?;
            assert_eq!(open(&engine, PathBuf::from(path))?.info().pages, 1);
        }
        Ok(())
    }

    fn verify_forms(engine: &Engine) -> Result<()> {
        let input = include_bytes!("../tests/fixtures/acroform-basics.pdf");
        let mut form = Document::new(engine.load_pdf_from_byte_slice(input, None)?, None);
        let layer = text_layer(&form.pdf, 0)?;
        let name = layer
            .fields
            .iter()
            .find(|field| field.name == "Full name")
            .context("Missing text field")?;
        let agree = layer
            .fields
            .iter()
            .find(|field| field.name == "Reviewed")
            .context("Missing checkbox")?;
        form.edit(
            engine,
            0,
            Edit::FillForm {
                widget: name.index,
                value: FormValue::Text {
                    value: "RDF test".into(),
                    multiline: false,
                },
            },
        )?;
        form.edit(
            engine,
            0,
            Edit::FillForm {
                widget: agree.index,
                value: FormValue::Checkbox(true),
            },
        )?;
        form.restore(engine, true)?;
        let restored = text_layer(&form.pdf, 0)?;
        assert!(
            restored
                .fields
                .iter()
                .any(|field| field.name == "Reviewed" && field.value == FormValue::Checkbox(false))
        );
        form.restore(engine, false)?;
        let restored = text_layer(&form.pdf, 0)?;
        assert!(
            restored
                .fields
                .iter()
                .any(|field| field.name == "Reviewed" && field.value == FormValue::Checkbox(true))
        );
        let other = restored
            .fields
            .iter()
            .find(|field| field.name == "Layout" && field.value == FormValue::Radio(false))
            .context("Missing alternate radio button")?;
        form.edit(
            engine,
            0,
            Edit::FillForm {
                widget: other.index,
                value: FormValue::Radio(true),
            },
        )?;
        let result = text_layer(&form.pdf, 0)?;
        assert_eq!(
            result
                .fields
                .iter()
                .filter(|field| field.name == "Layout" && field.value == FormValue::Radio(true))
                .count(),
            1
        );
        if let Some(output) = std::env::var_os("RDF_VERIFY_FORM_OUTPUT") {
            form.save(Path::new(&output))?;
        }
        Ok(())
    }

    fn verify_phase4_navigation<'a>(engine: &'a Engine) -> Result<()> {
        use crate::bookmarks::BookmarkOperation::*;

        let input = include_bytes!("../tests/fixtures/phase4-navigation.pdf");
        let mut document = Document::new(engine.load_pdf_from_byte_slice(input, None)?, None);
        for (page, backwards, expected) in [(0, false, (2, 0)), (2, true, (0, 4))] {
            let Event::FormFound { field, .. } =
                document.handle(engine, Request::FindForm { page, backwards })?
            else {
                anyhow::bail!("Wrong form navigation response");
            };
            assert_eq!(field, Some(expected));
        }
        let before = draw(
            &document.pdf,
            Render {
                page: 0,
                width: 600,
            },
        )?;
        for (name, expected_kind, selection) in [
            (
                "Delivery method",
                ChoiceKind::Dropdown,
                ChoiceSelection::Options(vec![1]),
            ),
            (
                "Billing code",
                ChoiceKind::EditableDropdown,
                ChoiceSelection::Custom("Project 42".into()),
            ),
            (
                "Proof format",
                ChoiceKind::List,
                ChoiceSelection::Options(vec![2]),
            ),
            (
                "Attachments",
                ChoiceKind::MultiList,
                ChoiceSelection::Options(vec![0, 2, 3]),
            ),
        ] {
            let fields = text_layer(&document.pdf, 0)?.fields;
            let field = fields
                .into_iter()
                .find(|field| field.name == name)
                .context(name)?;
            let FormValue::Choice(mut choice) = field.value else {
                anyhow::bail!("Wrong widget type for {name}");
            };
            ensure!(choice.kind == expected_kind, "Wrong choice type for {name}");
            choice.selection = selection;
            document
                .edit(
                    engine,
                    0,
                    Edit::FillForm {
                        widget: field.index,
                        value: FormValue::Choice(choice),
                    },
                )
                .with_context(|| name.to_owned())?;
        }
        assert_ne!(
            draw(
                &document.pdf,
                Render {
                    page: 0,
                    width: 600
                }
            )?
            .pixels,
            before.pixels
        );

        let apply = |document: &mut Document<'a>, original: &str, operation, page| -> Result<()> {
            let info = document.info();
            let item = info
                .outline
                .iter()
                .find(|item| item.title == original)
                .with_context(|| format!("Missing bookmark {original}"))?;
            document.edit(
                engine,
                page,
                Edit::Bookmark(BookmarkEdit::Update {
                    index: item.index,
                    original: original.into(),
                    operation,
                }),
            )
        };
        apply(&mut document, "Archive copy", Up, 0)?;
        apply(&mut document, "Print request", Indent, 0)?;
        let nested = document.info().outline;
        assert_eq!(
            nested.iter().map(|item| item.depth).collect::<Vec<_>>(),
            vec![0, 1, 2, 3]
        );
        assert_eq!(nested[3].page, Some(1));
        apply(&mut document, "Print request", Outdent, 0)?;
        apply(&mut document, "Archive copy", Down, 0)?;
        apply(&mut document, "Print request", SetDestination, 2)?;
        apply(&mut document, "Review proof", Remove, 0)?;
        assert_eq!(document.info().outline.len(), 2);
        document.restore(engine, true)?;
        assert_eq!(document.info().outline.len(), 4);
        document.restore(engine, false)?;
        let outline = document.info().outline;
        assert_eq!(outline[0].title, "Print request");
        assert_eq!(outline[0].page, Some(2));
        assert_eq!(outline[1].title, "Archive copy");
        if let Some(path) = std::env::var_os("RDF_VERIFY_PHASE4_OUTPUT") {
            document.save(Path::new(&path))?;
        }
        Ok(())
    }

    fn verify_document_tabs(engine: &Engine, path: &Path, directory: &Path) -> Result<()> {
        let mut documents = Documents::default();
        let active = |event| match event {
            Event::TabSelected {
                active: Some(tab), ..
            } => tab,
            _ => panic!("expected an active tab"),
        };
        let (first, initial) = active(documents.handle(engine, Request::Open(path.to_owned()))?);
        documents.handle(
            engine,
            Request::Edit(0, Edit::InsertBlank(Default::default())),
        )?;
        let (second, _) = active(documents.handle(engine, Request::Example)?);
        assert_ne!(first, second);
        assert!(
            documents
                .handle(engine, Request::Save(path.to_owned()))
                .is_err()
        );
        assert!(
            documents
                .handle(engine, Request::Open(directory.join("missing.pdf")))
                .is_err()
        );
        assert_eq!(active(documents.selected(None)).0, second);
        let (selected, modified) =
            active(documents.handle(engine, Request::Open(path.to_owned()))?);
        assert_eq!(selected, first);
        assert_eq!(modified.pages, initial.pages + 1);
        assert!(modified.dirty && modified.can_undo);
        assert_eq!(documents.tabs.len(), 2);
        documents.handle(engine, Request::Undo)?;
        assert!(!active(documents.selected(None)).1.dirty);
        documents.handle(engine, Request::Redo)?;
        let copy = directory.join("saved-tab.pdf");
        documents.handle(engine, Request::Save(copy.clone()))?;
        assert_eq!(open(engine, copy)?.info().pages, modified.pages);
        assert_eq!(
            active(documents.handle(engine, Request::CloseTab)?).0,
            second
        );
        assert!(matches!(
            documents.handle(engine, Request::CloseTab)?,
            Event::TabSelected { active: None, .. }
        ));
        Ok(())
    }
}
