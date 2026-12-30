use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{self, *};

#[cfg(test)]
mod benchmark;
mod choice;
mod comments;
mod compare;
mod designer;
mod document_tools;
mod editor;
mod file_search;
mod find;
mod form_rules;
mod fullscreen;
mod keyboard;
use keyboard::Target as FocusTarget;
mod library;
mod marks;
mod navigation;
use navigation::{History, Place};
mod new_document;
mod objects;
mod office_export;
mod office_import;
mod optimize;
mod organize_grid;
mod organize_sources;
mod organize_split;
mod organizer;
mod page_click;
mod paint;
mod paragraph;
mod picture;
#[cfg(windows)]
mod print;
mod privacy;
mod reading;
mod recovery;
mod redaction;
mod replace;
#[cfg(windows)]
mod restricted;
mod selection;
#[cfg(windows)]
mod speech;
mod zoom;

use crate::appearance::{self, Palette};
use crate::bookmarks::{BookmarkEdit, BookmarkOperation};
use crate::page_strip::{Facing, Fit, POINT_SCALE, PageStrip};
use crate::page_text::search::SearchOptions;
use crate::page_text::{
    AnnotationGeometry, AnnotationMark, ChoiceField, ChoiceKind, ChoiceSelection, FormField,
    FormValue, PageText, Picture, Selection, TextHighlight, TextSpan,
};
use crate::pdf::links::{Link, Target as LinkTarget, View as DestinationView};
use crate::pdf::{
    self, Edit, Event as PdfEvent, ImageSource, Info, Match, PagePosition, Render, Request, TabId,
};
use crate::review::{Markup, Outline, Review};

const THUMB_WIDTH: i32 = 176;

#[derive(Default)]
pub struct Launch {
    pub files: Vec<PathBuf>,
    pub example: bool,
    pub edit: bool,
    pub single_page: bool,
    pub force_view: bool,
    pub capture: Option<PathBuf>,
    pub theme: Option<ThemePreference>,
}

enum Intent {
    CloseTab,
    Quit,
}

/// Last rendered page and viewport, both in logical points. Use the same
/// reading position across panel changes, resizes and layout switches.
#[derive(Clone, Copy)]
struct PageView {
    index: i32,
    bounds: Rect,
    viewport: Vec2,
}

impl PageView {
    fn adjusted(self, previous: Self, scroll: Vec2, pin_edges: bool) -> Vec2 {
        let anchor = vec2(0.5, 0.25);
        let local = (scroll + anchor * previous.viewport - previous.bounds.min.to_vec2())
            / previous.bounds.size();
        let local = if pin_edges {
            local.clamp(Vec2::ZERO, Vec2::splat(1.))
        } else {
            local
        };
        let mut offset =
            self.bounds.min.to_vec2() + local * self.bounds.size() - anchor * self.viewport;
        if pin_edges {
            // Commands follow the current sheet even in a multi-page overview.
            // Preserve visible leading edges and centre narrower sheets.
            if previous.bounds.top() >= scroll.y - 0.5 {
                offset.y = self.bounds.top() - 20.;
            }
            if previous.bounds.left() >= scroll.x - 0.5 {
                offset.x =
                    self.bounds.left() - ((self.viewport.x - self.bounds.width()) * 0.5).max(20.);
            }
        }
        offset.max(Vec2::ZERO)
    }

    fn zoom_offset(self, bounds: Rect, scroll: Vec2) -> Vec2 {
        Self { bounds, ..self }.adjusted(self, scroll, true)
    }
}

struct Tab {
    id: TabId,
    title: String,
    dirty: bool,
    page: i32,
    fit: Fit,
    history: History,
    pending_place: Option<Place>,
    zoom: f32,
    scroll: Vec2,
    view: Option<PageView>,
    continuous: bool,
    facing: Facing,
}

#[derive(Default, PartialEq)]
enum Panel {
    #[default]
    Pages,
    Outline,
    Comments,
    Search,
    Hidden,
}

struct Capture {
    path: PathBuf,
    started: Instant,
    sent: bool,
}

enum TextTarget {
    Insert(PagePosition),
    Replace {
        object: usize,
        original: String,
        paragraph: Option<Box<paragraph::Draft>>,
    },
    NewComment(PagePosition),
    Reply {
        page: i32,
        revision: u64,
        parent: usize,
    },
    ExistingComment(usize),
    Bookmark {
        rename: Option<(usize, String)>,
    },
    Form {
        widget: usize,
        name: String,
        multiline: bool,
    },
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum PageTool {
    #[default]
    Select,
    Object,
    Field,
    Text,
    Comment,
    Image,
    Mark,
    Snapshot,
    Crop,
    Redact,
    Shape(Outline),
    Markup(Markup),
    Ink,
    MoveAnnotation(usize),
}

enum PageCursor {
    Arrow,
    Text,
    Crosshair,
    Hand,
    ResizeCorner(Align2),
}

const SHAPE_CORNERS: [Align2; 4] = [
    Align2::LEFT_TOP,
    Align2::RIGHT_TOP,
    Align2::LEFT_BOTTOM,
    Align2::RIGHT_BOTTOM,
];

#[derive(Clone, Copy)]
enum AnnotationHandle {
    Shape,
    Ink,
    Corner(Align2),
}

struct AnnotationDrag {
    index: usize,
    handle: AnnotationHandle,
    start: Pos2,
    original: Rect,
    preview: Rect,
}

impl AnnotationDrag {
    fn update(&mut self, pointer: Pos2, page_size: Vec2) {
        let delta = pointer - self.start;
        self.preview = match self.handle {
            AnnotationHandle::Shape | AnnotationHandle::Ink => {
                // An annotation that already extends beyond a page can still move inward.
                let min = (-self.original.min.to_vec2()).min(Vec2::ZERO);
                let max = (Vec2::splat(1.0) - self.original.max.to_vec2()).max(Vec2::ZERO);
                self.original.translate(delta.clamp(min, max))
            }
            AnnotationHandle::Corner(corner) => {
                let position = corner.pos_in_rect(&self.original);
                let fixed = self.original.min + (self.original.max - position);
                let min_size = (Vec2::splat(12.0) / page_size).min(self.original.size());
                let side = |position: f32, fixed: f32, delta: f32, min_size: f32| {
                    if position < fixed {
                        (position + delta)
                            .max(position.min(0.0))
                            .min(fixed - min_size)
                    } else {
                        (position + delta)
                            .min(position.max(1.0))
                            .max(fixed + min_size)
                    }
                };
                Rect::from_two_pos(
                    fixed,
                    pos2(
                        side(position.x, fixed.x, delta.x, min_size.x),
                        side(position.y, fixed.y, delta.y, min_size.y),
                    ),
                )
            }
        };
    }
}

struct TextDraft {
    target: TextTarget,
    value: String,
    focus: bool,
}

fn form_text_id() -> Id {
    Id::new("form-fill-text")
}

struct ChoiceDraft {
    widget: usize,
    name: String,
    field: ChoiceField,
    original: ChoiceSelection,
    opening: bool,
    cursor: Option<(usize, Id)>,
}

enum FormFocus {
    First,
    Field(usize),
}

pub struct Reader {
    tools: document_tools::Tools,
    fullscreen: Option<fullscreen::Session>,
    redactions: Option<redaction::Draft>,
    tx: Sender<Request>,
    rx: Receiver<PdfEvent>,
    #[cfg(windows)]
    window: isize,
    #[cfg(windows)]
    printing: Option<print::Dialog>,
    #[cfg(windows)]
    restricted: Option<restricted::Viewer>,
    info: Option<Info>,
    tabs: Vec<Tab>,
    active_tab: Option<TabId>,
    pending_open: VecDeque<PathBuf>,
    page: i32,
    panel: Panel,
    editing: bool,
    continuous: bool,
    facing: Facing,
    default_continuous: bool,
    force_view: bool,
    library: library::Library,
    marks: marks::Marks,
    recovery: recovery::Recovery,
    page_sizes: Vec<Vec2>,
    strip: Option<PageStrip>,
    zoom_render_at: f64,
    pending_sizes: bool,
    fit: Fit,
    history: History,
    pending_place: Option<Place>,
    zoom: f32,
    zoom_controls: zoom::Controls,
    scroll_offset: Vec2,
    page_view: Option<PageView>,
    reset_scroll: bool,
    restored_scroll: Option<Vec2>,
    textures: HashMap<Render, TextureHandle>,
    pending: HashSet<Render>,
    failed: HashSet<Render>,
    busy: bool,
    status: String,
    error: Option<String>,
    intent: Option<Intent>,
    after_save: Option<Intent>,
    allow_close: bool,
    quit_after_tab_change: bool,
    query: String,
    search_options: SearchOptions,
    results: Option<Vec<Match>>,
    match_count: usize,
    search_marks: Vec<Selection>,
    find: find::State,
    file_search: file_search::State,
    replacement: replace::Replace,
    search_refresh: bool,
    preparing_tab: Option<TabId>,
    comments: comments::State,
    focus_search: bool,
    page_text: HashMap<i32, Option<PageText>>,
    pending_text: Option<i32>,
    pending_link: Option<LinkTarget>,
    website: Option<url::Url>,
    selection: Option<TextSpan>,
    picture: Option<Picture>,
    snapshot_start: Option<Pos2>,
    selecting: Option<selection::Drag>,
    draft: Option<TextDraft>,
    choice_draft: Option<ChoiceDraft>,
    focus_form: Option<FormFocus>,
    focused_field: Option<(Id, i32, usize)>,
    text_style: crate::placed_text::Style,
    paint: paint::ToolColors,
    recoloring: Option<usize>,
    multiline_insert: bool,
    local_font: bool,
    tool: PageTool,
    box_anchor: Option<Pos2>,
    drag_box: Option<Rect>,
    ink_points: Vec<Pos2>,
    selected_annotation: Option<usize>,
    object_tool: objects::ObjectTool,
    annotation_drag: Option<AnnotationDrag>,
    menu_annotation: Option<(usize, bool)>,
    organizer: Option<Box<organizer::Workspace>>,
    page_tools_open: bool,
    designer: designer::Designer,
    paper_dialog: Option<new_document::Dialog>,
    extract_range: Option<(i32, i32)>,
    delete_prompt: bool,
    bookmark_delete: Option<(usize, String)>,
    capture: Option<Capture>,
    theme: ThemePreference,
    theme_changed: bool,
    reading: reading::Settings,
    keyboard: keyboard::Keyboard,
    #[cfg(windows)]
    speech: speech::Speech,
}

impl Reader {
    pub fn new(cc: &eframe::CreationContext<'_>, launch: Launch) -> Self {
        let theme = launch
            .theme
            .or_else(|| appearance::parse(&cc.storage?.get_string(appearance::STORAGE_KEY)?))
            .unwrap_or(ThemePreference::System);
        appearance::configure(&cc.egui_ctx);
        appearance::apply(&cc.egui_ctx, theme);
        let profile = crate::profile_dir(launch.capture.is_some());
        let (tx, rx) = pdf::start(cc.egui_ctx.clone(), profile.clone());
        let mut reader = Self::with_worker(launch, theme, tx, rx);
        reader.library = library::Library::load(profile.as_deref());
        reader.marks = marks::Marks::new(profile.as_deref());
        reader.load_colors(cc.storage);
        reader.reading.load(cc.storage);
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};

            if let Ok(handle) = cc.window_handle()
                && let RawWindowHandle::Win32(handle) = handle.as_raw()
            {
                reader.window = handle.hwnd.get();
            }
        }
        reader
    }

    fn with_worker(
        launch: Launch,
        theme: ThemePreference,
        tx: Sender<Request>,
        rx: Receiver<PdfEvent>,
    ) -> Self {
        let mut reader = Self {
            tools: document_tools::Tools::default(),
            fullscreen: None,
            redactions: None,
            tx,
            rx,
            #[cfg(windows)]
            window: 0,
            #[cfg(windows)]
            printing: None,
            #[cfg(windows)]
            restricted: None,
            info: None,
            tabs: Vec::new(),
            active_tab: None,
            pending_open: launch.files.into(),
            page: 0,
            panel: Panel::Pages,
            editing: launch.edit,
            continuous: !launch.single_page,
            facing: Facing::default(),
            default_continuous: !launch.single_page,
            force_view: launch.force_view,
            library: Default::default(),
            marks: Default::default(),
            recovery: Default::default(),
            page_sizes: Vec::new(),
            strip: None,
            zoom_render_at: 0.0,
            pending_sizes: false,
            fit: Fit::Page,
            history: History::default(),
            pending_place: None,
            zoom: 1.0,
            zoom_controls: Default::default(),
            scroll_offset: Vec2::ZERO,
            page_view: None,
            reset_scroll: false,
            restored_scroll: None,
            textures: HashMap::new(),
            pending: HashSet::new(),
            failed: HashSet::new(),
            busy: false,
            status: String::new(),
            error: None,
            intent: None,
            after_save: None,
            allow_close: false,
            quit_after_tab_change: false,
            query: String::new(),
            search_options: SearchOptions::default(),
            results: None,
            match_count: 0,
            search_marks: Vec::new(),
            find: Default::default(),
            file_search: Default::default(),
            replacement: Default::default(),
            search_refresh: false,
            preparing_tab: None,
            comments: Default::default(),
            focus_search: false,
            page_text: HashMap::new(),
            pending_text: None,
            pending_link: None,
            website: None,
            selecting: None,
            selection: None,
            picture: None,
            snapshot_start: None,
            draft: None,
            choice_draft: None,
            focus_form: None,
            focused_field: None,
            text_style: Default::default(),
            paint: Default::default(),
            recoloring: None,
            multiline_insert: false,
            local_font: false,
            tool: PageTool::Select,
            box_anchor: None,
            drag_box: None,
            ink_points: Vec::new(),
            selected_annotation: None,
            object_tool: Default::default(),
            annotation_drag: None,
            menu_annotation: None,
            organizer: None,
            page_tools_open: false,
            designer: Default::default(),
            paper_dialog: None,
            extract_range: None,
            delete_prompt: false,
            bookmark_delete: None,
            capture: launch.capture.map(|path| Capture {
                path,
                started: Instant::now(),
                sent: false,
            }),
            theme,
            theme_changed: false,
            reading: Default::default(),
            keyboard: Default::default(),
            #[cfg(windows)]
            speech: Default::default(),
        };
        if let Some(path) = reader.pending_open.pop_front() {
            reader.open_document_path(path);
        } else if launch.example {
            reader.request(Request::Example);
        }
        reader
    }

    fn send(&mut self, request: Request) -> bool {
        if self.tx.send(request).is_err() {
            self.error.get_or_insert_with(|| "PDF 引擎未啟動".into());
            return false;
        }
        true
    }

    fn request(&mut self, request: Request) -> bool {
        if self.busy || !self.send(request) {
            return false;
        }
        #[cfg(windows)]
        self.speech.stop();
        self.status.clear();
        self.error = None;
        self.busy = true;
        true
    }

    fn process_events(&mut self, ctx: &Context) {
        while let Ok(event) = self.rx.try_recv() {
            let paper = match &event {
                PdfEvent::ViewDrawn(_, paper, _) => *paper,
                _ => pdf::PaperColors::Original,
            };
            match event {
                PdfEvent::MissingRecent(path) => {
                    self.busy = false;
                    self.library.showing = true;
                    self.error = Some(format!(
                        "找不到「{}」，檔案可能已移動或刪除。可從清單移除紀錄。",
                        file_name(&path)
                    ));
                }
                PdfEvent::Drafts { offers, startup } => {
                    if !startup {
                        self.busy = false;
                    }
                    self.recovery.list(offers);
                }
                PdfEvent::Optimized(reply) => self.optimization_reply(reply),
                PdfEvent::Organized(reply) => self.organizer_reply(ctx, reply),
                PdfEvent::Privacy(reply) => self.privacy_reply(reply),
                PdfEvent::OfficeExported(reply) => self.office_export_reply(reply),
                PdfEvent::OfficeImport(reply) => self.office_import_reply(ctx, reply),
                PdfEvent::Compared(reply) => self.compare_reply(ctx, reply),
                PdfEvent::Checkpointed(id, status) => self.checkpointed(id, status),
                PdfEvent::RecoveryPassword(key, retry) => {
                    self.busy = false;
                    self.recovery.password(key, retry);
                }
                #[cfg(windows)]
                PdfEvent::Signatures(reports, path) => {
                    self.busy = false;
                    if let Some(path) = path {
                        self.status = format!("已建立簽署副本 · {}", path.display());
                    }
                    self.tools.report = Some(reports);
                }
                PdfEvent::PasswordRequired { path, retry } => {
                    self.busy = false;
                    self.file_search.pending_page = None;
                    self.tools.ask_password(path, retry);
                }
                PdfEvent::TabSelected { active, closed } => {
                    self.busy = false;
                    self.select_tab(active, closed);
                    self.finish_file_jump();
                    self.recovered_tab(closed);
                    if std::mem::take(&mut self.quit_after_tab_change) {
                        self.quit(ctx);
                    }
                }
                #[cfg(windows)]
                PdfEvent::OcrLanguages(languages) => self.tools.set_ocr_languages(languages),
                #[cfg(windows)]
                PdfEvent::Recognized(info, first, changed, skipped) => {
                    self.busy = false;
                    self.tools.job = None;
                    self.comments.invalidate();
                    self.replace_info(Some(info));
                    self.navigate(first);
                    self.clear_rendering();
                    self.invalidate_search();
                    self.status = format!(
                        "已辨識 {changed} 頁，略過 {skipped} 頁。可選取文字或按 Ctrl+F 搜尋，儲存後保留文字層。"
                    );
                }
                PdfEvent::FormPreview(preview) => self.preview_form_rules(ctx, *preview),
                PdfEvent::FieldDesign(selection, proposed) => {
                    self.busy = false;
                    if self.editing && self.tool == PageTool::Field {
                        self.open_field_design(selection, proposed);
                    }
                }
                PdfEvent::PictureAccess(page, item, problem) => {
                    self.object_tool.picture_access(page, item, problem);
                }
                PdfEvent::PicturePreview(draft, preview) => {
                    self.receive_picture(ctx, draft, preview)
                }
                PdfEvent::ParagraphPreview(image, lines) => {
                    self.busy = false;
                    if let Some(TextDraft {
                        target:
                            TextTarget::Replace {
                                paragraph: Some(draft),
                                ..
                            },
                        ..
                    }) = &mut self.draft
                    {
                        draft.preview = Some((
                            ctx.load_texture("paragraph", image, TextureOptions::LINEAR),
                            lines,
                        ));
                    }
                }
                PdfEvent::Replacements(plan) => {
                    self.busy = false;
                    self.tools.job = None;
                    if std::mem::take(&mut self.find.pending_preview) {
                        self.replacement.preview = Some(plan);
                    }
                }
                PdfEvent::Comments(list) => {
                    self.busy = false;
                    self.comments.received(list);
                }
                PdfEvent::Updated(info, refresh) => {
                    self.busy = false;
                    let resume = self.replacement_continuation();
                    if let Some(count) = self.replacement.applying.take() {
                        self.replacement.preview = None;
                        self.tools.job = None;
                        self.status = format!("已取代 {count} 筆 · Ctrl+Z 一次復原");
                    }
                    if let Some(choice) = &self.choice_draft {
                        self.focus_form = Some(FormFocus::Field(choice.widget));
                    } else if let Some(TextDraft {
                        target: TextTarget::Form { widget, .. },
                        ..
                    }) = &self.draft
                    {
                        self.focus_form = Some(FormFocus::Field(*widget));
                    }
                    self.draft = None;
                    self.choice_draft = None;
                    self.designer.draft = None;
                    if self.designer.advanced.take().is_some() {
                        self.status = "已套用表單欄位 · F6 填寫 · Ctrl+Z 復原".into();
                    }
                    self.comments.invalidate();
                    self.replace_info(Some(info));
                    let recolored = self.recoloring.take();
                    if let pdf::Refresh::PlacedMark(page, item) = refresh {
                        self.reset_after_edit(pdf::Refresh::Annotated(page));
                        self.placed_mark(page, item);
                    } else {
                        self.reset_after_edit(refresh);
                    }
                    if recolored.is_some() {
                        self.selected_annotation = recolored;
                    }
                    self.invalidate_search();
                    self.find.resume = resume;
                }
                PdfEvent::Saved(info) => {
                    self.busy = false;
                    if self.info.as_ref().and_then(|i| i.path.as_ref()) != info.path.as_ref() {
                        self.remember_position();
                        if let Some(path) = &info.path {
                            self.library.opened(path);
                        }
                    }
                    self.replace_info(Some(info));
                    self.status = "已儲存".into();
                    if let Some(intent) = self.after_save.take() {
                        self.follow(intent, ctx);
                    }
                }
                PdfEvent::Redacted(path, summary) => self.redaction_complete(path, summary),
                PdfEvent::Exported(message, path) => {
                    self.busy = false;
                    self.status = format!("{message} · {}", path.display());
                }
                #[cfg(windows)]
                PdfEvent::PrintPreview(job, result) => {
                    if !job.cancelled()
                        && let Some(dialog) = self.printing.as_mut()
                    {
                        dialog.receive(ctx, result);
                    }
                }
                #[cfg(windows)]
                PdfEvent::Printed(accepted) => {
                    self.busy = false;
                    self.tools.job = None;
                    if accepted {
                        self.printing = None;
                        self.status = "已送出列印工作".into();
                    } else {
                        self.status = "已取消列印".into();
                    }
                }
                PdfEvent::Drawn(key, image) | PdfEvent::ViewDrawn(key, _, image) => {
                    self.pending.remove(&key);
                    if self.reading.paper_for(key) != paper
                        || (key.width != THUMB_WIDTH && !self.includes_page(key.page))
                    {
                        continue;
                    }
                    match image {
                        Ok(image) => {
                            if key.width != THUMB_WIDTH {
                                self.textures.retain(|existing, _| {
                                    existing.width == THUMB_WIDTH || existing.page != key.page
                                });
                            }
                            self.textures.insert(
                                key,
                                ctx.load_texture(
                                    format!("PDF {} @ {}", key.page, key.width),
                                    image,
                                    TextureOptions::LINEAR,
                                ),
                            );
                        }
                        Err(error) => {
                            self.failed.insert(key);
                            if key.width != THUMB_WIDTH {
                                self.error = Some(format!("無法顯示頁面（{error}）"));
                            }
                        }
                    }
                }
                PdfEvent::Matches(query, results) => self.receive_matches(query, results),
                PdfEvent::FileMatches(batch) => self.file_search.receive(batch),
                PdfEvent::CopiedSelection(text) => {
                    self.busy = false;
                    self.copy_result(ctx, text);
                }
                PdfEvent::CopiedImage(source, image) => {
                    self.busy = false;
                    let cancelled = self
                        .tools
                        .job
                        .take()
                        .is_none_or(|(job, ..)| job.cancelled())
                        || ctx.input(|i| i.key_pressed(Key::Escape));
                    if cancelled || !self.access().copy || self.redactions.is_some() {
                        self.status = "已取消複製，剪貼簿未變更".into();
                    } else {
                        let [width, height] = image.size;
                        ctx.copy_image(image);
                        self.status = format!("已複製{} · {width} × {height} 像素", source.label());
                    }
                }
                PdfEvent::Text(text) => {
                    if text.trim().is_empty() {
                        self.status = "這一頁沒有可複製的文字".into();
                    } else {
                        ctx.copy_text(text);
                        self.status = "已複製目前頁面的文字".into();
                    }
                }
                PdfEvent::TextLayer(page, result) => {
                    self.pending_text = None;
                    if self.includes_page(page) {
                        if result.is_err() {
                            self.status = "無法取得本頁的文字".into();
                        }
                        self.page_text.insert(page, result.ok());
                        if page == self.page {
                            self.reading.refresh_column();
                            self.update_search_marks();
                        }
                    }
                }
                PdfEvent::FormFound { field, backwards } => {
                    self.busy = false;
                    if let Some((page, widget)) = field {
                        self.navigate(page);
                        self.focus_form = Some(FormFocus::Field(widget));
                    } else {
                        let direction = if backwards {
                            FocusDirection::Previous
                        } else {
                            FocusDirection::Next
                        };
                        ctx.memory_mut(|memory| memory.move_focus(direction));
                    }
                }
                PdfEvent::PageSizes(sizes) => {
                    self.pending_sizes = false;
                    self.page_sizes = sizes;
                    self.strip = None;
                }
                PdfEvent::Cancelled => {
                    self.office_import_stopped();
                    self.compare_stopped();
                    self.file_search.pending_page = None;
                    self.recoloring = None;
                    self.replacement.applying = None;
                    self.tools.job = None;
                    self.busy = false;
                    self.status = crate::job::Cancelled.to_string();
                }
                PdfEvent::Failure(error) => {
                    self.office_import_stopped();
                    self.compare_stopped();
                    self.file_search.pending_page = None;
                    self.recoloring = None;
                    self.replacement.applying = None;
                    self.object_failure();
                    self.tools.job = None;
                    self.busy = false;
                    self.after_save = None;
                    self.quit_after_tab_change = false;
                    self.recovery.opening = None;
                    if let Some(draft) = &mut self.draft
                        && matches!(draft.target, TextTarget::Form { .. })
                    {
                        // Enter gives up focus while the PDF worker validates.
                        // Return to the original input without losing the draft.
                        draft.focus = true;
                    }
                    self.error = Some(error);
                }
            }
        }
        if self.textures.len() > 96 {
            self.textures
                .retain(|key, _| (key.page - self.page).abs() < 24);
        }
        if self.page_text.len() > 32 {
            self.page_text
                .retain(|page, _| (*page - self.page).abs() < 16);
        }
    }

    fn replace_info(&mut self, info: Option<Info>) {
        #[cfg(windows)]
        {
            self.printing = None;
        }
        if let (Some(id), Some(info)) = (self.active_tab, info.as_ref()) {
            self.recovery.sync_warning(id, &info.backup);
        }
        self.info = info;
    }

    fn select_tab(&mut self, active: Option<(TabId, Info)>, closed: Option<TabId>) {
        self.remember_position();
        if let Some(closed) = closed {
            self.tabs.retain(|tab| tab.id != closed);
        }
        let next_id = active.as_ref().map(|(id, _)| *id);
        if self.active_tab == next_id {
            self.replace_info(active.map(|(_, info)| info));
            if self.find.running.is_some() {
                self.invalidate_search();
            }
            return;
        }
        self.organizer = None;
        self.tools.optimize = None;
        self.tools.office_export = None;
        self.designer.advanced = None;
        self.reading.leave_column();
        let switched = self.keyboard.switching.take();
        self.keyboard = Default::default();
        if let Some(id) = switched
            && Some(id) == next_id
        {
            self.keyboard.wanted = self
                .tabs
                .iter()
                .position(|t| t.id == id)
                .map(FocusTarget::Tab);
        }
        #[cfg(windows)]
        self.speech.close();
        self.comments = Default::default();
        self.marks.dismiss();
        self.tools.privacy = None;
        self.pending_link = None;
        self.website = None;
        self.focus_form = None;
        self.focused_field = None;
        if let Some(info) = &self.info
            && let Some(tab) = self
                .tabs
                .iter_mut()
                .find(|tab| Some(tab.id) == self.active_tab)
        {
            tab.title = document_title(info).to_owned();
            tab.dirty = info.dirty;
            tab.page = self.page;
            tab.fit = self.fit;
            tab.history = std::mem::take(&mut self.history);
            tab.pending_place = self.pending_place.take();
            tab.zoom = self.zoom;
            tab.scroll = self.restored_scroll.unwrap_or(self.scroll_offset);
            tab.view = self.page_view;
            tab.continuous = self.continuous;
            tab.facing = self.facing;
        }
        self.active_tab = next_id;
        self.replace_info(active.map(|(_, info)| info));
        if !self.access().edit {
            self.editing = false;
        }
        self.page = 0;
        self.fit = Fit::Page;
        self.history = History::default();
        self.pending_place = None;
        self.zoom_controls = Default::default();
        self.zoom = 1.0;
        self.page_view = None;
        self.restored_scroll = None;
        self.reset_scroll = true;
        let mut resume = None;
        if let Some(id) = self.active_tab
            && let Some(info) = &self.info
        {
            if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
                self.page = tab.page.clamp(0, info.pages - 1);
                self.fit = tab.fit;
                self.history = std::mem::take(&mut tab.history);
                self.pending_place = tab.pending_place.take();
                self.zoom = tab.zoom;
                self.continuous = tab.continuous;
                self.facing = tab.facing;
                self.restored_scroll = Some(tab.scroll);
                self.page_view = tab.view;
            } else {
                if info.dirty && info.path.is_none() && info.access.edit {
                    self.editing = true;
                    self.page_tools_open = false;
                    self.panel = Panel::Pages;
                }
                self.continuous = self.default_continuous;
                self.facing = Facing::default();
                if let Some(path) = &info.path {
                    resume = self.library.opened(path);
                }
                self.tabs.push(Tab {
                    id,
                    title: document_title(info).to_owned(),
                    dirty: info.dirty,
                    page: 0,
                    fit: Fit::Page,
                    history: History::default(),
                    pending_place: None,
                    zoom: 1.0,
                    scroll: Vec2::ZERO,
                    view: None,
                    continuous: self.continuous,
                    facing: self.facing,
                });
            }
        }
        self.draft = None;
        self.set_tool(PageTool::Select);
        self.replacement = Default::default();
        self.query.clear();
        self.reset_search();
        self.clear_rendering();
        if let Some(mut place) = resume {
            if self.force_view {
                place.continuous = self.default_continuous;
                place.facing = Facing::default();
            }
            self.restore_place(place);
        }
    }

    fn clear_rendering(&mut self) {
        self.invalidate_rendering(pdf::Refresh::Layout);
    }

    fn invalidate_rendering(&mut self, refresh: pdf::Refresh) {
        self.keyboard.caret = None;
        #[cfg(windows)]
        self.speech.stop();
        self.reading.refresh_column();
        self.picture = None;
        self.snapshot_start = None;
        self.menu_annotation = None;
        self.object_tool = Default::default();
        self.selected_annotation = None;
        self.annotation_drag = None;
        if let pdf::Refresh::Annotated(page) = refresh {
            self.page_text.remove(&page);
            self.textures.retain(|key, _| key.page != page);
        } else {
            self.page_text.clear();
            self.textures.clear();
        }
        if matches!(refresh, pdf::Refresh::Layout | pdf::Refresh::Navigate(_)) {
            self.page_sizes.clear();
            self.strip = None;
            self.pending_sizes = false;
        }
        self.pending_text = None;
        self.zoom_render_at = 0.0;
        self.selecting = None;
        self.selection = None;
        self.search_marks.clear();
        self.pending.clear();
        self.failed.clear();
    }

    fn count(&self) -> i32 {
        self.info.as_ref().map_or(0, |info| info.pages)
    }

    fn dirty(&self) -> bool {
        self.info.as_ref().is_some_and(|info| info.dirty)
    }

    fn navigate(&mut self, page: i32) {
        if (0..self.count()).contains(&page) && (page != self.page || self.find.reveal) {
            self.remember_jump();
        }
        self.pending_place = None;
        self.restored_scroll = None;
        self.selection = None;
        self.focus_page(page);
        self.reset_scroll = true;
        self.set_tool(if self.redactions.is_some() {
            PageTool::Redact
        } else if self.editing && self.tool == PageTool::Field {
            PageTool::Field
        } else {
            PageTool::Select
        });
    }

    fn focus_page(&mut self, page: i32) {
        let last = (self.count() - 1).max(0);
        let page = page.clamp(0, last);
        if page != self.page {
            self.cancel_box_drag();
            self.keyboard.page_changed();
            #[cfg(windows)]
            self.speech.changing_page(page);
            self.reading.refresh_column();
            self.page = page;
            self.picture = None;
            self.snapshot_start = None;
            if !(self.continuous || self.facing.enabled)
                || !self.selection.is_some_and(|s| s.pages().contains(&page))
            {
                self.selection = None;
            }
            self.menu_annotation = None;
            self.object_tool = Default::default();
            self.selected_annotation = None;
            self.annotation_drag = None;
            if !self.continuous {
                self.page_text.retain(|index, _| index.abs_diff(page) <= 2);
                self.retain_nearby(self.facing.row(page as usize, self.count() as usize));
            }
            self.update_search_marks();
        }
    }

    fn choose_file(&mut self) {
        if !self.busy
            && let Some(file) = rfd::FileDialog::new()
                .add_filter("PDF", &["pdf"])
                .add_filter("Office 文件轉 PDF", &["docx", "xlsx", "pptx"])
                .pick_file()
        {
            self.open_document_path(file);
        }
    }

    fn choose_images(&mut self) {
        if !self.busy
            && let Some(paths) = rfd::FileDialog::new()
                .add_filter("PNG / JPEG", &["png", "jpg", "jpeg"])
                .pick_files()
            && !paths.is_empty()
        {
            self.request(Request::FromImages(paths));
        }
    }

    fn save(&mut self, as_new: bool) -> bool {
        if self.busy || self.info.is_none() || (!as_new && self.access().read_only()) {
            return false;
        }
        let current = self.info.as_ref().and_then(|info| info.path.clone());
        let path = if as_new || current.is_none() {
            let mut dialog = rfd::FileDialog::new().add_filter("PDF", &["pdf"]);
            if let Some(recovered) = self.info.as_ref().and_then(|i| i.recovered.as_ref()) {
                let (folder, name) = recovered.suggested_copy();
                if let Some(folder) = folder {
                    dialog = dialog.set_directory(folder);
                }
                dialog = dialog.set_file_name(name);
            } else {
                dialog = dialog.set_file_name(current.as_deref().map_or("RDF.pdf", file_name));
            }
            dialog.save_file().map(|path| {
                if path.extension().is_none() {
                    path.with_extension("pdf")
                } else {
                    path
                }
            })
        } else {
            current
        };
        path.is_some_and(|path| self.request(Request::Save(path)))
    }

    fn close_tab(&mut self) {
        if self.busy || self.info.is_none() {
            return;
        }
        #[cfg(windows)]
        self.speech.stop();
        if self.dirty() {
            self.intent = Some(Intent::CloseTab);
        } else {
            self.request(Request::CloseTab);
        }
    }

    fn follow(&mut self, intent: Intent, ctx: &Context) {
        match intent {
            Intent::CloseTab => {
                self.request(Request::CloseTab);
            }
            Intent::Quit => self.quit(ctx),
        }
    }

    fn quit(&mut self, ctx: &Context) {
        #[cfg(windows)]
        self.speech.stop();
        if self.dirty() {
            self.intent = Some(Intent::Quit);
        } else if let Some(tab) = self
            .tabs
            .iter()
            .find(|tab| Some(tab.id) != self.active_tab && tab.dirty)
        {
            self.quit_after_tab_change = self.request(Request::SelectTab(tab.id));
        } else {
            self.allow_close = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn shortcuts(&mut self, ctx: &Context) {
        if ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        if self.cancel_zoom_entry(ctx) {
            return;
        }
        #[cfg(windows)]
        if self.speech_control_keys(ctx) {
            return;
        }
        if self.fullscreen_keys(ctx) {
            return;
        }
        let key = |key| ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND, key));
        if key(Key::N) {
            self.start_paper(false);
            return;
        }
        if ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::O)) {
            self.open_organizer(organizer::Mode::Reorder);
            return;
        }
        if key(Key::O) {
            self.choose_file();
        }
        if key(Key::W) {
            self.close_tab();
            return;
        }
        if ctx.input_mut(|input| input.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::S)) {
            self.save(true);
        } else if key(Key::S) {
            self.save(false);
        }
        if self.info.is_none() || self.busy {
            return;
        }
        if self.reading_keys(ctx) {
            return;
        }
        #[cfg(windows)]
        if self.speech_shortcuts(ctx) {
            return;
        }
        if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::F6)) && self.has_fields() {
            self.reading.leave_column();
            self.set_tool(PageTool::Select);
            self.focus_form = Some(FormFocus::First);
            return;
        }
        if !self.reading.single_column() && self.advance_form_page(ctx) {
            return;
        }
        #[cfg(windows)]
        if key(Key::P) {
            self.print();
            return;
        }
        if key(Key::H) {
            self.reading.leave_column();
            self.open_replace();
            return;
        }
        if key(Key::F) {
            self.keyboard.caret = None;
            self.panel = Panel::Search;
            self.focus_search = true;
            return;
        }
        let back = ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::F3));
        if back || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F3)) {
            self.panel = Panel::Search;
            if self.query.trim().is_empty() {
                self.focus_search = true;
            } else {
                self.step_match(back);
            }
            return;
        }
        if self.tool == PageTool::Mark
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.set_tool(PageTool::Select);
            self.status.clear();
            return;
        }
        if self.tool == PageTool::Snapshot
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.cancel_snapshot();
            return;
        }
        if self.panel == Panel::Search
            && !Popup::is_any_open(ctx)
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.reset_search();
            self.panel = Panel::Pages;
            return;
        }
        // Keyboard activation of a toolbar button leaves that button focused.
        // Only a text editor should reserve Insert, undo and zoom shortcuts.
        let typing = ctx.wants_keyboard_input()
            && ctx
                .memory(|m| m.focused())
                .is_some_and(|id| TextEdit::load_state(ctx, id).is_some());
        if self.reading.single_column() {
            self.column_shortcuts(ctx, typing);
            return;
        }
        if !typing && !Popup::is_any_open(ctx) {
            let copy = ctx.input(|i| {
                i.events
                    .iter()
                    .any(|event| matches!(event, egui::Event::Copy))
            });
            // egui-winit maps Ctrl+Shift+C to Copy, too.
            if ctx.input_mut(|i| {
                i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::C)
                    || (copy && i.modifiers.command && i.modifiers.shift)
            }) {
                self.toggle_snapshot();
                return;
            }
            if self.navigation_keys(ctx) {
                return;
            }
            if self.tool == PageTool::Field
                && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Insert))
            {
                self.insert_field();
                return;
            }
            if self.tool == PageTool::Object && self.object_keys(ctx) {
                return;
            }
            if self.editing
                && let Some(mark) = self.selected_mark()
                && mark.editable
                && ctx.input(|i| i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace))
            {
                self.request(Request::Edit(self.page, Edit::RemoveAnnotation(mark.index)));
                return;
            }
            if key(Key::A) {
                self.set_tool(PageTool::Select);
                self.selection = self.active_text().and_then(|page| {
                    Some(TextSpan::single(
                        self.page,
                        Selection {
                            anchor: page.glyphs.iter().position(|g| g.bounds.is_some())?,
                            end: page.glyphs.iter().rposition(|g| g.bounds.is_some())?,
                        },
                    ))
                });
                if self.selection.is_none() {
                    self.report_no_text();
                }
            }
            if copy || key(Key::C) {
                if self.selection.is_some() {
                    self.copy_selection(ctx);
                } else if let Some(picture) = self.selected_picture() {
                    self.request_image(ImageSource::Picture(picture));
                }
            }
            if ctx.input(|input| input.key_pressed(Key::Escape)) {
                self.selection = None;
                self.set_tool(PageTool::Select);
            }
            if key(Key::Plus) || key(Key::Equals) {
                self.zoom_by(1.25);
            } else if key(Key::Minus) {
                self.zoom_by(0.8);
            } else if key(Key::Num1) {
                self.zoom_to(1.);
            } else if key(Key::Num0) {
                self.fit_page();
            }
            if ctx
                .input_mut(|input| input.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z))
                || key(Key::Y)
            {
                self.request(Request::Redo);
            } else if key(Key::Z) {
                self.request(Request::Undo);
            }
            if ctx.input(|input| input.key_pressed(Key::PageDown)) {
                self.turn_row(true);
            }
            if ctx.input(|input| input.key_pressed(Key::PageUp)) {
                self.turn_row(false);
            }
        }
    }

    fn advance_form_page(&mut self, ctx: &Context) -> bool {
        let Some((id, page, widget)) = self.focused_field else {
            return false;
        };
        if !ctx.memory(|memory| memory.has_focus(id)) {
            return false;
        }
        let Some(backwards) = ctx.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::Key {
                    key: Key::Tab,
                    pressed: true,
                    modifiers,
                    ..
                } if *modifiers == Modifiers::NONE || *modifiers == Modifiers::SHIFT => {
                    Some(modifiers.shift)
                }
                _ => None,
            })
        }) else {
            return false;
        };
        let boundary = self
            .page_text
            .get(&page)
            .and_then(Option::as_ref)
            .and_then(|layer| {
                if backwards {
                    layer.fields.first()
                } else {
                    layer.fields.last()
                }
            });
        let more_pages = if backwards {
            page > 0
        } else {
            page + 1 < self.count()
        };
        if more_pages
            && boundary.is_some_and(|field| field.index == widget)
            && self.request(Request::FindForm { page, backwards })
        {
            ctx.memory_mut(|memory| memory.move_focus(FocusDirection::None));
            return true;
        }
        false
    }

    fn toolbar(&mut self, ctx: &Context) {
        let colors = Palette::current(ctx);
        TopBottomPanel::top("command_bar")
            .frame(surface(colors.surface, 12, colors.border))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (logo, _) = ui.allocate_exact_size(vec2(42.0, 34.0), Sense::hover());
                    ui.painter().rect_filled(logo, 5.0, colors.action);
                    ui.painter().text(
                        logo.center(),
                        Align2::CENTER_CENTER,
                        "RDF",
                        FontId::proportional(14.0),
                        Color32::WHITE,
                    );
                    ui.add_space(4.0);
                    if self.redactions.is_some() {
                        self.redaction_bar(ui, colors);
                        return;
                    }
                    if self.count() > 0 && ctx.content_rect().width() < 750. {
                        ui.spacing_mut().button_padding.x = 7.;
                        ui.spacing_mut().item_spacing.x = 5.;
                    }
                    if self.count() > 0
                        && ui
                            .add_enabled(!self.busy, button("開啟 PDF"))
                            .on_hover_text("Ctrl+O")
                            .clicked()
                    {
                        self.choose_file();
                    }
                    if self.count() > 0 {
                        if ui
                            .add_enabled(!self.busy && !self.access().read_only(), button("儲存"))
                            .on_hover_text("Ctrl+S")
                            .clicked()
                        {
                            self.save(false);
                        }
                        ui.menu_button("檔案", |ui| {
                            if ctx.content_rect().height() < 520. {
                                ui.spacing_mut().item_spacing.y = 5.;
                            }
                            self.library_button(ui, true);
                            self.recovery_button(ui, true);
                            ui.separator();
                            if ui
                                .add_enabled(!self.busy, button("新增空白 PDF"))
                                .on_hover_text("Ctrl+N")
                                .clicked()
                            {
                                ui.close();
                                self.start_paper(false);
                            }
                            #[cfg(windows)]
                            if ui
                                .add_enabled(!self.busy && self.access().print, button("列印預覽…"))
                                .on_hover_text("Ctrl+P")
                                .clicked()
                            {
                                ui.close();
                                self.print();
                            }
                            #[cfg(windows)]
                            if ui
                                .add_enabled(!self.busy && self.access().print, button("直接列印…"))
                                .on_hover_text("直接開啟 Windows 一般列印對話方塊")
                                .clicked()
                            {
                                ui.close();
                                self.request(Request::Print {
                                    owner: self.window,
                                    current: self.page,
                                });
                            }
                            if ui.add_enabled(!self.busy, button("另存新檔")).clicked() {
                                ui.close();
                                self.save(true);
                            }
                            if ui.add_enabled(!self.busy, button("開啟範例")).clicked() {
                                ui.close();
                                self.request(Request::Example);
                            }
                            if ui
                                .add_enabled(!self.busy, button("從圖片建立 PDF"))
                                .clicked()
                            {
                                ui.close();
                                self.choose_images();
                            }
                            self.office_import_button(ui);
                            self.compare_button(ui);
                            #[cfg(windows)]
                            self.restricted_button(ui, true);
                        });
                        ui.separator();
                        if ui.selectable_label(!self.editing, "閱讀").clicked() {
                            self.editing = false;
                            self.set_tool(PageTool::Select);
                        }
                        if ui
                            .add_enabled(
                                self.access().edit,
                                Button::selectable(self.editing, "編輯"),
                            )
                            .clicked()
                        {
                            self.reading.leave_column();
                            self.editing = true;
                        }
                        let label = if ctx.content_rect().width() < 750.0 {
                            "整理"
                        } else {
                            "整理頁面"
                        };
                        if ui
                            .add_enabled(self.can_organize(), button(label))
                            .on_hover_text("重排、合併或分割頁面 · Ctrl+Shift+O")
                            .on_disabled_hover_text(
                                "請先關閉對話框，受保護或已簽署的文件不支援整理",
                            )
                            .clicked()
                        {
                            self.open_organizer(organizer::Mode::Reorder);
                        }
                        self.tools_menu(ui);
                    }
                    if self.count() == 0 {
                        ui.menu_button("檔案", |ui| {
                            if ui.add_enabled(!self.busy, button("開啟 PDF")).clicked() {
                                ui.close();
                                self.choose_file();
                            }
                            self.office_import_button(ui);
                            self.compare_button(ui);
                            #[cfg(windows)]
                            self.restricted_button(ui, true);
                        });
                        #[cfg(windows)]
                        self.restricted_button(ui, false);
                        self.library_button(ui, false);
                        self.recovery_button(ui, false);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.menu_button("外觀", |ui| {
                            for (theme, label) in appearance::CHOICES {
                                if ui.selectable_label(self.theme == theme, label).clicked() {
                                    self.theme = theme;
                                    self.theme_changed = true;
                                    appearance::apply(ctx, theme);
                                    ui.close();
                                }
                            }
                            self.reading_options(ui);
                        });
                        if self.count() > 0
                            && ui.available_width() >= 53.0
                            && ui.button("搜尋").on_hover_text("Ctrl+F").clicked()
                        {
                            self.panel = Panel::Search;
                            self.focus_search = true;
                        }
                    });
                });
            });
        if self.redactions.is_none() {
            self.tab_bar(ctx);
        }
        if self.count() > 0 {
            TopBottomPanel::top("document_bar")
                .frame(surface(colors.surface, 12, colors.border))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui.available_width() < 680. {
                            ui.spacing_mut().button_padding.x = 6.;
                            ui.spacing_mut().item_spacing.x = 4.;
                        }
                        if ui
                            .button(if self.panel == Panel::Hidden {
                                "顯示頁面"
                            } else {
                                "收合側欄"
                            })
                            .clicked()
                        {
                            self.panel = if self.panel == Panel::Hidden {
                                Panel::Pages
                            } else {
                                Panel::Hidden
                            };
                        }
                        let show_history = ui.available_width() > 790. && self.redactions.is_none();
                        if show_history {
                            ui.separator();
                            self.travel_buttons(ui, false);
                        }
                        ui.separator();
                        if ui.add_enabled(self.page > 0, button("上一頁")).clicked() {
                            self.navigate(self.page - 1);
                        }
                        let mut page_number = self.page + 1;
                        let count = self.count();
                        self.keyboard.prepare_page_input(ui);
                        let input = ui
                            .add(
                                DragValue::new(&mut page_number)
                                    .range(1..=count)
                                    .speed(0.1)
                                    .update_while_editing(false),
                            )
                            .on_hover_text("前往頁碼 · Ctrl+G");
                        keyboard::named(&input, "前往頁碼", "Ctrl+G");
                        if input.changed() {
                            self.navigate(page_number - 1);
                        }
                        if input.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
                            self.reading_focus();
                        }
                        ui.label(RichText::new(format!("/ {count}")).color(colors.muted));
                        if ui
                            .add_enabled(self.page + 1 < count, button("下一頁"))
                            .clicked()
                        {
                            self.navigate(self.page + 1);
                        }
                        ui.separator();
                        if self.reading.single_column() {
                            self.column_controls(ui);
                            return;
                        }
                        self.zoom_toolbar(ui);
                        let inline_fit = ui.available_width() >= 168.;
                        if inline_fit {
                            self.fit_buttons(ui, false);
                        }
                        ui.menu_button("檢視", |ui| {
                            if !inline_fit {
                                self.fit_buttons(ui, true);
                                ui.separator();
                            }
                            if !show_history && self.redactions.is_none() {
                                self.travel_buttons(ui, true);
                                ui.separator();
                            }
                            if ui
                                .add_enabled(
                                    self.has_fields() && !self.busy,
                                    button("前往表單欄位"),
                                )
                                .on_hover_text("F6 · Tab 或 Shift+Tab 切換欄位")
                                .clicked()
                            {
                                self.set_tool(PageTool::Select);
                                self.focus_form = Some(FormFocus::First);
                                ui.close();
                            }
                            ui.horizontal(|ui| {
                                self.column_button(ui);
                                #[cfg(windows)]
                                self.speech_button(ui, true);
                                self.caret_button(ui);
                            });
                            self.reading_menu(ui);
                            if ui
                                .add_enabled(
                                    !self.busy && self.redactions.is_none(),
                                    button("全螢幕閱讀"),
                                )
                                .on_hover_text("F11 或 Ctrl+L · Esc 返回")
                                .clicked()
                            {
                                ui.close();
                                self.enter_fullscreen(ctx);
                            }
                            ui.separator();
                            self.image_menu(ui);
                        });
                        if !self.busy
                            && self.redactions.is_none()
                            && self.access().copy
                            && ui.available_width() >= 112.0
                            && ui
                                .button(
                                    if self.selected_picture().is_some() && self.selection.is_none()
                                    {
                                        "複製圖片"
                                    } else if self.selection.is_some() {
                                        "複製所選文字"
                                    } else {
                                        "複製本頁文字"
                                    },
                                )
                                .clicked()
                        {
                            if self.selection.is_some() {
                                self.copy_selection(ctx);
                            } else if let Some(picture) = self.selected_picture() {
                                self.request_image(ImageSource::Picture(picture));
                            } else {
                                self.send(Request::CopyText(self.page));
                            }
                        }
                    });
                });
        }
    }

    fn tab_bar(&mut self, ctx: &Context) {
        if self.tabs.is_empty() {
            return;
        }
        let colors = Palette::current(ctx);
        let mut selected = None;
        let mut close = false;
        TopBottomPanel::top("document_tabs")
            .frame(surface(colors.workspace, 7, colors.border))
            .show(ctx, |ui| {
                ScrollArea::horizontal().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (index, tab) in self.tabs.iter().enumerate() {
                            let active = Some(tab.id) == self.active_tab;
                            let (title, dirty) = if active && let Some(info) = &self.info {
                                (document_title(info), info.dirty)
                            } else {
                                (tab.title.as_str(), tab.dirty)
                            };
                            let warning = self.recovery.warning(tab.id).filter(|_| dirty);
                            let label = if warning.is_some() {
                                format!("! 暫存失敗 · {title}")
                            } else if dirty {
                                format!("● {title}")
                            } else {
                                title.to_owned()
                            };
                            let response = ui
                                .add_enabled_ui(!self.busy, |ui| {
                                    ui.add_sized(
                                        vec2(166.0, 25.0),
                                        Button::selectable(active, label).truncate(),
                                    )
                                    .on_hover_text(
                                        if let Some(warning) = warning {
                                            warning.to_owned()
                                        } else if dirty {
                                            format!("{title} · 未儲存")
                                        } else {
                                            title.to_owned()
                                        },
                                    )
                                })
                                .inner;
                            self.keyboard.tab(
                                &response,
                                index,
                                self.tabs.len(),
                                title,
                                dirty,
                                active,
                            );
                            if response.clicked() && !active {
                                selected = Some(tab.id);
                            }
                            if active {
                                if self.reset_scroll {
                                    response.scroll_to_me(None);
                                }
                                let close_tab = ui
                                    .add_enabled(!self.busy, button("×"))
                                    .on_hover_text("關閉目前分頁（Ctrl+W）");
                                keyboard::named(
                                    &close_tab,
                                    &format!("關閉分頁 · {title}"),
                                    "Ctrl+W",
                                );
                                close |= close_tab.clicked();
                            }
                        }
                    });
                });
            });
        if close {
            self.close_tab();
        } else if let Some(id) = selected {
            self.request(Request::SelectTab(id));
        }
    }

    fn fit_page(&mut self) {
        self.fit = Fit::Page;
        self.pending_place = None;
        self.restored_scroll = None;
        self.zoom_controls = Default::default();
        self.zoom = 1.0;
        self.reset_scroll = true;
    }

    fn footer(&mut self, ctx: &Context) {
        let modal_status = self.recovery.showing || self.library.showing;
        if self.info.is_none() && (modal_status || (!self.busy && self.error.is_none())) {
            return;
        }
        let colors = Palette::current(ctx);
        TopBottomPanel::bottom("footer")
            .frame(surface(colors.surface, 10, colors.border))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let access = self.access();
                    if access.signed {
                        ui.label(RichText::new("已簽署 · 唯讀").color(colors.accent));
                        #[cfg(windows)]
                        if !access.protected
                            && ui.add_enabled(!self.busy, button("驗證簽章")).clicked()
                        {
                            self.request(Request::VerifySignatures);
                        }
                        ui.separator();
                    }
                    if access.protected {
                        let label = if access.read_only() {
                            "密碼保護 · 唯讀"
                        } else if !access.edit {
                            "密碼保護 · 僅限填表"
                        } else {
                            "密碼保護"
                        };
                        ui.label(RichText::new(label).color(colors.accent))
                            .on_hover_text("保留原始文件的密碼及權限");
                        ui.separator();
                    }
                    self.backup_status(ui, colors);
                    #[cfg(windows)]
                    if self.offer_ocr() {
                        if ui
                            .add(primary("辨識本頁文字 (OCR)", colors))
                            .on_hover_text("在本機辨識掃描圖片，加入可選取、搜尋及複製的文字。")
                            .clicked()
                        {
                            self.start_ocr();
                        }
                        ui.separator();
                    }
                    if self.busy {
                        ui.spinner();
                        ui.label("處理中");
                    } else if let Some(error) = &self.error
                        && !modal_status
                        && self.draft.is_none()
                        && self.choice_draft.is_none()
                        && self.designer.draft.is_none()
                    {
                        ui.add(Label::new(RichText::new(error).color(colors.error)).truncate())
                            .on_hover_text(error);
                    } else if self.tool == PageTool::Snapshot {
                        ui.add(Label::new("拖曳框選快照，放開即複製 · Esc 取消").truncate());
                    } else if self.picture.is_some() && self.status.is_empty() {
                        ui.label("已選取圖片 · 按 Ctrl+C 複製");
                    } else if !self.status.is_empty() {
                        ui.add(Label::new(&self.status).truncate())
                            .on_hover_text(&self.status);
                    } else if self.redactions.is_some() {
                        ui.label("拖曳框選遮蔽範圍。匯出副本會保留原檔。");
                    } else if let Some(info) = &self.info {
                        let name = document_title(info);
                        ui.add(Label::new(RichText::new(name).color(colors.muted)).truncate());
                    }
                });
            });
    }

    fn sidebar(&mut self, ctx: &Context) -> Option<Render> {
        if self.panel == Panel::Hidden || self.count() == 0 {
            return None;
        }
        let mut thumbnail = None;
        let colors = Palette::current(ctx);
        SidePanel::left("pages")
            .resizable(false)
            .show_separator_line(false)
            .exact_width(match self.panel {
                Panel::Pages => 148.,
                Panel::Comments => 278.,
                _ => 218.,
            })
            .frame(surface(colors.sidebar, 12, colors.border))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().button_padding.x = 3.;
                    ui.spacing_mut().item_spacing.x = 3.;
                    for (tab, label) in [
                        (Panel::Pages, "頁面"),
                        (Panel::Outline, "目錄"),
                        (Panel::Comments, "批註"),
                    ] {
                        let response =
                            ui.selectable_label(self.panel == tab, RichText::new(label).size(15.));
                        let response = match tab {
                            Panel::Pages => {
                                keyboard::named(&response, "頁面縮圖", "F4");
                                response.on_hover_text("頁面縮圖 · F4")
                            }
                            Panel::Outline => {
                                keyboard::named(&response, "文件目錄", "F5");
                                response.on_hover_text("文件目錄 · F5")
                            }
                            _ => response,
                        };
                        if response.clicked() {
                            self.panel = tab;
                        }
                    }
                });
                ui.separator();
                match self.panel {
                    Panel::Pages => thumbnail = self.thumbnails(ui),
                    Panel::Search => self.search_panel(ui),
                    Panel::Outline => self.outline(ui),
                    Panel::Comments => self.comments_panel(ui),
                    Panel::Hidden => {}
                }
            });
        thumbnail
    }

    fn outline(&mut self, ui: &mut Ui) {
        let Some(info) = &self.info else {
            return;
        };
        let mut target = None;
        let mut rename = None;
        let mut operation = None;
        let shown = comments::bookmark_filter(ui, &mut self.comments.outline, info);
        self.keyboard.bookmarks = shown
            .iter()
            .filter(|&&pos| info.outline[pos].page.is_some())
            .count();
        let mut row = 0;
        let add = self.editing && ui.add_enabled(!self.busy, button("新增本頁書籤")).clicked();
        ScrollArea::vertical()
            .id_salt("pdf_outline")
            .animated(false)
            .show(ui, |ui| {
                if self.keyboard.bookmarks == 0 {
                    let message = if info.outline.is_empty() {
                        "此文件沒有內嵌目錄"
                    } else {
                        "沒有可導覽的書籤"
                    };
                    let empty = ui.add(
                        Label::new(message)
                            .selectable(false)
                            .sense(Sense::focusable_noninteractive()),
                    );
                    keyboard::named(&empty, message, "");
                    self.keyboard.track(&empty, FocusTarget::Bookmark(0));
                }
                for position in shown {
                    let item = &info.outline[position];
                    ui.push_id(item.index, |ui| {
                        ui.horizontal(|ui| {
                            ui.add_space((item.depth as f32 * 13.0).min(54.0));
                            if self.editing {
                                ui.add_enabled_ui(!self.busy, |ui| {
                                    let options = ui
                                        .button("...")
                                        .on_hover_text(format!("{} · 書籤選項", item.title));
                                    options.widget_info(|| {
                                        WidgetInfo::labeled(
                                            WidgetType::Button,
                                            !self.busy,
                                            format!("{} · 書籤選項", item.title),
                                        )
                                    });
                                    Popup::menu(&options).show(|ui| {
                                        let has_previous = info.outline[..position]
                                            .iter()
                                            .rev()
                                            .take_while(|other| other.depth >= item.depth)
                                            .any(|other| other.parent == item.parent);
                                        let has_next = info.outline[position + 1..]
                                            .iter()
                                            .take_while(|other| other.depth >= item.depth)
                                            .any(|other| other.parent == item.parent);
                                        if ui.button("重新命名").clicked() {
                                            rename = Some((item.index, item.title.clone()));
                                            ui.close();
                                        }
                                        for (command, label, enabled) in [
                                            (BookmarkOperation::Up, "上移", has_previous),
                                            (BookmarkOperation::Down, "下移", has_next),
                                            (
                                                BookmarkOperation::Indent,
                                                "移入上一個書籤",
                                                has_previous,
                                            ),
                                            (
                                                BookmarkOperation::Outdent,
                                                "移出上層書籤",
                                                item.parent.is_some(),
                                            ),
                                            (
                                                BookmarkOperation::SetDestination,
                                                "連結至目前頁面",
                                                item.page != Some(self.page),
                                            ),
                                            (BookmarkOperation::Remove, "刪除書籤", true),
                                        ] {
                                            if ui.add_enabled(enabled, Button::new(label)).clicked()
                                            {
                                                operation =
                                                    Some((item.index, item.title.clone(), command));
                                                ui.close();
                                            }
                                        }
                                    });
                                });
                            }
                            if let Some(page) = item.page {
                                let response = ui
                                    .add(Button::new(&item.title).frame(false).truncate())
                                    .on_hover_text(format!("{} · 第 {} 頁", item.title, page + 1));
                                self.keyboard.track(&response, FocusTarget::Bookmark(row));
                                keyboard::named(
                                    &response,
                                    &format!(
                                        "{} · 第 {} 頁 · 第 {} 層",
                                        item.title,
                                        page + 1,
                                        item.depth + 1
                                    ),
                                    "",
                                );
                                row += 1;
                                if response.clicked() {
                                    target = Some(page);
                                }
                            } else {
                                ui.add(Label::new(&item.title).truncate())
                                    .on_hover_text(&item.title);
                            }
                        })
                    });
                }
            });
        if add || rename.is_some() {
            let value = rename
                .as_ref()
                .map_or_else(String::new, |(_, title)| title.clone());
            self.draft = Some(TextDraft {
                target: TextTarget::Bookmark { rename },
                value,
                focus: true,
            });
        }
        if let Some(page) = target {
            self.navigate(page);
        }
        if let Some((index, original, operation)) = operation {
            if matches!(operation, BookmarkOperation::Remove) {
                self.bookmark_delete = Some((index, original));
            } else {
                self.edit_bookmark(index, original, operation);
            }
        }
    }

    fn edit_bookmark(&mut self, index: usize, original: String, operation: BookmarkOperation) {
        self.request(Request::Edit(
            self.page,
            Edit::Bookmark(BookmarkEdit::Update {
                index,
                original,
                operation,
            }),
        ));
    }

    fn thumbnails(&mut self, ui: &mut Ui) -> Option<Render> {
        const HEIGHT: f32 = 143.;
        let mut next = None;
        let colors = Palette::current(ui.ctx());
        let width = ui.available_width();
        let count = self.count() as usize;
        let stride = HEIGHT + ui.spacing().item_spacing.y;
        let turn = self.keyboard.take_thumbnail_reveal();
        let mut scroll = ScrollArea::vertical().id_salt("thumbnails").animated(!turn);
        if let Some(FocusTarget::Thumbnail(row)) = self.keyboard.wanted {
            scroll = scroll.vertical_scroll_offset((row as f32 * stride - 12.).max(0.));
        }
        scroll.show_rows(ui, HEIGHT, count, |ui, rows| {
            if turn {
                // The user may have scrolled far past this virtual row.
                // Reveal its bounds without giving it the passage's focus.
                let y = (self.page as f32 - rows.start as f32) * stride;
                let top = ui.max_rect().min + vec2(0., y);
                ui.scroll_to_rect(Rect::from_min_size(top, vec2(width, HEIGHT)), None);
            }
            for page in rows {
                let page = page as i32;
                let key = Render {
                    page,
                    width: THUMB_WIDTH,
                };
                let dragging_allowed = self.editing && !self.busy;
                let (area, response) = ui.allocate_exact_size(
                    vec2(width, HEIGHT),
                    if dragging_allowed {
                        Sense::click_and_drag()
                    } else {
                        Sense::click()
                    },
                );
                response.widget_info(|| {
                    WidgetInfo::labeled(WidgetType::Button, true, format!("第 {} 頁", page + 1))
                });
                let selected = self.page == page;
                self.keyboard
                    .track(&response, FocusTarget::Thumbnail(page as usize));
                ui.ctx()
                    .accesskit_node_builder(response.id, |node| node.set_selected(selected));
                let painter = ui.painter();
                if selected || response.hovered() {
                    painter.rect_filled(area, 6.0, colors.selection);
                }
                if selected || response.has_focus() {
                    painter.rect_stroke(
                        area,
                        6.0,
                        Stroke::new(1.0_f32, colors.accent),
                        StrokeKind::Inside,
                    );
                }
                let preview = Rect::from_center_size(
                    pos2(area.center().x, area.min.y + 60.0),
                    vec2(82.0, 108.0),
                );
                if let Some(texture) = self.textures.get(&key) {
                    let paper = scale_to(preview, texture.size_vec2());
                    paint_page(painter, paper, texture, colors.border);
                    self.paint_redactions(painter, page, paper);
                } else {
                    painter.rect_filled(preview, 2.0, Color32::WHITE);
                    if next.is_none() && !self.failed.contains(&key) {
                        next = Some(key);
                    }
                }
                painter.text(
                    pos2(area.center().x, area.min.y + 129.0),
                    Align2::CENTER_CENTER,
                    (page + 1).to_string(),
                    FontId::proportional(13.0),
                    if selected {
                        colors.accent
                    } else {
                        colors.muted
                    },
                );
                if response.clicked() {
                    self.navigate(page);
                }
                if dragging_allowed {
                    response.dnd_set_drag_payload(page);
                    if let Some(source) = response.dnd_release_payload::<i32>()
                        && *source != page
                    {
                        self.request(Request::Edit(*source, Edit::Move(page)));
                    }
                }
            }
        });
        next.filter(|_| !self.pending.iter().any(|key| key.width == THUMB_WIDTH))
    }

    fn layout_offset(&mut self, next: PageView, start: Vec2) -> Option<Vec2> {
        let saved = self.restored_scroll.take();
        if let Some(place) = self.pending_place.take() {
            self.reset_scroll = false;
            return Some(place.offset(next.bounds, next.viewport));
        }
        if std::mem::take(&mut self.reset_scroll) && saved.is_none() {
            return Some(start);
        }
        if let Some(previous) = self.page_view.filter(|v| v.index == self.page) {
            if previous.bounds != next.bounds || previous.viewport != next.viewport {
                let old_offset = saved.unwrap_or(self.scroll_offset);
                if self.fit == Fit::Width && (old_offset.y - previous.bounds.top() + 20.).abs() < 2.
                {
                    return Some(start);
                }
                return Some(next.adjusted(previous, old_offset, self.fit == Fit::Percent));
            }
        } else if self.page_view.is_none() && saved.is_none() {
            return Some(start);
        }
        saved
    }

    fn canvas(&mut self, ctx: &Context) {
        if self.box_anchor.is_some() && (self.busy || self.canvas_blocked(ctx)) {
            self.cancel_box_drag();
        }
        let previous_magnification = self.magnification();
        let colors = Palette::current(ctx);
        CentralPanel::default()
            .frame(Frame::new().fill(colors.workspace))
            .show(ctx, |ui| {
                if self.info.is_none() {
                    self.home(ui, ctx);
                    return;
                }
                if self.reading.single_column() {
                    if self.editing
                        || self.redactions.is_some()
                        || self.find.reveal
                        || self.focus_form.is_some()
                        || self.tool != PageTool::Select
                    {
                        self.reading.leave_column();
                    } else {
                        self.column_canvas(ui);
                        return;
                    }
                }
                let viewport = ui.available_rect_before_wrap();
                if self.continuous || self.facing.enabled {
                    self.continuous_canvas(ui, viewport, colors);
                    return;
                }
                self.queue_text(self.page);
                // Using the fallback aspect even once changes the restored
                // scroll offset on every single-page reopen.
                if (self.pending_place.is_some()
                    || self.fit == Fit::Percent
                    || self.zoom_requested())
                    && self.pdf_size().is_none()
                    && self.pending_text.is_some()
                    && !self.page_text.contains_key(&self.page)
                {
                    ui.centered_and_justified(|ui| ui.spinner());
                    return;
                }
                let available = (viewport.size() - vec2(40.0, 38.0)).max(vec2(80.0, 80.0));
                let pdf_size = self.pdf_size();
                let aspect = pdf_size
                    .map(|size| size.x / size.y)
                    .filter(|aspect| aspect.is_finite() && *aspect > 0.0)
                    .or_else(|| {
                        self.textures.iter().find_map(|(key, texture)| {
                            (key.page == self.page)
                                .then(|| texture.size_vec2().x / texture.size_vec2().y)
                        })
                    })
                    .unwrap_or(0.707);
                let fitting = available.x.min(available.y * aspect).max(80.0);
                let normal = pdf_size.map_or(595., |size| size.x) * POINT_SCALE;
                let previous_width = match self.fit {
                    Fit::Page => fitting,
                    Fit::Width => available.x,
                    Fit::Manual => fitting * self.zoom,
                    Fit::Percent => normal * self.zoom,
                };
                let (gesture, pointer) = self.canvas_gesture(ctx, viewport);
                let prior = PageView {
                    index: self.page,
                    viewport: viewport.size(),
                    bounds: Rect::from_min_size(
                        page_origin(viewport.width(), previous_width).to_pos2(),
                        vec2(previous_width, previous_width / aspect),
                    ),
                };
                let mut offset = self.layout_offset(prior, Vec2::ZERO);
                let mut width = previous_width;
                if self.apply_zoom(gesture, previous_width / normal) {
                    width = normal * self.zoom;
                    let old_size = prior.bounds.size();
                    let new_size = vec2(width, width / aspect);
                    let scroll = offset.unwrap_or(self.scroll_offset);
                    offset = Some(if let Some(pointer) = pointer {
                        zoom_scroll_offset(
                            viewport.width(),
                            old_size,
                            new_size,
                            scroll,
                            pointer - viewport.min,
                        )
                    } else {
                        let origin = page_origin(viewport.width(), width).to_pos2();
                        prior.zoom_offset(Rect::from_min_size(origin, new_size), scroll)
                    });
                }
                let key = Render {
                    page: self.page,
                    width: render_width(width, ctx.pixels_per_point()),
                };
                self.queue_page(ctx, key, gesture);
                let size = vec2(width, width / aspect);
                let origin = page_origin(viewport.width(), width).to_pos2();
                if let Some(hit) =
                    self.reveal_hit(Rect::from_min_size(origin, size), viewport.size())
                {
                    offset = Some(hit);
                }
                let mut scroll = ScrollArea::both()
                    .id_salt(("document", self.active_tab, self.page))
                    .auto_shrink([false; 2]);
                if let Some(offset) = offset {
                    scroll = scroll.scroll_offset(offset);
                }
                let view = scroll.show(ui, |ui| {
                    let content = vec2(viewport.width().max(width + 40.0), size.y + 38.0);
                    let (canvas, _) = ui.allocate_exact_size(content, Sense::hover());
                    let rect = Rect::from_min_size(
                        canvas.min + page_origin(viewport.width(), width),
                        size,
                    );
                    let response =
                        ui.interact(rect, ui.id().with("pdf-page"), Sense::click_and_drag());
                    self.paint_render(ui, rect, key, colors);
                    self.interact_page(ui, rect, &response);
                    self.track_selection(ui, viewport, rect, None);
                    self.draw_selection(ui.painter(), self.page, rect, colors);
                    self.keyboard_page(ui, &response, self.page, rect);
                    self.draw_page_cursor(ui, self.page, rect, &response);
                    self.form_controls(ui, self.page, rect, colors);
                });
                self.scroll_offset = view.state.offset;
                self.page_view = Some(PageView {
                    index: self.page,
                    bounds: Rect::from_min_size(origin, size),
                    viewport: viewport.size(),
                });
            });
        // The toolbar precedes the canvas, even when the texture is cached.
        if self.magnification() != previous_magnification {
            ctx.request_repaint();
        }
        // Wait until the source viewport has published its final scroll offset.
        if let Some(target) = self.pending_link.take() {
            self.follow_link(target);
            ctx.request_repaint();
        }
    }

    fn report_no_text(&mut self) {
        self.status = if self.active_text().is_some_and(PageText::image_only) {
            "這是圖片頁，尚無可選取的文字"
        } else {
            "本頁沒有可選取的文字"
        }
        .to_owned();
    }

    fn active_text(&self) -> Option<&PageText> {
        self.page_text.get(&self.page)?.as_ref()
    }

    fn continuous_canvas(&mut self, ui: &mut Ui, viewport: Rect, colors: Palette) {
        if self.page_sizes.is_empty() {
            if !self.busy && !self.pending_sizes && self.send(Request::PageSizes) {
                self.pending_sizes = true;
            }
            ui.centered_and_justified(|ui| ui.spinner());
            return;
        }

        let ctx = ui.ctx().clone();
        let (gesture, anchor) = self.canvas_gesture(&ctx, viewport);
        let layout = self
            .facing
            .layout(self.continuous, self.page as usize, self.page_sizes.len());
        let old_strip = self
            .strip
            .take()
            .filter(|strip| strip.matches(&layout, viewport.size(), self.fit, self.zoom))
            .unwrap_or_else(|| {
                PageStrip::for_view(
                    &self.page_sizes,
                    viewport.size(),
                    self.fit,
                    self.zoom,
                    layout.clone(),
                )
            });
        let prior = PageView {
            index: self.page,
            viewport: viewport.size(),
            bounds: old_strip.page(self.page as usize),
        };
        let x = if self.facing.enabled {
            let inset = ((viewport.width() - prior.bounds.width()) * 0.5).max(20.);
            (prior.bounds.left() - inset).max(0.)
        } else {
            0.
        };
        let mut offset = self.layout_offset(prior, vec2(x, prior.bounds.top() - 20.));
        let scroll = offset.unwrap_or(self.scroll_offset);
        let point = anchor.map(|pos| pos - viewport.min);
        let page = point.map_or(self.page as usize, |point| {
            old_strip.hit((scroll + point).to_pos2())
        });
        let before = old_strip.page(page).width() / (self.page_sizes[page].x * POINT_SCALE);
        let strip = if self.apply_zoom(gesture, before) {
            let strip = PageStrip::for_view(
                &self.page_sizes,
                viewport.size(),
                self.fit,
                self.zoom,
                layout,
            );
            offset = Some(if let Some(point) = point {
                strip.anchored_offset(&old_strip, scroll, point)
            } else {
                prior.zoom_offset(strip.page(page), scroll)
            });
            strip
        } else {
            old_strip
        };
        if let Some(hit) = self.reveal_hit(strip.page(self.page as usize), viewport.size()) {
            offset = Some(hit);
        }
        let mut scroll = ScrollArea::both()
            .id_salt((
                "continuous",
                self.active_tab,
                self.continuous,
                self.facing.enabled,
            ))
            .auto_shrink([false; 2]);
        if let Some(offset) = offset {
            scroll = scroll.scroll_offset(offset);
        }
        let pixels_per_point = ctx.pixels_per_point();
        let mut interacting_with_page = false;
        let view = scroll.show_viewport(ui, |ui, visible| {
            let (canvas, _) = ui.allocate_exact_size(strip.size, Sense::hover());
            self.queue_text(self.page);
            let area = visible.expand(100.);
            for page in strip
                .visible(area)
                .filter(|i| strip.page(*i).intersects(area))
            {
                let page_rect = strip.page(page).translate(canvas.min.to_vec2());
                let page = page as i32;
                let key = Render {
                    page,
                    width: render_width(page_rect.width(), pixels_per_point),
                };
                self.queue_page(&ctx, key, gesture);
                self.queue_text(page);
                let response = ui.interact(
                    page_rect,
                    ui.id().with(("pdf-page", page)),
                    Sense::click_and_drag(),
                );
                // A scrollbar drag also holds a button. Only a gesture on the
                // PDF itself (selection, pen, etc.) should pin the active page.
                interacting_with_page |= response.is_pointer_button_down_on();
                if !self.busy
                    && self.draft.is_none()
                    && self.selecting.is_none()
                    && self.intent.is_none()
                    && (response.is_pointer_button_down_on()
                        || response.clicked()
                        || (response.gained_focus()
                            && !self.editing
                            && self.tool == PageTool::Select)
                        || response.clicked_by(PointerButton::Secondary))
                {
                    self.focus_page(page);
                }
                self.paint_render(ui, page_rect, key, colors);
                if self.page == page {
                    self.interact_page(ui, page_rect, &response);
                }
                self.draw_selection(ui.painter(), page, page_rect, colors);
                self.keyboard_page(ui, &response, page, page_rect);
                self.draw_page_cursor(ui, page, page_rect, &response);
                self.form_controls(ui, page, page_rect, colors);
            }
            self.track_selection(ui, viewport, canvas, Some(&strip));
        });
        let delta = (view.state.offset - self.scroll_offset).abs();
        let scrolled = delta.y > 0.5 || (self.facing.enabled && delta.x > 0.5);
        let visible = Rect::from_min_size(view.state.offset.to_pos2(), view.inner_rect.size());
        let gesture_moved_page = point.is_some()
            && offset.is_some()
            && (!strip.page(self.page as usize).intersects(visible)
                || (self.facing.enabled
                    && page != self.page as usize
                    && strip.page(page).intersects(visible)));
        if ((offset.is_none() && scrolled) || gesture_moved_page)
            && !self.busy
            && self.draft.is_none()
            && self.selecting.is_none()
            && !interacting_with_page
        {
            let active = if gesture_moved_page {
                page
            } else {
                strip.reading_page(visible, self.page as usize)
            };
            self.focus_page(active as i32);
        }
        self.scroll_offset = view.state.offset;
        let nearby = visible.expand(160.);
        self.retain_visible(strip.visible(nearby), |page| {
            strip.page(page).intersects(nearby)
        });
        self.page_view = Some(PageView {
            index: self.page,
            bounds: strip.page(self.page as usize),
            viewport: viewport.size(),
        });
        self.strip = Some(strip);
    }

    // Keep up to two pages on either side for backtracking, independently of
    // the visible set and thumbnail cache. A zoomed page can exceed the whole
    // budget by itself, so use actual dimensions instead of a page count.
    fn retain_nearby(&mut self, visible: std::ops::Range<usize>) {
        self.retain_visible(visible, |_| true);
    }

    fn retain_visible(
        &mut self,
        visible: std::ops::Range<usize>,
        intersects: impl Fn(usize) -> bool,
    ) {
        let mut budget = 32 * 1024 * 1024usize;
        self.textures.retain(|key, texture| {
            let page = key.page as usize;
            if key.width == THUMB_WIDTH || (visible.contains(&page) && intersects(page)) {
                return true;
            }
            let distance = visible
                .start
                .saturating_sub(page)
                .max((page + 1).saturating_sub(visible.end));
            let [w, h] = texture.size();
            let bytes = w * h * 4;
            if distance > 2 || bytes > budget {
                return false;
            }
            budget -= bytes;
            true
        });
    }

    fn print_preview_open(&self) -> bool {
        #[cfg(windows)]
        {
            self.printing.is_some()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    fn dialog_open(&self) -> bool {
        self.intent.is_some()
            || self.recovery.showing
            || self.library.showing
            || self.print_preview_open()
            || self.file_search.showing
            || self.replacement.preview.is_some()
            || self.website.is_some()
            || self.tools.modal()
            || self.marks.showing()
            || self.paper_dialog.is_some()
            || self.redaction_modal()
            || self.draft.is_some()
            || self.choice_draft.is_some()
            || self.designer.draft.is_some()
            || self.designer.advanced.is_some()
            || self.bookmark_delete.is_some()
            || self.extract_range.is_some()
            || self.delete_prompt
            || self.object_tool.picture.is_some()
            || self.object_tool.confirm_remove
    }

    fn canvas_blocked(&self, ctx: &Context) -> bool {
        self.dialog_open() || Popup::is_any_open(ctx)
    }

    fn canvas_gesture(&self, ctx: &Context, viewport: Rect) -> (f32, Option<Pos2>) {
        if self.zoom_requested() || self.canvas_blocked(ctx) {
            return (1.0, None);
        }
        ctx.input(|input| {
            if input.zoom_delta() == 1. {
                return (1., None);
            }
            let anchor = input
                .multi_touch()
                .map(|touch| touch.start_pos)
                .or_else(|| input.pointer.hover_pos())
                .filter(|point| viewport.contains(*point));
            (anchor.map_or(1.0, |_| input.zoom_delta()), anchor)
        })
    }

    fn paint_render(&self, ui: &mut Ui, rect: Rect, key: Render, colors: Palette) {
        let texture = self.textures.get(&key).or_else(|| {
            self.textures
                .iter()
                .filter(|(item, _)| {
                    item.page == key.page
                        && self.reading.paper_for(**item) == self.reading.paper_for(key)
                })
                .max_by_key(|(item, _)| item.width)
                .map(|(_, texture)| texture)
        });
        if let Some(texture) = texture {
            paint_page(ui.painter(), rect, texture, colors.border);
            self.paint_redactions(ui.painter(), key.page, rect);
        } else {
            ui.painter()
                .rect_filled(rect, 0.0, self.reading.paper_for(key).paper());
            ui.put(
                Rect::from_center_size(rect.center(), vec2(28.0, 28.0)),
                Spinner::new(),
            );
        }
    }

    fn queue_text(&mut self, page: i32) {
        if !self.busy
            && self.pending_text.is_none()
            && !self.page_text.contains_key(&page)
            && self.send(Request::ReadText(page))
        {
            self.pending_text = Some(page);
        }
    }

    fn invalidate_search(&mut self) {
        let submitted =
            self.results.is_some() || self.find.running.is_some() || self.search_refresh;
        self.reset_search();
        self.search_refresh =
            submitted && self.panel == Panel::Search && !self.query.trim().is_empty();
    }

    fn prepare_search(&mut self) {
        if self.panel != Panel::Search && self.find.running.is_some() {
            self.reset_search();
        }
        let tab = self.active_tab.filter(|_| {
            self.panel == Panel::Search
                && !self.busy
                && self.find.running.is_none()
                && self.results.is_none()
                && !self.find.stopped
                && self.access().copy
        });
        if tab != self.preparing_tab {
            self.send(Request::PrepareSearch(tab));
            self.preparing_tab = tab;
        }
    }

    fn refresh_search(&mut self) {
        if !self.busy
            && self.find.running.is_none()
            && std::mem::take(&mut self.search_refresh)
            && self.panel == Panel::Search
            && !self.query.trim().is_empty()
        {
            let resume = self.find.resume.take();
            self.begin_search(false);
            self.find.resume = resume;
        }
    }

    fn update_search_marks(&mut self) {
        self.search_marks = self
            .active_text()
            .filter(|_| {
                self.results.as_ref().is_some_and(|results| {
                    results
                        .binary_search_by_key(&self.page, |item| item.page)
                        .is_ok()
                })
            })
            .map_or_else(Vec::new, |text| {
                text.find(&self.search_options.term(&self.query))
            });
    }

    fn set_tool(&mut self, tool: PageTool) {
        if tool != PageTool::Mark {
            self.marks.drop_pending();
        }
        self.picture = None;
        self.snapshot_start = None;
        self.selecting = None;
        self.tool = tool;
        if tool != PageTool::Field {
            self.designer = Default::default();
        }
        self.object_tool = Default::default();
        if tool != PageTool::Select {
            self.selection = None;
        }
        self.box_anchor = None;
        self.drag_box = None;
        self.ink_points.clear();
        self.selected_annotation = None;
        self.annotation_drag = None;
        self.menu_annotation = None;
    }

    fn toggle_tool(&mut self, tool: PageTool) {
        self.set_tool(if self.tool == tool {
            PageTool::Select
        } else {
            tool
        });
    }

    fn draw_page_cursor(&self, ui: &Ui, page: i32, rect: Rect, response: &Response) {
        let ctx = ui.ctx();
        if self.canvas_blocked(ctx) || !ui.input(|input| input.focused) {
            return;
        }
        let dragging = self.selecting.is_some() || response.dragged_by(PointerButton::Primary);
        let Some(point) = response.hover_pos().or_else(|| {
            if dragging {
                response
                    .interact_pointer_pos()
                    .or_else(|| ui.input(|i| i.pointer.interact_pos()))
                    .filter(|point| rect.intersect(ui.clip_rect()).contains(*point))
            } else {
                None
            }
        }) else {
            return;
        };
        if !dragging
            && !self.busy
            && self.tool == PageTool::Select
            && let Some(note) = self
                .page_text
                .get(&page)
                .and_then(Option::as_ref)
                .and_then(|layer| layer.annotation_at(normalized_position(rect, point)))
                .and_then(|item| item.note.as_deref())
        {
            response.clone().on_hover_ui_at_pointer(|ui| {
                ui.set_max_width(285.0);
                ui.strong("文字註解");
                ui.label(note);
            });
        }
        if !self.busy && self.tool == PageTool::Mark {
            self.mark_overlay(ui, page, rect, point);
        }
        let cursor = if self.busy {
            PageCursor::Arrow
        } else if self.tool == PageTool::Field && page == self.page {
            self.design_cursor(point, rect)
        } else if self.tool == PageTool::Object {
            self.object_cursor(page, rect, point)
        } else if matches!(self.tool, PageTool::Markup(_)) {
            PageCursor::Text
        } else if self.tool != PageTool::Select {
            PageCursor::Crosshair
        } else if self.editing
            && page == self.page
            && let Some(handle) = self
                .annotation_drag
                .as_ref()
                .map(|drag| drag.handle)
                .or_else(|| {
                    self.annotation_handle_at(rect, point)
                        .map(|(_, handle)| handle)
                })
        {
            match handle {
                AnnotationHandle::Shape | AnnotationHandle::Ink => PageCursor::Hand,
                AnnotationHandle::Corner(corner) => PageCursor::ResizeCorner(corner),
            }
        } else if dragging && self.selection.is_some() {
            PageCursor::Text
        } else if let Some(layer) = self.page_text.get(&page).and_then(Option::as_ref) {
            let position = normalized_position(rect, point);
            if let Some(field) = layer
                .fields
                .iter()
                .find(|field| field.bounds.contains(position))
            {
                match field.value {
                    FormValue::Checkbox(_) | FormValue::Radio(_) | FormValue::Choice(_) => {
                        PageCursor::Hand
                    }
                    FormValue::Text { .. } => PageCursor::Text,
                }
            } else if !dragging && let Some(link) = layer.links.iter().find(|l| l.hit(position)) {
                let label = match &link.target {
                    LinkTarget::Page { page, .. } => format!("前往第 {} 頁", page + 1),
                    LinkTarget::Web(url) => {
                        format!("檢視連結 · {}", url.origin().ascii_serialization())
                    }
                    LinkTarget::Unsupported => "不支援此連結類型".to_owned(),
                };
                response.clone().on_hover_text_at_pointer(label);
                if matches!(link.target, LinkTarget::Unsupported) {
                    PageCursor::Arrow
                } else {
                    let area = link
                        .quads
                        .iter()
                        .copied()
                        .find(|r| r.contains(position))
                        .unwrap_or(link.bounds);
                    let y = rect.top() + rect.height() * area.bottom();
                    let range = area.x_range();
                    ui.painter().hline(
                        (rect.left() + range.min * rect.width())
                            ..=(rect.left() + range.max * rect.width()),
                        y,
                        Stroke::new(1.5_f32, Color32::from_rgb(37, 99, 215)),
                    );
                    PageCursor::Hand
                }
            } else if layer.nearest(position, rect.size(), 5.0).is_some() {
                PageCursor::Text
            } else if !dragging && self.access().copy && layer.picture_at(position).is_some() {
                response
                    .clone()
                    .on_hover_text_at_pointer("點選圖片後按 Ctrl+C 複製 · 右鍵可框選快照");
                PageCursor::Hand
            } else {
                PageCursor::Arrow
            }
        } else {
            PageCursor::Arrow
        };
        let painter =
            ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("pdf-page-cursor")));
        paint_cursor(&painter, point, cursor);
        ctx.set_cursor_icon(CursorIcon::None);
    }

    fn cancel_box_drag(&mut self) -> bool {
        if self.box_anchor.take().is_none() {
            return false;
        }
        self.drag_box = None;
        true
    }

    fn box_drag(&mut self, ui: &Ui, rect: Rect, response: &Response) -> Option<Rect> {
        // egui clears press_origin before delivering the release frame. Keep
        // the original corner in page coordinates, including for reverse drags.
        if response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
            self.box_anchor = ui
                .input(|i| i.pointer.press_origin())
                .map(|p| normalized_position(rect, rect.clamp(p)));
        }
        let start = self.box_anchor?;
        let pointer = ui.input(|i| {
            if !i.focused
                || i.events
                    .iter()
                    .any(|e| matches!(e, Event::WindowFocused(false)))
            {
                return None;
            }
            // Use the release itself. A later move or touch lift in the same
            // frame must neither extend the box nor cancel the completed drag.
            for event in &i.events {
                match event {
                    Event::PointerGone => return None,
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: false,
                        ..
                    } => return Some((*pos, true)),
                    _ => {}
                }
            }
            i.pointer
                .primary_down()
                .then_some((i.pointer.latest_pos()?, false))
        });
        let Some((point, released)) = pointer else {
            self.cancel_box_drag();
            return None;
        };
        let end = normalized_position(rect, rect.clamp(point));
        let area = Rect::from_two_pos(start, end);
        if released {
            self.cancel_box_drag();
            ((area.size() * rect.size()).min_elem() >= 12.).then_some(area)
        } else {
            self.drag_box = Some(area);
            None
        }
    }

    fn interact_page(&mut self, ui: &Ui, rect: Rect, response: &Response) {
        if self.busy || self.draft.is_some() || self.extract_range.is_some() {
            return;
        }
        // Keyboard activation belongs to the focused page or link. It must
        // never author an annotation or follow a link under the idle mouse.
        if response.clicked() && !response.clicked_by(PointerButton::Primary) {
            return;
        }
        let point = response
            .interact_pointer_pos()
            .or_else(|| response.hover_pos())
            .map(|point| normalized_position(rect, point));
        if self.tool == PageTool::Snapshot {
            self.snapshot_input(ui, rect, response);
            return;
        }
        if self.tool == PageTool::Mark {
            if !self.canvas_blocked(ui.ctx())
                && response.clicked_by(PointerButton::Primary)
                && let Some(center) = point
            {
                self.place_mark(center);
            }
            return;
        }
        if response.clicked() || response.drag_started_by(PointerButton::Primary) {
            self.picture = None;
        }
        if self.tool == PageTool::Field {
            if self.designer.draft.is_none() {
                self.design_input(ui, rect, response);
            }
            return;
        }
        let double_click = self.page_double_click(rect, response);
        if self.tool == PageTool::Object {
            self.interact_object(ui, rect, response, double_click);
            return;
        }
        if self.tool == PageTool::Ink {
            if response.drag_started_by(PointerButton::Primary) {
                self.ink_points.clear();
                if let Some(start) = ui.input(|input| input.pointer.press_origin()) {
                    self.ink_points.push(normalized_position(rect, start));
                }
            }
            if (response.dragged_by(PointerButton::Primary)
                || response.drag_stopped_by(PointerButton::Primary))
                && let Some(point) = point
            {
                let point = point.clamp(Pos2::ZERO, pos2(1.0, 1.0));
                if self
                    .ink_points
                    .last()
                    .is_none_or(|previous| *previous != point)
                {
                    self.ink_points.push(point);
                }
            }
            if response.drag_stopped_by(PointerButton::Primary) && self.ink_points.len() > 1 {
                let points = std::mem::take(&mut self.ink_points);
                self.request(Request::Edit(self.page, Edit::Ink(points, self.paint.ink)));
            }
            return;
        }
        if matches!(
            self.tool,
            PageTool::Crop | PageTool::Shape(_) | PageTool::Redact
        ) {
            if let Some(area) = self.box_drag(ui, rect, response) {
                if self.tool == PageTool::Redact {
                    self.mark_area(area);
                    return;
                }
                let edit = match self.tool {
                    PageTool::Crop => Edit::Crop(area),
                    PageTool::Shape(shape) => {
                        Edit::Review(Review::Shape(shape, area), self.paint.shape(shape))
                    }
                    _ => return,
                };
                self.set_tool(PageTool::Select);
                self.selection = None;
                self.request(Request::Edit(self.page, edit));
            }
            return;
        }
        if !matches!(self.tool, PageTool::Select | PageTool::Markup(_)) {
            if response.clicked()
                && let Some(point) = point
            {
                let position = PagePosition {
                    x: point.x,
                    y: point.y,
                };
                let tool = self.tool;
                self.set_tool(PageTool::Select);
                self.selection = None;
                match tool {
                    PageTool::Text | PageTool::Comment => {
                        let target = if tool == PageTool::Text {
                            TextTarget::Insert(position)
                        } else {
                            TextTarget::NewComment(position)
                        };
                        self.draft = Some(TextDraft {
                            target,
                            value: String::new(),
                            focus: true,
                        });
                    }
                    PageTool::Image => {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("PNG / JPEG", &["png", "jpg", "jpeg"])
                            .pick_file()
                        {
                            self.request(Request::Edit(self.page, Edit::Image { position, path }));
                        }
                    }
                    PageTool::MoveAnnotation(index) => {
                        self.request(Request::Edit(
                            self.page,
                            Edit::MoveAnnotation { index, position },
                        ));
                    }
                    _ => {}
                }
            }
            return;
        }

        if self.tool == PageTool::Select
            && self.editing
            && self.interact_annotation(ui, rect, response, double_click)
        {
            return;
        }

        if response.drag_started_by(PointerButton::Primary) {
            let press = ui
                .input(|input| input.pointer.press_origin())
                .map(|point| normalized_position(rect, point));
            self.begin_selection(press, rect.size());
        }
        if matches!(self.tool, PageTool::Markup(_)) {
            if response.clicked() {
                self.selection = None;
            }
            return;
        }
        if response.clicked()
            && !double_click
            && self.selecting.is_none()
            && let Some(point) = point
            && let Some(link) = self.link_at(point)
        {
            self.pending_link = Some(link.target.clone());
            return;
        }
        if double_click && let Some(point) = point {
            if self.editing && (self.edit_comment(point) || self.edit_run(point)) {
                self.selection = None;
            } else {
                self.selection = self.active_text().and_then(|layer| {
                    layer
                        .nearest(point, rect.size(), 10.0)
                        .map(|index| TextSpan::single(self.page, layer.word(index)))
                });
            }
        } else if response.clicked() {
            self.selection = None;
            if self.access().copy
                && let Some(point) = point
                && let Some(layer) = self.active_text()
                && layer.nearest(point, rect.size(), 5.).is_none()
                && !layer
                    .fields
                    .iter()
                    .any(|field| field.bounds.contains(point))
                && layer.annotation_at(point).is_none()
            {
                self.picture = layer.picture_at(point);
                if self.picture.is_some() {
                    self.status.clear();
                    self.error = None;
                }
            }
        }

        if response.secondary_clicked() {
            self.picture = point
                .filter(|_| self.access().copy)
                .and_then(|point| self.active_text()?.picture_at(point));
            self.menu_annotation = self
                .editing
                .then(|| {
                    self.active_text()?
                        .annotation_at(point?)
                        .filter(|item| item.editable)
                        .map(|item| (item.index, item.movable))
                })
                .flatten();
        }
        response.context_menu(|ui| {
            if ui
                .add_enabled(
                    self.access().copy && self.selection.is_some(),
                    button("複製所選文字"),
                )
                .clicked()
            {
                self.copy_selection(ui.ctx());
                ui.close();
            }
            if self.selection.is_some() && self.access().edit {
                self.markup_menu(ui);
            }
            self.image_menu(ui);
            if let Some((index, movable)) = self.menu_annotation {
                ui.separator();
                if movable && ui.button("移動標記").clicked() {
                    self.set_tool(PageTool::MoveAnnotation(index));
                    ui.close();
                }
                if ui.button("移除標記").clicked() {
                    self.request(Request::Edit(self.page, Edit::RemoveAnnotation(index)));
                    self.menu_annotation = None;
                    ui.close();
                }
            }
        });
    }

    fn selected_mark(&self) -> Option<&AnnotationMark> {
        let index = self.selected_annotation?;
        self.active_text()?
            .annotations
            .iter()
            .find(|mark| mark.index == index)
    }

    fn annotation_handle_at(
        &self,
        page: Rect,
        pointer: Pos2,
    ) -> Option<(&AnnotationMark, AnnotationHandle)> {
        if let Some(mark) = self.selected_mark()
            && matches!(
                mark.geometry,
                Some(AnnotationGeometry::Rectangle | AnnotationGeometry::Ellipse)
            )
        {
            let bounds = annotation_pixels(page, mark.bounds);
            if let Some(corner) = objects::corner_at(bounds, pointer) {
                return Some((mark, AnnotationHandle::Corner(corner)));
            }
            if bounds.contains(pointer) {
                return Some((mark, AnnotationHandle::Shape));
            }
        }
        let point = normalized_position(page, pointer);
        let ink = self.active_text()?.annotations.iter().rev().find(|mark| {
            matches!(mark.geometry, Some(AnnotationGeometry::Ink(_)))
                && mark.hits_geometry(point, page.size())
        })?;
        Some((ink, AnnotationHandle::Ink))
    }

    fn interact_annotation(
        &mut self,
        ui: &Ui,
        page: Rect,
        response: &Response,
        double_click: bool,
    ) -> bool {
        if response.drag_started_by(PointerButton::Primary)
            && let Some(press) = ui.input(|input| input.pointer.press_origin())
            && let Some((mark, handle)) = self.annotation_handle_at(page, press)
        {
            let bounds = mark.bounds;
            let index = mark.index;
            self.annotation_drag = Some(AnnotationDrag {
                index,
                handle,
                start: normalized_position(page, press),
                original: bounds,
                preview: bounds,
            });
            self.selected_annotation = Some(index);
            self.selection = None;
        }
        if let Some(drag) = &mut self.annotation_drag {
            let released = response.drag_stopped_by(PointerButton::Primary);
            if let Some(pointer) = response.interact_pointer_pos() {
                drag.update(normalized_position(page, pointer), page.size());
            }
            if released || !ui.input(|input| input.focused && input.pointer.primary_down()) {
                let drag = self.annotation_drag.take().unwrap();
                let changed = (drag.preview.min - drag.original.min)
                    .abs()
                    .max((drag.preview.max - drag.original.max).abs());
                if released
                    && ui.input(|input| input.pointer.button_released(PointerButton::Primary))
                    && (changed * page.size()).max_elem() >= 1.0
                {
                    let edit = match drag.handle {
                        AnnotationHandle::Ink => Edit::MoveInk {
                            index: drag.index,
                            delta: drag.preview.min - drag.original.min,
                        },
                        AnnotationHandle::Shape | AnnotationHandle::Corner(_) => {
                            Edit::ResizeShape {
                                index: drag.index,
                                bounds: drag.preview,
                            }
                        }
                    };
                    self.request(Request::Edit(self.page, edit));
                }
            }
            return true;
        }
        if response.clicked_by(PointerButton::Primary)
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let point = normalized_position(page, pointer);
            if double_click && self.edit_comment(point) {
                self.selection = None;
                return true;
            }
            self.selected_annotation = self.active_text().and_then(|layer| {
                layer
                    .annotations
                    .iter()
                    .rev()
                    .find(|mark| mark.hits_geometry(point, page.size()))
                    .map(|mark| mark.index)
            });
            if self.selected_annotation.is_some() {
                self.selection = None;
                return true;
            }
        } else if response.drag_started_by(PointerButton::Primary) {
            self.selected_annotation = None;
        }
        false
    }

    fn has_fields(&self) -> bool {
        self.redactions.is_none()
            && self.access().fill
            && self
                .active_text()
                .is_some_and(|layer| !layer.fields.is_empty())
    }

    fn form_controls(&mut self, ui: &Ui, page: i32, rect: Rect, colors: Palette) {
        if !self.access().fill || self.tool != PageTool::Select || self.canvas_blocked(ui.ctx()) {
            return;
        }
        let Some(layer) = self.page_text.get(&page).and_then(Option::as_ref) else {
            return;
        };
        let position = |point: Pos2| rect.min + point.to_vec2() * rect.size();
        let mut activate = None;
        for (i, field) in layer.fields.iter().enumerate() {
            let area = Rect::from_min_max(position(field.bounds.min), position(field.bounds.max));
            let id = ui.id().with(("acroform", page, field.index));
            let response = ui.interact(area, id, Sense::click());
            response.widget_info(|| field_widget(field, !self.busy));
            let response = response.on_hover_text(field.label());
            let requested = match self.focus_form {
                Some(FormFocus::First) => i == 0,
                Some(FormFocus::Field(index)) => field.index == index,
                None => false,
            };
            if requested && page == self.page {
                response.request_focus();
                self.focus_form = None;
            }
            if response.has_focus() {
                self.focused_field = Some((id, page, field.index));
                if response.gained_focus() {
                    response.scroll_to_me(None);
                }
                ui.painter().rect_stroke(
                    area.expand(2.0),
                    2.0,
                    Stroke::new(2.0_f32, colors.accent),
                    StrokeKind::Outside,
                );
            }
            if response.clicked() && !self.busy {
                response.request_focus();
                activate = Some(field.index);
            }
            if let Some(point) = response.hover_pos() {
                let cursor = if matches!(field.value, FormValue::Text { .. }) {
                    PageCursor::Text
                } else {
                    PageCursor::Hand
                };
                let painter = ui
                    .ctx()
                    .layer_painter(LayerId::new(Order::Foreground, Id::new("pdf-page-cursor")));
                paint_cursor(&painter, point, cursor);
                ui.ctx().set_cursor_icon(CursorIcon::None);
            }
        }
        if let Some(index) = activate {
            self.focus_page(page);
            self.selection = None;
            self.activate_form_field(ui.ctx(), index);
        }
    }

    fn activate_form_field(&mut self, ctx: &Context, index: usize) {
        let Some(field) = self
            .active_text()
            .and_then(|layer| layer.fields.iter().find(|field| field.index == index))
        else {
            return;
        };
        match &field.value {
            FormValue::Text { value, multiline } => {
                // Reset only when opening a field. Refocusing after an invalid
                // entry or a contact insertion keeps this draft's undo history.
                TextEdit::store_state(ctx, form_text_id(), Default::default());
                self.draft = Some(TextDraft {
                    target: TextTarget::Form {
                        widget: field.index,
                        name: field.label(),
                        multiline: *multiline,
                    },
                    value: value.clone(),
                    focus: true,
                });
            }
            FormValue::Checkbox(checked) => {
                self.request(Request::Edit(
                    self.page,
                    Edit::FillForm {
                        widget: field.index,
                        value: FormValue::Checkbox(!checked),
                    },
                ));
            }
            FormValue::Radio(false) => {
                self.request(Request::Edit(
                    self.page,
                    Edit::FillForm {
                        widget: field.index,
                        value: FormValue::Radio(true),
                    },
                ));
            }
            FormValue::Radio(true) => {}
            FormValue::Choice(choice) => {
                self.choice_draft = Some(ChoiceDraft {
                    widget: field.index,
                    name: field.label(),
                    field: choice.clone(),
                    original: choice.selection.clone(),
                    opening: true,
                    cursor: None,
                });
            }
        }
    }

    fn edit_comment(&mut self, point: Pos2) -> bool {
        let Some((index, note)) = self.active_text().and_then(|layer| {
            let item = layer.annotation_at(point)?;
            if !item.editable {
                return None;
            }
            Some((item.index, item.note.clone()?))
        }) else {
            return false;
        };
        self.draft = Some(TextDraft {
            target: TextTarget::ExistingComment(index),
            value: note,
            focus: true,
        });
        true
    }

    fn edit_run(&mut self, point: Pos2) -> bool {
        let Some(run) = self.active_text().and_then(|layer| layer.run_at(point)) else {
            return false;
        };
        self.begin_text_correction(run.object, run.text.clone());
        true
    }

    fn begin_text_correction(&mut self, object: usize, value: String) {
        self.error = None;
        self.draft = Some(TextDraft {
            target: TextTarget::Replace {
                object,
                original: value.clone(),
                paragraph: self
                    .active_text()
                    .and_then(|page| paragraph::Draft::for_object(page, object)),
            },
            value,
            focus: true,
        });
        self.local_font = false;
    }

    fn draw_selection(&self, painter: &Painter, index: i32, page: Rect, colors: Palette) {
        if self.panel == Panel::Comments {
            self.comments.paint(painter, index, page, colors);
        }
        let active = index == self.page;
        if !active && !self.selection.is_some_and(|s| s.pages().contains(&index)) {
            return;
        }
        if self.tool == PageTool::Field {
            self.draw_design(painter, page, colors);
        }
        if self.tool == PageTool::Object {
            self.draw_objects(painter, page, colors);
        }
        if active
            && self.tool == PageTool::Select
            && let Some(picture) = self.picture
        {
            let box_rect = annotation_pixels(page, picture.bounds);
            painter.rect_stroke(box_rect, 1., (4., Color32::WHITE), StrokeKind::Inside);
            painter.rect_stroke(box_rect, 1., (2., colors.accent), StrokeKind::Inside);
        }
        if let Some(layer) = self.page_text.get(&index).and_then(Option::as_ref) {
            let paint = |range, tint| {
                let map = |p: Pos2| page.min + p.to_vec2() * page.size();
                for area in layer.highlight_shapes(range) {
                    match area {
                        TextHighlight::Straight(bounds) => {
                            let pixels = Rect::from_min_max(map(bounds.min), map(bounds.max));
                            painter.rect_filled(pixels.intersect(page), 0.0, tint);
                        }
                        TextHighlight::Tilted(points) => {
                            let [a, b, c, d] = points.map(map);
                            painter.with_clip_rect(page).add(Shape::convex_polygon(
                                vec![a, b, d, c],
                                tint,
                                Stroke::NONE,
                            ));
                        }
                    }
                }
            };
            if active {
                let search_tint = Color32::from_rgba_unmultiplied(245, 161, 30, 100);
                let active = self.current_hit();
                for (i, &range) in self.search_marks.iter().enumerate() {
                    if Some(i) == active {
                        paint(range, Color32::from_rgba_unmultiplied(255, 117, 18, 145));
                        if let Some(bounds) = layer.highlights(range).reduce(Rect::union) {
                            painter.with_clip_rect(page).rect_stroke(
                                annotation_pixels(page, bounds).expand(2.),
                                2.,
                                Stroke::new(1.4_f32, Color32::from_rgb(189, 72, 0)),
                                StrokeKind::Outside,
                            );
                        }
                    } else {
                        paint(range, search_tint);
                    }
                }
            }
            if let Some(selection) = self.selection.and_then(|span| span.on_page(index, layer)) {
                if let PageTool::Markup(kind) = self.tool {
                    let [r, g, b] = self.paint.markup(kind);
                    if kind == Markup::Highlight {
                        paint(selection, Color32::from_rgba_unmultiplied(r, g, b, 128));
                    } else {
                        let map = |p: Pos2| page.min + p.to_vec2() * page.size();
                        let ratio = if kind == Markup::Underline { 0.94 } else { 0.5 };
                        for area in layer.highlight_shapes(selection) {
                            let [a, bottom_right] = match area {
                                TextHighlight::Straight(rect) => {
                                    let y = egui::lerp(rect.y_range(), ratio);
                                    [pos2(rect.left(), y), pos2(rect.right(), y)]
                                }
                                TextHighlight::Tilted([a, b, c, d]) => {
                                    [a.lerp(c, ratio), b.lerp(d, ratio)]
                                }
                            };
                            painter.with_clip_rect(page).line_segment(
                                [map(a), map(bottom_right)],
                                Stroke::new(1.7_f32, paint::rgb(self.paint.markup(kind))),
                            );
                        }
                    }
                } else {
                    paint(selection, self.reading.selection());
                }
            }
        }
        if !active {
            return;
        }
        if self.ink_points.len() > 1 {
            painter.add(Shape::line(
                self.ink_points
                    .iter()
                    .map(|point| page.min + point.to_vec2() * page.size())
                    .collect(),
                Stroke::new(2.0_f32, paint::rgb(self.paint.ink)),
            ));
        }
        if let Some(mark) = self.selected_mark()
            && mark.geometry.is_none()
        {
            let draw = |rect: Rect| {
                let area = annotation_pixels(page, rect).expand(2.0);
                painter.rect_stroke(
                    area,
                    2.0,
                    Stroke::new(3.0_f32, Color32::WHITE),
                    StrokeKind::Outside,
                );
                painter.rect_stroke(
                    area,
                    2.0,
                    Stroke::new(1.5_f32, colors.accent),
                    StrokeKind::Outside,
                );
            };
            if mark.quads.is_empty() {
                draw(mark.bounds);
            } else {
                for &bounds in &mark.quads {
                    draw(bounds);
                }
            }
        }
        if let Some(mark) = self.selected_mark()
            && let Some(geometry) = &mark.geometry
        {
            let ghost = self.annotation_drag.as_ref();
            let target = ghost.map_or(mark.bounds, |drag| drag.preview);
            let bounds = annotation_pixels(page, target);
            let accent = colors.accent;
            painter.rect_stroke(
                bounds.expand(1.0),
                1.0,
                Stroke::new(4.0_f32, Color32::WHITE),
                StrokeKind::Outside,
            );
            painter.rect_stroke(
                bounds.expand(1.0),
                1.0,
                Stroke::new(2.0_f32, accent),
                StrokeKind::Outside,
            );
            let preview = mark.color.map(paint::rgb).unwrap_or(accent);
            if let AnnotationGeometry::Ink(strokes) = geometry {
                if ghost.is_some() {
                    let offset = (target.min - mark.bounds.min) * page.size();
                    for stroke in strokes {
                        let points = stroke
                            .iter()
                            .map(|point| page.min + point.to_vec2() * page.size() + offset);
                        if let [dot] = stroke.as_slice() {
                            painter.circle_filled(
                                page.min + dot.to_vec2() * page.size() + offset,
                                2.0,
                                preview,
                            );
                        } else {
                            painter
                                .add(Shape::line(points.collect(), Stroke::new(2.0_f32, preview)));
                        }
                    }
                }
            } else {
                if ghost.is_some() && matches!(geometry, AnnotationGeometry::Ellipse) {
                    painter.add(Shape::ellipse_stroke(
                        bounds.center(),
                        bounds.size() * 0.5,
                        Stroke::new(1.0_f32, preview),
                    ));
                }
                for corner in SHAPE_CORNERS {
                    let handle =
                        Rect::from_center_size(corner.pos_in_rect(&bounds), Vec2::splat(10.0));
                    painter.rect_filled(handle, 2.0, Color32::WHITE);
                    painter.rect_stroke(
                        handle,
                        2.0,
                        Stroke::new(2.0_f32, accent),
                        StrokeKind::Inside,
                    );
                }
            }
        }
        if let Some(crop) = self.drag_box {
            let pixels = Rect::from_min_max(
                page.min + crop.min.to_vec2() * page.size(),
                page.min + crop.max.to_vec2() * page.size(),
            );
            if self.tool == PageTool::Shape(Outline::Ellipse) {
                painter.add(Shape::ellipse_stroke(
                    pixels.center(),
                    pixels.size() * 0.5,
                    Stroke::new(2.0_f32, paint::rgb(self.paint.ellipse)),
                ));
            } else if self.tool == PageTool::Shape(Outline::Rectangle) {
                painter.rect_stroke(
                    pixels,
                    0.,
                    Stroke::new(2.0_f32, paint::rgb(self.paint.rect)),
                    StrokeKind::Inside,
                );
            } else {
                painter.rect_filled(
                    pixels,
                    0.0,
                    if self.tool == PageTool::Redact {
                        Color32::BLACK
                    } else {
                        Color32::from_rgba_unmultiplied(37, 100, 240, 56)
                    },
                );
                painter.rect_stroke(
                    pixels,
                    0.0,
                    Stroke::new(2.0_f32, colors.accent),
                    StrokeKind::Inside,
                );
            }
        }
        if let Some(TextDraft {
            target: TextTarget::Insert(point),
            ..
        }) = &self.draft
        {
            let origin = page.min + vec2(point.x, point.y) * page.size();
            painter.line_segment(
                [origin - vec2(0.0, 14.0), origin],
                Stroke::new(2.0_f32, colors.accent),
            );
        }
    }

    fn queue_page(&mut self, ctx: &Context, key: Render, gesture: f32) {
        // Scale the existing texture immediately, then render the settled zoom
        // level. A new page always gets a full render even during a pinch.
        let now = ctx.input(|input| input.time);
        if gesture != 1.0 {
            self.zoom_render_at = now + 0.055;
        }
        if now < self.zoom_render_at
            && self
                .textures
                .keys()
                .any(|k| k.page == key.page && k.width != THUMB_WIDTH)
        {
            ctx.request_repaint_after(Duration::from_secs_f64(self.zoom_render_at - now));
            return;
        }
        self.queue_render(key);
    }

    fn queue_render(&mut self, key: Render) {
        if !self.busy
            && !self.textures.contains_key(&key)
            && !self.pending.contains(&key)
            && !self.failed.contains(&key)
            && self.pending.len() < 3
            && self.send(self.reading.request(key))
        {
            self.pending.insert(key);
        }
    }

    fn dialogs(&mut self, ctx: &Context) {
        #[cfg(windows)]
        if self.printing.is_some() && self.tools.job.is_none() {
            self.print_dialog(ctx);
            return;
        }
        if self.marks.showing() {
            self.mark_dialog(ctx);
            return;
        }
        if self.recovery.showing && !self.tools.modal() {
            self.recovery_dialog(ctx);
            return;
        }
        if self.library.showing {
            self.library_dialog(ctx);
            return;
        }
        if self.file_search.showing {
            self.file_search_dialog(ctx);
            return;
        }
        if self.website.is_some() {
            self.website_dialog(ctx);
            return;
        }
        if self.replacement.preview.is_some() && self.tools.job.is_none() {
            self.replace_dialog(ctx);
            return;
        }
        if self.paper_dialog.is_some() {
            self.paper_dialog(ctx);
            return;
        }
        if self.designer.advanced.is_some() {
            self.form_rules_dialog(ctx);
            return;
        }
        if self.designer.draft.is_some() {
            self.design_dialog(ctx);
            return;
        }
        if self.object_tool.picture.is_some() {
            self.picture_dialog(ctx);
            return;
        }
        self.remove_dialog(ctx);
        self.tools_dialogs(ctx);
        self.redaction_dialog(ctx);
        let count = self.count();
        if let Some((first, last)) = &mut self.extract_range {
            let mut export = false;
            let mut cancel = false;
            let modal = Modal::new(Id::new("extract_pdf_pages")).show(ctx, |ui| {
                ui.heading("擷取 PDF 頁面");
                ui.horizontal(|ui| {
                    let label = ui.label("起始頁");
                    ui.add(DragValue::new(first).range(1..=*last))
                        .labelled_by(label.id);
                    let label = ui.label("結束頁");
                    ui.add(DragValue::new(last).range(*first..=count))
                        .labelled_by(label.id);
                });
                ui.horizontal(|ui| {
                    export = ui.add(primary("儲存 PDF", Palette::current(ctx))).clicked();
                    cancel = ui.button("取消").clicked();
                });
            });
            if cancel || modal.should_close() {
                self.extract_range = None;
            } else if export
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("PDF", &["pdf"])
                    .set_file_name("RDF-pages.pdf")
                    .save_file()
            {
                let path = if path.extension().is_none() {
                    path.with_extension("pdf")
                } else {
                    path
                };
                let request = Request::Extract {
                    first: *first,
                    last: *last,
                    path,
                };
                if self.request(request) {
                    self.extract_range = None;
                }
            }
        }
        if let Some(draft) = &mut self.draft {
            let insertion = matches!(draft.target, TextTarget::Insert(_));
            let mut multiline = matches!(
                draft.target,
                TextTarget::NewComment(_)
                    | TextTarget::Reply { .. }
                    | TextTarget::ExistingComment(_)
                    | TextTarget::Form {
                        multiline: true,
                        ..
                    }
            );
            let allow_empty = matches!(draft.target, TextTarget::Form { .. });
            let colors = Palette::current(ctx);
            let mut apply = false;
            let mut cancel = false;
            let mut preview = false;
            let modal = Modal::new(Id::new("edit_pdf_text")).show(ctx, |ui| {
                ui.heading(match draft.target {
                    TextTarget::Insert(_) => "新增文字",
                    TextTarget::Replace { .. } => "編輯原文",
                    TextTarget::NewComment(_) => "新增註解",
                    TextTarget::Reply { .. } => "回覆批註",
                    TextTarget::ExistingComment(_) => "編輯註解",
                    TextTarget::Bookmark { rename: None } => "新增本頁書籤",
                    TextTarget::Bookmark { rename: Some(_) } => "重新命名書籤",
                    TextTarget::Form { .. } => "填寫表單",
                });
                if let TextTarget::Reply { page, .. } = &draft.target {
                    ui.set_width(330.);
                    ui.horizontal(|ui| {
                        let label = ui.label("署名");
                        ui.add_enabled(
                            !self.busy,
                            TextEdit::singleline(&mut self.comments.author)
                                .char_limit(100)
                                .hint_text("可留空，將連同回覆寫入 PDF")
                                .desired_width(268.),
                        )
                        .labelled_by(label.id);
                    });
                    ui.label(
                        RichText::new(format!("第 {} 頁 · Enter 換行，Ctrl+Enter 套用", page + 1))
                            .color(colors.muted),
                    );
                }
                if let TextTarget::Form { name, .. } = &draft.target
                    && !name.is_empty()
                {
                    ui.label(name);
                }
                if allow_empty && self.info.as_ref().is_some_and(|info| info.access.fill) {
                    ui.add_enabled_ui(!self.busy, |ui| self.marks.contact_button(ui));
                }
                if allow_empty && multiline {
                    ui.label(RichText::new("Enter 換行，Ctrl+Enter 套用").color(colors.muted));
                }
                if insertion {
                    ui.set_width(364.0);
                    ui.horizontal(|ui| {
                        let single = ui
                            .add_enabled(
                                !self.busy && !draft.value.contains('\n'),
                                Button::selectable(!self.multiline_insert, "單行"),
                            )
                            .on_disabled_hover_text("移除換行後可切換為單行");
                        let multi = ui.add_enabled(
                            !self.busy,
                            Button::selectable(self.multiline_insert, "多行"),
                        );
                        if single.clicked() || multi.clicked() {
                            self.multiline_insert = multi.clicked();
                            draft.focus = true;
                        }
                        multiline = self.multiline_insert;
                        ui.separator();
                        ui.label(
                            RichText::new(if multiline {
                                "按 Enter 換行，Ctrl+Enter 套用"
                            } else {
                                "輸入文字後按 Enter 套用"
                            })
                            .color(colors.muted),
                        );
                    });
                }
                let mut reflow = false;
                let mut changed = false;
                let mut width = if insertion { 364.0 } else { 315.0 };
                if let TextTarget::Replace {
                    paragraph: Some(settings),
                    ..
                } = &mut draft.target
                {
                    width = (ctx.content_rect().width() - 60.).clamp(305., 420.);
                    if settings.enabled && ctx.content_rect().height() < 570. {
                        ui.spacing_mut().item_spacing.y = 4.;
                    }
                    ui.set_width(width);
                    changed = ui
                        .add_enabled_ui(!self.busy, |ui| {
                            settings.controls(ui, &mut draft.value, &mut draft.focus, colors)
                        })
                        .inner;
                    reflow = settings.enabled;
                    multiline = reflow;
                }
                let submit_shortcut = !self.busy
                    && !Popup::is_any_open(ctx)
                    && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
                let compact_reflow = reflow && ctx.content_rect().height() < 570.;
                let edit = if multiline {
                    TextEdit::multiline(&mut draft.value).desired_rows(if compact_reflow {
                        3
                    } else {
                        4
                    })
                } else {
                    TextEdit::singleline(&mut draft.value)
                }
                .desired_width(width)
                .hint_text("輸入文字");
                let edit = if matches!(draft.target, TextTarget::Form { .. }) {
                    edit.id(form_text_id())
                } else {
                    edit
                };
                let entry = if multiline {
                    ScrollArea::vertical()
                        .id_salt("draft_text_scroll")
                        .min_scrolled_height(if compact_reflow { 54. } else { 64. })
                        .max_height(if compact_reflow {
                            66.
                        } else if reflow {
                            106.
                        } else {
                            132.
                        })
                        .show(ui, |ui| ui.add_enabled(!self.busy, edit))
                        .inner
                } else {
                    ui.add_enabled(!self.busy, edit)
                };
                if entry.changed() && allow_empty {
                    self.error = None;
                }
                if draft.focus {
                    entry.request_focus();
                    draft.focus = false;
                }
                if insertion {
                    ui.horizontal(|ui| {
                        let label = ui.label("字級");
                        ui.add_enabled(
                            !self.busy,
                            DragValue::new(&mut self.text_style.size)
                                .range(6.0..=72.0)
                                .suffix(" pt"),
                        )
                        .labelled_by(label.id);
                        ui.toggle_value(&mut self.text_style.bold, "粗體");
                    });
                    ui.add_enabled_ui(!self.busy, |ui| {
                        paint::choose(
                            ui,
                            "文字顏色",
                            paint::Swatches::Text,
                            &mut self.text_style.color,
                        );
                    });
                } else if matches!(draft.target, TextTarget::NewComment(_)) {
                    ui.add_enabled_ui(!self.busy, |ui| {
                        paint::choose(
                            ui,
                            "註解顏色",
                            paint::Swatches::Marker,
                            &mut self.paint.note,
                        );
                    });
                } else if let TextTarget::Replace { paragraph, .. } = &mut draft.target {
                    let font_options = |ui: &mut Ui| {
                        changed |= check_option(
                            ui,
                            !self.busy,
                            &mut self.local_font,
                            "改用本機字型",
                            colors,
                        )
                        .changed();
                        let hint = match (self.local_font, compact_reflow, reflow) {
                            (true, _, _) => "本機字型可能改變字寬和外觀。",
                            (_, true, _) => "Enter 換行，Ctrl+Enter 套用。",
                            (_, _, true) => "按欄寬自動換行，Enter 手動換行，Ctrl+Enter 套用。",
                            _ => "保留原字型。缺字時可改用本機字型。",
                        };
                        ui.label(RichText::new(hint).color(colors.muted));
                    };
                    if compact_reflow {
                        ui.horizontal(font_options);
                    } else {
                        ui.vertical(font_options);
                    }
                    if changed || entry.changed() {
                        self.error = None;
                        if let Some(settings) = paragraph.as_deref_mut() {
                            settings.preview = None;
                        }
                    }
                    if let Some(settings) = paragraph
                        && settings.enabled
                    {
                        settings.show_preview(ui, colors);
                    }
                }
                if let Some(error) = &self.error {
                    ui.label(RichText::new(error).color(colors.error));
                }
                ui.horizontal(|ui| {
                    apply = ui
                        .add_enabled(
                            !self.busy && (allow_empty || !draft.value.trim().is_empty()),
                            primary("套用", colors),
                        )
                        .clicked();
                    if reflow {
                        preview = ui
                            .add_enabled(
                                !self.busy && !draft.value.trim().is_empty(),
                                button("預覽排版"),
                            )
                            .clicked();
                    }
                    cancel = ui.add_enabled(!self.busy, button("取消")).clicked();
                    if self.busy {
                        ui.spinner();
                    }
                });
                apply |= submit_shortcut
                    && !self.marks.showing()
                    && (allow_empty || !draft.value.trim().is_empty());
                apply |= !self.busy
                    && !self.marks.showing()
                    && !multiline
                    && (allow_empty || !draft.value.trim().is_empty())
                    && entry.lost_focus()
                    && ui.input(|input| input.key_pressed(Key::Enter));
            });
            if !self.busy && (cancel || modal.should_close()) {
                if let TextTarget::Form { widget, .. } = &draft.target {
                    self.focus_form = Some(FormFocus::Field(*widget));
                }
                self.draft = None;
                self.error = None;
            } else if apply || preview {
                let text = draft.value.clone();
                let edit = match &draft.target {
                    TextTarget::Insert(position) => Edit::Text {
                        position: *position,
                        text,
                        style: self.text_style,
                    },
                    TextTarget::Replace {
                        object,
                        original,
                        paragraph: Some(settings),
                    } if settings.enabled => {
                        Edit::Paragraph(settings.change(*object, original, text, self.local_font))
                    }
                    TextTarget::Replace {
                        object, original, ..
                    } => Edit::ReplaceText {
                        object: *object,
                        original: original.clone(),
                        local_font: self.local_font,
                        text,
                    },
                    TextTarget::NewComment(position) => Edit::Comment {
                        color: self.paint.note,
                        position: *position,
                        text,
                    },
                    TextTarget::Reply {
                        revision, parent, ..
                    } => Edit::Reply(pdf::comments::Reply {
                        revision: *revision,
                        parent: *parent,
                        body: text,
                        author: self.comments.author.clone(),
                    }),
                    TextTarget::ExistingComment(index) => Edit::ChangeComment {
                        index: *index,
                        text,
                    },
                    TextTarget::Bookmark { rename: None } => {
                        Edit::Bookmark(BookmarkEdit::Add(text))
                    }
                    TextTarget::Bookmark {
                        rename: Some((index, original)),
                    } => Edit::Bookmark(BookmarkEdit::Rename {
                        index: *index,
                        original: original.clone(),
                        title: text,
                    }),
                    TextTarget::Form {
                        widget, multiline, ..
                    } => Edit::FillForm {
                        widget: *widget,
                        value: FormValue::Text {
                            value: text,
                            multiline: *multiline,
                        },
                    },
                };
                let page = if let TextTarget::Reply { page, .. } = draft.target {
                    page
                } else {
                    self.page
                };
                let request = match edit {
                    Edit::Paragraph(change) if preview => {
                        Request::PreviewParagraph(self.page, change)
                    }
                    edit => Request::Edit(page, edit),
                };
                self.request(request);
            }
        }
        self.choice_dialog(ctx);
        if let Some((index, title)) = &self.bookmark_delete {
            let mut delete = false;
            let mut cancel = false;
            let modal = Modal::new(Id::new("bookmark_delete")).show(ctx, |ui| {
                ui.heading("刪除書籤？");
                ui.label(title);
                ui.label("子書籤也會刪除。可使用復原還原。");
                ui.horizontal(|ui| {
                    delete = ui.button("刪除").clicked();
                    cancel = ui.button("取消").clicked();
                });
            });
            if delete {
                self.edit_bookmark(*index, title.clone(), BookmarkOperation::Remove);
                self.bookmark_delete = None;
            } else if cancel || modal.should_close() {
                self.bookmark_delete = None;
            }
        }
        if self.intent.is_some() {
            Modal::new(Id::new("unsaved")).show(ctx, |ui| {
                ui.heading("儲存對文件的變更？");
                if let Some(info) = &self.info {
                    ui.label(document_title(info));
                    if info.recovered.is_some() {
                        ui.label("請另存新檔。放棄變更會一併刪除復原副本。");
                    }
                }
                ui.horizontal(|ui| {
                    if ui.add(primary("儲存", Palette::current(ctx))).clicked() && self.save(false)
                    {
                        self.after_save = self.intent.take();
                    }
                    if ui.button("放棄變更").clicked()
                        && let Some(intent) = self.intent.take()
                    {
                        if matches!(intent, Intent::Quit) {
                            self.quit_after_tab_change = self.request(Request::CloseTab);
                        } else {
                            self.follow(intent, ctx);
                        }
                    }
                    if ui.button("取消").clicked() {
                        self.intent = None;
                    }
                });
            });
        }
        if self.delete_prompt {
            Modal::new(Id::new("delete_page")).show(ctx, |ui| {
                ui.heading(format!("刪除第 {} 頁？", self.page + 1));
                ui.horizontal(|ui| {
                    if ui.button("刪除").clicked() {
                        self.request(Request::Edit(self.page, Edit::Delete));
                        self.delete_prompt = false;
                    }
                    if ui.button("取消").clicked() {
                        self.delete_prompt = false;
                    }
                });
            });
        }
    }

    fn capture(&mut self, ctx: &Context) {
        let Some(capture) = &mut self.capture else {
            return;
        };
        let screenshot = ctx.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(screenshot) = screenshot {
            let bytes: Vec<u8> = screenshot
                .pixels
                .iter()
                .flat_map(|color| color.to_array())
                .collect();
            if let Err(error) = image::save_buffer(
                &capture.path,
                &bytes,
                screenshot.width() as u32,
                screenshot.height() as u32,
                image::ColorType::Rgba8,
            ) {
                eprintln!("Could not save screenshot: {error}");
            }
            self.allow_close = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else if !capture.sent
            && self.pending.is_empty()
            && !self.busy
            && self.error.is_none()
            && capture.started.elapsed() > Duration::from_millis(900)
        {
            capture.sent = true;
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(UserData::default()));
        } else if capture.started.elapsed() > Duration::from_secs(16) {
            self.allow_close = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

fn page_origin(viewport_width: f32, page_width: f32) -> Vec2 {
    vec2((viewport_width - page_width).max(40.0) / 2.0, 19.0)
}

fn render_width(width: f32, pixels_per_point: f32) -> i32 {
    ((width * pixels_per_point / 128.0).ceil().clamp(2., 32.) as i32) * 128
}

fn zoom_scroll_offset(
    viewport_width: f32,
    before: Vec2,
    after: Vec2,
    scroll: Vec2,
    anchor: Vec2,
) -> Vec2 {
    let relative = (anchor + scroll - page_origin(viewport_width, before.x)) / before;
    (page_origin(viewport_width, after.x) + relative * after - anchor).max(Vec2::ZERO)
}

impl eframe::App for Reader {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.save_positions();
        self.save_colors(storage);
        if self.capture.is_none() {
            self.reading.save(storage);
        }
        if self.theme_changed && self.capture.is_none() {
            storage.set_string(
                appearance::STORAGE_KEY,
                appearance::stored_value(self.theme).to_owned(),
            );
        }
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        // Resizable panels can leave a thin strip of clear colour between frames.
        visuals.panel_fill.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.process_events(ctx);
        #[cfg(windows)]
        if self.restricted_screen(ctx) {
            return;
        }
        if self
            .fullscreen
            .as_ref()
            .is_some_and(|f| f.tab != self.active_tab)
            || self.info.is_none()
        {
            self.exit_fullscreen(ctx);
        }
        let print_open = self.print_preview_open();
        if !self.busy
            && !print_open
            && !self.recovery.showing
            && !self.library.showing
            && !self.file_search.showing
            && self.website.is_none()
            && !self.tools.modal()
            && !self.marks.showing()
            && self.draft.is_none()
            && self.designer.advanced.is_none()
            && self.paper_dialog.is_none()
            && self.redactions.is_none()
            && self.organizer.is_none()
            && self.intent.is_none()
            && self.replacement.preview.is_none()
            && self.object_tool.picture.is_none()
            && let Some(path) = self.pending_open.pop_front()
        {
            self.open_document_path(path);
        }
        if ctx.input(|input| input.viewport().close_requested())
            && !self.allow_close
            && (self.dirty()
                || self.redactions.is_some()
                || self
                    .tabs
                    .iter()
                    .any(|tab| Some(tab.id) != self.active_tab && tab.dirty)
                || self.busy)
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if !self.busy && self.intent.is_none() {
                self.recovery.dismiss();
                self.tools.optimize = None;
                self.library.showing = false;
                self.file_search.clear();
                #[cfg(windows)]
                {
                    self.printing = None;
                }
                self.website = None;
                self.paper_dialog = None;
                self.object_tool.picture = None;
                self.tools.office_export = None;
                self.tools.office_import = None;
                self.tools.compare = None;
                self.designer.advanced = None;
                self.marks.dismiss();
                self.tools.privacy = None;
                if self.tool == PageTool::Mark {
                    self.set_tool(PageTool::Select);
                }
                if self.redactions.is_some() {
                    self.ask_discard(ctx, true);
                } else {
                    self.quit(ctx);
                }
            }
        }
        if self.organizer.is_none() && !self.dialog_open() {
            if self.redactions.is_some() {
                self.redaction_keys(ctx);
            } else {
                self.shortcuts(ctx);
            }
            if !self.busy && self.redactions.is_none() && self.organizer.is_none() {
                self.pending_open.extend(ctx.input(|input| {
                    input
                        .raw
                        .dropped_files
                        .iter()
                        .filter_map(|file| file.path.clone())
                        .collect::<Vec<_>>()
                }));
                if !self.pending_open.is_empty() {
                    ctx.request_repaint();
                }
            }
        }
        if self.organizer.is_some() {
            self.organizer_ui(ctx);
            self.dialogs(ctx);
            self.update_positions(ctx);
            self.capture(ctx);
            return;
        }
        if self.fullscreen.is_none() {
            self.toolbar(ctx);
            self.form_alert_bar(ctx);
        }
        #[cfg(windows)]
        {
            self.speech_tick(ctx);
            self.speech_bar(ctx);
        }
        let thumbnail = if self.fullscreen.is_none() {
            self.footer(ctx);
            self.editor(ctx);
            self.sidebar(ctx)
        } else {
            None
        };
        // One PDF worker serves both views. Prioritize the visible document
        // and its text layer before allowing the next thumbnail to queue.
        self.canvas(ctx);
        self.reader_controls(ctx);
        self.refresh_search();
        if let Some(key) = thumbnail {
            self.queue_render(key);
        }
        self.prepare_search();
        self.dialogs(ctx);
        self.update_positions(ctx);
        self.capture(ctx);
    }
}

fn annotation_pixels(page: Rect, bounds: Rect) -> Rect {
    Rect::from_min_max(
        page.min + bounds.min.to_vec2() * page.size(),
        page.min + bounds.max.to_vec2() * page.size(),
    )
}

fn normalized_position(page: Rect, point: Pos2) -> Pos2 {
    ((point - page.min) / page.size()).to_pos2()
}

fn file_name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("PDF")
}

fn document_title(info: &Info) -> &str {
    info.path
        .as_deref()
        .map(file_name)
        .or_else(|| info.recovered.as_ref().map(|r| r.title.as_str()))
        .unwrap_or("未命名 PDF")
}

fn surface(color: Color32, padding: i8, border: Color32) -> Frame {
    Frame::new()
        .fill(color)
        .stroke(Stroke::new(1.0_f32, border))
        .inner_margin(padding)
}

fn button(text: &str) -> Button<'_> {
    Button::new(text)
}

fn check_option(
    ui: &mut Ui,
    enabled: bool,
    value: &mut bool,
    label: impl Into<WidgetText>,
    colors: Palette,
) -> Response {
    let stroke = ui.visuals().widgets.inactive.bg_stroke;
    ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1.0_f32, colors.muted);
    let check = ui.add_enabled(enabled, Checkbox::new(value, label));
    ui.visuals_mut().widgets.inactive.bg_stroke = stroke;
    check
}

fn field_widget(field: &FormField, enabled: bool) -> WidgetInfo {
    let name = field.label();
    match &field.value {
        FormValue::Checkbox(value) => {
            WidgetInfo::selected(WidgetType::Checkbox, enabled, *value, name)
        }
        FormValue::Radio(value) => {
            WidgetInfo::selected(WidgetType::RadioButton, enabled, *value, name)
        }
        FormValue::Text { .. } | FormValue::Choice(_) => {
            WidgetInfo::labeled(WidgetType::Button, enabled, name)
        }
    }
}

fn primary(text: &str, colors: Palette) -> Button<'_> {
    Button::new(RichText::new(text).color(Color32::WHITE)).fill(colors.action)
}

fn scale_to(rect: Rect, size: Vec2) -> Rect {
    let factor = (rect.width() / size.x).min(rect.height() / size.y);
    Rect::from_center_size(rect.center(), size * factor)
}

fn paint_page(painter: &Painter, rect: Rect, texture: &TextureHandle, border: Color32) {
    painter.rect_filled(rect.translate(vec2(1.0, 2.0)), 2.0, border);
    painter.image(
        texture.id(),
        rect,
        Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    painter.rect_stroke(rect, 0.0, Stroke::new(1.0_f32, border), StrokeKind::Outside);
}

fn paint_cursor(painter: &Painter, point: Pos2, cursor: PageCursor) {
    let at = |x, y| point + vec2(x, y);
    let strokes = [
        Stroke::new(4.0_f32, Color32::WHITE),
        Stroke::new(1.8_f32, Color32::BLACK),
    ];
    match cursor {
        PageCursor::Arrow => {
            for stroke in [
                Stroke::new(5.5_f32, Color32::WHITE),
                Stroke::new(3.0_f32, Color32::BLACK),
            ] {
                painter.line_segment([at(5.0, 9.0), at(10.0, 19.0)], stroke);
            }
            painter.add(Shape::convex_polygon(
                vec![point, at(13.0, 12.0), at(0.0, 16.0)],
                Color32::BLACK,
                Stroke::new(1.5_f32, Color32::WHITE),
            ));
        }
        PageCursor::Text => {
            for stroke in strokes {
                painter.line_segment([at(0.0, -8.0), at(0.0, 8.0)], stroke);
                painter.line_segment([at(-4.0, -8.0), at(4.0, -8.0)], stroke);
                painter.line_segment([at(-4.0, 8.0), at(4.0, 8.0)], stroke);
            }
        }
        PageCursor::Crosshair => {
            for stroke in strokes {
                painter.line_segment([at(-8.0, 0.0), at(8.0, 0.0)], stroke);
                painter.line_segment([at(0.0, -8.0), at(0.0, 8.0)], stroke);
            }
        }
        PageCursor::ResizeCorner(corner) => {
            let sign = if (corner.x() == Align::Min) == (corner.y() == Align::Min) {
                1.0
            } else {
                -1.0
            };
            for stroke in strokes {
                painter.line_segment([at(-7.0, -7.0 * sign), at(7.0, 7.0 * sign)], stroke);
                for end in [-7.0, 7.0] {
                    painter.line_segment([at(end, end * sign), at(end * 0.25, end * sign)], stroke);
                    painter.line_segment([at(end, end * sign), at(end, end * sign * 0.25)], stroke);
                }
            }
        }
        PageCursor::Hand => {
            for stroke in strokes {
                painter.add(Shape::closed_line(
                    vec![
                        point,
                        at(2.0, 1.0),
                        at(2.0, 7.0),
                        at(11.0, 8.0),
                        at(12.0, 11.0),
                        at(9.0, 19.0),
                        at(1.0, 19.0),
                        at(-4.0, 11.0),
                        at(-3.0, 9.0),
                        at(-1.0, 11.0),
                        at(-1.0, 1.0),
                    ],
                    stroke,
                ));
            }
        }
    }
}

#[cfg(test)]
mod interaction_tests {
    mod spreads;

    use super::*;
    use crate::page_text::Glyph;

    const TEST_VIEW: Vec2 = Vec2::new(1024.0, 768.0);

    pub(super) fn reader() -> (Reader, Receiver<Request>) {
        let (tx, requests) = std::sync::mpsc::channel();
        let (_events, rx) = std::sync::mpsc::channel();
        let mut reader = Reader::with_worker(Launch::default(), ThemePreference::Light, tx, rx);
        reader.info = Some(Info {
            backup: Default::default(),
            recovered: None,
            path: None,
            pages: 1,
            dirty: false,
            can_undo: false,
            can_redo: false,
            can_undo_move: false,
            can_redo_move: false,
            form_alert: None,
            access: Default::default(),
            outline: Vec::new(),
        });
        // Supply the worker's page size response to the synthetic canvas.
        reader.page_sizes = vec![vec2(600., 800.)];
        (reader, requests)
    }

    #[cfg(windows)]
    #[test]
    fn ocr_prompt_tracks_scans_and_permissions() {
        let (mut reader, _) = reader();
        assert!(!reader.offer_ocr());
        let bounds = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        let mut layer = PageText {
            links: Vec::new(),
            pictures: vec![Picture { index: 0, bounds }],
            tilted: Vec::new(),
            size: vec2(600.0, 800.0),
            glyphs: vec![],
            runs: vec![],
            fields: vec![],
            annotations: vec![],
            // A clipped image need not have a movable object.
            objects: vec![],
        };
        reader.page_text.insert(0, Some(layer));
        assert!(reader.offer_ocr());
        reader.info.as_mut().unwrap().access.edit = false;
        assert!(!reader.offer_ocr());
        reader.info.as_mut().unwrap().access.edit = true;
        reader.info.as_mut().unwrap().access.copy = false;
        assert!(!reader.offer_ocr());
        reader.info.as_mut().unwrap().access.copy = true;
        layer = reader.page_text.remove(&0).unwrap().unwrap();
        layer.glyphs.push(Glyph {
            text: '字',
            bounds: Some(bounds),
        });
        reader.page_text.insert(0, Some(layer));
        assert!(!reader.offer_ocr());
    }

    #[test]
    fn opening_search_warms_only_the_active_tab_until_closed() {
        let (mut reader, requests) = reader();
        reader.active_tab = Some(4);
        reader.panel = Panel::Search;
        reader.prepare_search();
        reader.prepare_search();
        assert!(matches!(
            requests.try_recv(),
            Ok(Request::PrepareSearch(Some(4)))
        ));
        assert!(requests.try_recv().is_err());
        reader.panel = Panel::Hidden;
        reader.prepare_search();
        assert!(matches!(
            requests.try_recv(),
            Ok(Request::PrepareSearch(None))
        ));
        reader.panel = Panel::Search;
        reader.info.as_mut().unwrap().access.copy = false;
        reader.prepare_search();
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn preview_waits_for_the_last_batch_and_honours_stop() {
        let (mut reader, requests) = reader();
        reader.active_tab = Some(7);
        reader.info.as_mut().unwrap().pages = 3;
        reader.query = "Monday".into();
        reader.open_replace();
        reader.start_review();
        let Request::Search(mut q) = requests.try_recv().unwrap() else {
            panic!()
        };
        let hit = |page| Match {
            page,
            count: 2,
            excerpt: "Monday / Monday".into(),
        };
        q.next = Some(1);
        reader.receive_matches(q.clone(), vec![hit(0)]);
        assert!(requests.try_recv().is_err());
        assert!(reader.find.review);
        reader.stop_search();
        assert!(q.job.cancelled());
        reader.prepare_search();
        q.next = None;
        reader.receive_matches(q, vec![hit(2)]);
        assert!(reader.results.is_none());
        assert!(requests.try_recv().is_err());
        reader.start_review();
        let Request::Search(mut q) = requests.try_recv().unwrap() else {
            panic!()
        };
        q.next = Some(1);
        reader.receive_matches(q.clone(), vec![hit(0)]);
        reader.step_match(false);
        q.next = None;
        reader.receive_matches(q, vec![hit(2)]);
        let Request::ReviewReplacements(options, _) = requests.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(options.within, Some(1));
        assert_eq!(options.pages, vec![(0, 2)]);
        assert!(reader.busy && !reader.find.review);
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn search_filters_refresh_marks_and_invalidate_pending_replacement() {
        let (mut reader, requests) = reader();
        reader.query = "Cat".into();
        reader.open_replace();
        reader.page_text.insert(
            0,
            Some(PageText {
                links: Vec::new(),
                pictures: vec![],
                tilted: Vec::new(),
                size: TEST_VIEW,
                glyphs: "Cat Cats cat Cat"
                    .chars()
                    .map(|text| Glyph { text, bounds: None })
                    .collect(),
                runs: Vec::new(),
                objects: Vec::new(),
                annotations: Vec::new(),
                fields: Vec::new(),
            }),
        );
        let batch = |count| {
            vec![Match {
                page: 0,
                count,
                excerpt: "Cat Cats cat Cat".into(),
            }]
        };
        let next_query = || {
            let Request::Search(mut query) = requests.try_recv().unwrap() else {
                panic!()
            };
            query.next = None;
            query
        };
        reader.start_review();
        let stale = next_query();
        let exact = SearchOptions {
            match_case: true,
            whole_word: true,
        };
        reader.set_search_options(exact);
        assert!(stale.job.cancelled() && !reader.find.review);
        reader.receive_matches(stale, batch(4));
        reader.receive_matches(pdf::Query::new("Cat"), batch(4));
        assert!(reader.search_marks.is_empty() && reader.results.is_none());
        let fresh = next_query();
        assert_eq!(fresh.options, exact);
        reader.step_match(true);
        reader.receive_matches(fresh, batch(2));
        assert_eq!(reader.match_count, 2);
        assert_eq!(reader.search_marks.len(), 2);
        assert_eq!(reader.search_marks[1].range(), 13..=15);
        assert_eq!(reader.current_hit(), Some(1));
        reader.step_match(false);
        assert_eq!(reader.current_hit(), Some(0));
        reader.step_match(true);
        reader.start_review();
        let Request::ReviewReplacements(options, _) = requests.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(options.filters, exact);
        assert_eq!(options.within, Some(1));
        assert_eq!(options.pages, vec![(0, 2)]);
        assert!(reader.find.pending_preview);
        reader.set_search_options(Default::default());
        assert!(!reader.find.pending_preview);
        assert!(reader.search_marks.is_empty() && reader.results.is_none());
        reader.busy = false;
        reader.refresh_search();
        reader.receive_matches(next_query(), batch(4));
        assert_eq!(reader.search_marks.len(), 4);
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn outstanding_search_batches_cannot_mix_tabs_or_overwrite_a_new_query() {
        let (mut reader, requests) = reader();
        reader.panel = Panel::Search;
        reader.query = "Monday".into();
        reader.info.as_mut().unwrap().pages = 3;
        reader.begin_search(true);
        let Request::Search(mut old) = requests.try_recv().unwrap() else {
            panic!()
        };
        let hit = |page| Match {
            page,
            count: 2,
            excerpt: "Monday / Monday".into(),
        };
        old.next = Some(2);
        reader.receive_matches(old.clone(), vec![hit(0)]);
        assert_eq!(reader.match_count, 2);
        assert_eq!(reader.current_hit(), Some(0));
        reader.step_match(false);
        assert_eq!(reader.current_hit(), Some(1));
        reader.begin_search(true);
        assert!(old.job.cancelled());
        let Request::Search(mut new) = requests.try_recv().unwrap() else {
            panic!()
        };
        old.next = None;
        reader.receive_matches(old, vec![hit(2)]);
        assert!(reader.results.is_none());
        assert!(reader.find.running.is_some());
        new.next = Some(1);
        reader.receive_matches(new.clone(), vec![hit(0)]);
        reader.invalidate_search();
        reader.refresh_search();
        assert!(new.job.cancelled());
        reader.receive_matches(new, vec![hit(2)]);
        assert_eq!(reader.match_count, 0);
        let Request::Search(stale) = requests.try_recv().unwrap() else {
            panic!()
        };
        reader.active_tab = Some(7);
        reader.select_tab(None, Some(7));
        assert!(stale.job.cancelled());
        reader.receive_matches(stale, vec![hit(2)]);
        assert!(reader.results.is_none());
    }

    #[test]
    fn history_refreshes_submitted_search_including_zero_hits() {
        let (mut reader, requests) = reader();
        let ctx = Context::default();
        let (events, rx) = std::sync::mpsc::channel();
        reader.rx = rx;
        reader.query = "Project Archive".into();
        reader.panel = Panel::Search;
        for submitted in [false, true, true] {
            if submitted {
                events
                    .send(PdfEvent::Matches(
                        pdf::Query::new(&reader.query),
                        Vec::new(),
                    ))
                    .unwrap();
            }
            events
                .send(PdfEvent::Updated(
                    reader.info.take().unwrap(),
                    pdf::Refresh::Content,
                ))
                .unwrap();
            reader.process_events(&ctx);
            assert!(reader.results.is_none());
            reader.refresh_search();
            reader.refresh_search();
            if submitted {
                assert!(
                    matches!(requests.try_recv(), Ok(Request::Search(q)) if q.text == reader.query)
                );
            }
            assert!(requests.try_recv().is_err());
        }
    }

    #[test]
    fn visible_page_precedes_thumbnail_on_shared_worker() {
        let (mut reader, requests) = reader();
        let ctx = Context::default();
        let _ = ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, TEST_VIEW)),
                ..Default::default()
            },
            |ctx| {
                let next = reader.sidebar(ctx);
                reader.canvas(ctx);
                if let Some(key) = next {
                    reader.queue_render(key);
                }
            },
        );
        assert!(matches!(requests.try_recv(), Ok(Request::ReadText(0))));
        assert!(
            matches!(requests.try_recv(), Ok(Request::Draw(key)) if key.page==0 && key.width > THUMB_WIDTH)
        );
        assert!(matches!(requests.try_recv(), Ok(Request::Draw(key)) if key.width == THUMB_WIDTH));
    }

    #[test]
    fn adding_an_annotation_keeps_the_page_strip_and_neighbouring_frames() {
        let (mut reader, _requests) = reader();
        let ctx = Context::default();
        reader.info.as_mut().unwrap().pages = 2;
        reader.page_sizes = vec![vec2(600., 800.); 2];
        reader.strip = Some(PageStrip::new(&reader.page_sizes, TEST_VIEW, 1.));
        let tex = ctx.load_texture(
            "cached",
            ColorImage::filled([2, 2], Color32::WHITE),
            TextureOptions::LINEAR,
        );
        for page in [0, 1] {
            reader.page_text.insert(page, None);
            for width in [THUMB_WIDTH, 512] {
                reader.textures.insert(Render { page, width }, tex.clone());
            }
        }
        reader.set_tool(PageTool::Markup(Markup::Highlight));
        reader.reset_after_edit(pdf::Refresh::Annotated(0));
        assert!(reader.strip.is_some());
        assert!(reader.tool == PageTool::Markup(Markup::Highlight));
        assert_eq!(reader.page_sizes.len(), 2);
        assert_eq!(reader.textures.len(), 2);
        assert!(reader.textures.keys().all(|k| k.page == 1));
        assert!(reader.page_text.contains_key(&1) && !reader.page_text.contains_key(&0));
        reader.reset_after_edit(pdf::Refresh::Content);
        assert!(reader.strip.is_some() && reader.textures.is_empty());
        reader.reset_after_edit(pdf::Refresh::Layout);
        assert!(reader.strip.is_none() && reader.page_sizes.is_empty());
    }

    #[test]
    fn adjacent_pages_survive_a_round_trip_but_never_a_revision_change() {
        let ctx = Context::default();
        let (mut reader, requests) = reader();
        reader.continuous = false; // exercises the single page cache
        reader.info.as_mut().unwrap().pages = 7;
        let key = Render {
            page: 0,
            width: 512,
        };
        let texture = ctx.load_texture(
            "page",
            ColorImage::filled([64, 96], Color32::WHITE),
            TextureOptions::LINEAR,
        );
        reader.textures.insert(key, texture.clone());
        reader.textures.insert(Render { page: 6, ..key }, texture);
        reader.page_text.insert(0, None);
        reader.navigate(1);
        reader.navigate(0);
        reader.queue_text(0);
        reader.queue_render(key);
        assert!(requests.try_recv().is_err());
        assert_eq!(reader.textures.len(), 1);
        reader.clear_rendering();
        reader.queue_text(0);
        reader.queue_render(key);
        assert!(matches!(requests.try_recv(), Ok(Request::ReadText(0))));
        assert!(matches!(requests.try_recv(),Ok(Request::Draw(k)) if k==key));
    }

    fn frame(reader: &mut Reader, ctx: &Context, events: Vec<egui::Event>) -> FullOutput {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, TEST_VIEW)),
                events,
                ..Default::default()
            },
            |ctx| {
                if reader.website.is_none()
                    && reader.draft.is_none()
                    && reader.designer.draft.is_none()
                {
                    reader.shortcuts(ctx);
                }
                if reader.page_sizes.len() != reader.count() as usize {
                    reader.page_sizes = (0..reader.count())
                        .map(|page| {
                            reader
                                .page_text
                                .get(&page)
                                .and_then(Option::as_ref)
                                .map_or(vec2(600., 800.), |l| l.size)
                        })
                        .collect();
                }
                reader.canvas(ctx);
                reader.dialogs(ctx);
            },
        )
    }

    fn pointer(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn image_copy_selects_the_top_picture_and_checks_permissions() {
        let ctx = Context::default();
        let (mut reader, requests) = reader();
        let full = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
        let photo = Picture {
            index: 3,
            bounds: full.shrink(0.25),
        };
        reader.page_text.insert(
            0,
            Some(PageText {
                pictures: vec![
                    Picture {
                        index: 0,
                        bounds: full,
                    },
                    photo,
                ],
                size: vec2(600., 800.),
                links: vec![],
                fields: vec![],
                glyphs: vec![],
                tilted: vec![],
                runs: vec![],
                objects: vec![],
                annotations: vec![],
            }),
        );
        reader.info.as_mut().unwrap().access.restrict_to_view();
        frame(&mut reader, &ctx, vec![]);
        let at = reader.page_view.unwrap().bounds.center();
        frame(
            &mut reader,
            &ctx,
            vec![egui::Event::PointerMoved(at), pointer(at, true)],
        );
        frame(&mut reader, &ctx, vec![pointer(at, false)]);
        assert_eq!(reader.selected_picture(), Some(photo));
        reader.info.as_mut().unwrap().access.copy = false;
        frame(&mut reader, &ctx, vec![egui::Event::Copy]);
        assert!(!reader.busy && reader.error.is_some());
        assert!(
            !requests
                .try_iter()
                .any(|r| matches!(r, Request::CopyImage(..)))
        );
        reader.info.as_mut().unwrap().access.copy = true;
        frame(&mut reader, &ctx, vec![egui::Event::Copy]);
        assert!(
            requests
                .try_iter()
                .any(|r| matches!(r,Request::CopyImage(0,ImageSource::Picture(p),_) if p==photo))
        );
        assert!(reader.busy);
    }

    #[test]
    fn image_copy_snapshot_keeps_display_coordinates_and_allows_cancel() {
        for continuous in [false, true] {
            let ctx = Context::default();
            let (mut reader, requests) = reader();
            reader.continuous = continuous;
            reader.page_text.insert(0, None);
            reader.zoom_to(1.25);
            frame(&mut reader, &ctx, vec![]);
            let page = reader
                .page_view
                .unwrap()
                .bounds
                .translate(-reader.scroll_offset);
            let at = |p: Pos2| page.min + p.to_vec2() * page.size();
            let area = Rect::from_min_max(pos2(0.14, 0.12), pos2(0.45, 0.4));
            let start = at(area.max);
            let end = at(area.min);
            for cancel in [true, false] {
                let _ = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, TEST_VIEW)),
                        modifiers: Modifiers::COMMAND | Modifiers::SHIFT,
                        events: vec![egui::Event::Copy],
                        ..Default::default()
                    },
                    |ctx| reader.shortcuts(ctx),
                );
                assert!(reader.tool == PageTool::Snapshot);
                frame(&mut reader, &ctx, vec![egui::Event::PointerMoved(start)]);
                frame(&mut reader, &ctx, vec![pointer(start, true)]);
                frame(&mut reader, &ctx, vec![egui::Event::PointerMoved(end)]);
                assert!(reader.drag_box.is_some());
                if cancel {
                    frame(
                        &mut reader,
                        &ctx,
                        vec![command(Key::Escape, Modifiers::NONE)],
                    );
                }
                frame(&mut reader, &ctx, vec![pointer(end, false)]);
                assert!(reader.drag_box.is_none() && reader.tool == PageTool::Select);
                let sent = requests
                    .try_iter()
                    .filter_map(|r| match r {
                        Request::CopyImage(0, ImageSource::Snapshot(bounds), _) => Some(bounds),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                if cancel {
                    assert!(sent.is_empty());
                } else {
                    assert_eq!(sent.len(), 1);
                    assert!(
                        sent[0].min.distance(area.min) < 0.002
                            && sent[0].max.distance(area.max) < 0.002
                    );
                }
            }
        }
    }

    #[test]
    fn image_copy_delivers_exactly_one_clipboard_command_unless_cancelled() {
        let ctx = Context::default();
        let (mut reader, _requests) = reader();
        let (events, worker) = std::sync::mpsc::channel();
        reader.rx = worker;
        let source = ImageSource::Snapshot(Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)));
        for cancel in [true, false] {
            reader.request_image(source);
            if cancel {
                reader.tools.job.as_ref().unwrap().0.cancel();
            }
            events
                .send(PdfEvent::CopiedImage(
                    source,
                    ColorImage::filled([13, 19], Color32::BLUE),
                ))
                .unwrap();
            let frame = ctx.run(Default::default(), |ctx| reader.process_events(ctx));
            let count=frame.platform_output.commands.iter().filter(|command|matches!(command,OutputCommand::CopyImage(output) if output.size==[13,19])).count();
            assert_eq!(count, usize::from(!cancel));
            assert!(!reader.busy && reader.tools.job.is_none());
        }
    }

    #[test]
    fn object_navigation_wraps_reveals_and_never_edits() {
        use crate::page_objects::{Item, Kind};
        let (mut reader, requests) = reader();
        let ctx = Context::default();
        let first = Item {
            index: 1,
            kind: Kind::Image,
            bounds: Rect::from_min_max(pos2(0.03, 0.05), pos2(0.2, 0.1)),
        };
        let last = Item {
            index: 9,
            kind: Kind::Text,
            bounds: Rect::from_min_max(pos2(0.87, 0.82), pos2(0.96, 0.95)),
        };
        reader.page_text.insert(
            0,
            Some(PageText {
                links: vec![],
                pictures: vec![],
                tilted: vec![],
                size: vec2(600., 800.),
                glyphs: vec![],
                runs: vec![crate::page_text::TextRun {
                    layout: None,
                    object: last.index,
                    text: "Target text".into(),
                    bounds: last.bounds,
                }],
                fields: vec![],
                annotations: vec![],
                objects: vec![first, last],
            }),
        );
        let f2 = |reader: &mut Reader, mods| {
            let _ = ctx.run(
                RawInput {
                    events: vec![command(Key::F2, mods)],
                    ..Default::default()
                },
                |ctx| reader.shortcuts(ctx),
            );
        };
        for tool in [PageTool::Select, PageTool::Object] {
            reader.set_tool(tool);
            if tool == PageTool::Object {
                reader.editing = true;
            }
            f2(&mut reader, Modifiers::COMMAND);
            f2(&mut reader, Modifiers::ALT);
            assert!(reader.selected_object().is_none());
            f2(&mut reader, Modifiers::SHIFT);
            if tool == PageTool::Select {
                assert!(reader.selected_object().is_none());
                continue;
            }
            assert_eq!(reader.selected_object(), Some(last));
            let view = vec2(310., 260.);
            let page = Rect::from_min_size(pos2(40., 23.), vec2(700., 985.));
            let offset = reader.reveal_hit(page, view).unwrap();
            assert!(
                Rect::from_min_size(offset.to_pos2(), view)
                    .contains_rect(annotation_pixels(page, last.bounds))
            );
            assert!(reader.reveal_hit(page, view).is_none());
            reader.scroll_offset = offset;
            for (mods, expected) in [
                (Modifiers::NONE, first),
                (Modifiers::NONE, last),
                (Modifiers::SHIFT, first),
            ] {
                f2(&mut reader, mods);
                assert_eq!(reader.selected_object(), Some(expected));
                reader.scroll_offset = reader.reveal_hit(page, view).unwrap();
                assert!(
                    Rect::from_min_size(reader.scroll_offset.to_pos2(), view)
                        .contains_rect(annotation_pixels(page, expected.bounds))
                );
            }
            reader.busy = true;
            f2(&mut reader, Modifiers::NONE);
            assert_eq!(reader.selected_object(), Some(first));
            reader.busy = false;
            frame(&mut reader, &ctx, vec![command(Key::F2, Modifiers::NONE)]);
            assert_eq!(reader.selected_object(), Some(last));
            frame(
                &mut reader,
                &ctx,
                vec![command(Key::Enter, Modifiers::NONE)],
            );
            assert_eq!(reader.draft.take().unwrap().value, "Target text");
            let draw = |reader: &mut Reader, events, focus: bool| {
                let mut clicked = false;
                let _ = ctx.run(
                    RawInput {
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        reader.shortcuts(ctx);
                        CentralPanel::default().show(ctx, |ui| {
                            let btn = ui.button("Test control");
                            if focus {
                                btn.request_focus();
                            }
                            clicked |= btn.clicked();
                        });
                    },
                );
                clicked
            };
            draw(&mut reader, vec![], true);
            assert!(draw(
                &mut reader,
                vec![command(Key::Enter, Modifiers::NONE)],
                false
            ));
            assert!(reader.draft.is_none());
        }
        assert!(requests.try_iter().all(|r| !matches!(r, Request::Edit(..))));
    }

    #[test]
    fn moving_and_resizing_page_items_submit_one_change_on_release() {
        use crate::page_objects::{Change, Item, Kind};
        let (mut reader, requests) = reader();
        let ctx = Context::default();
        let size = vec2(600.0, 800.0);
        let screen = size * ((TEST_VIEW.y - 38.0) / size.y);
        let point =
            |at: Pos2| (page_origin(TEST_VIEW.x, screen.x) + at.to_vec2() * screen).to_pos2();
        let bounds = Rect::from_min_max(pos2(0.23, 0.33), pos2(0.52, 0.49));
        let item = Item {
            bounds,
            kind: Kind::Image,
            index: 7,
        };
        reader.page_text.insert(
            0,
            Some(PageText {
                links: Vec::new(),
                pictures: vec![],
                tilted: Vec::new(),
                size,
                glyphs: Vec::new(),
                runs: Vec::new(),
                annotations: Vec::new(),
                fields: Vec::new(),
                objects: vec![
                    Item {
                        index: 1,
                        bounds: Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                        kind: Kind::Image,
                    },
                    item,
                ],
            }),
        );
        reader.editing = true;
        reader.set_tool(PageTool::Object);
        frame(&mut reader, &ctx, vec![]);
        let press = |r: &mut Reader, at, down| {
            frame(
                r,
                &ctx,
                vec![
                    egui::Event::PointerMoved(point(at)),
                    pointer(point(at), down),
                ],
            );
        };
        let drag = |r: &mut Reader, from, to| -> Rect {
            press(r, from, true);
            frame(r, &ctx, vec![egui::Event::PointerMoved(point(to))]);
            assert!(
                requests
                    .try_iter()
                    .all(|req| !matches!(req, Request::Edit(..)))
            );
            press(r, to, false);
            let mut edits = requests.try_iter().filter_map(|req| {
                if let Request::Edit(0, Edit::Object(act)) = req {
                    Some(act)
                } else {
                    None
                }
            });
            let edit = edits.next().expect("one object edit");
            assert!(edits.next().is_none());
            assert_eq!(edit.item, item);
            let Change::Transform(target) = edit.change else {
                panic!("expected a transform")
            };
            r.busy = false;
            target
        };
        let moved = drag(&mut reader, bounds.center(), pos2(0.96, 0.97));
        assert!((moved.max - pos2(1., 1.)).length() < 0.001);
        assert_eq!(reader.selected_object(), Some(item));
        for corner in SHAPE_CORNERS {
            let from = corner.pos_in_rect(&bounds);
            let fixed = bounds.min + (bounds.max - from);
            let scaled = drag(&mut reader, from, from + (from - fixed) * 0.18);
            let ratio = scaled.size() / bounds.size();
            assert!((ratio.x - 1.18).abs() < 0.001 && (ratio.x - ratio.y).abs() < 0.001);
            assert!(
                (scaled.min + (scaled.max - corner.pos_in_rect(&scaled)) - fixed).length() < 0.001
            );
        }
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frame(&mut reader, &ctx, vec![key(Key::Delete)]);
        assert!(reader.object_tool.confirm_remove);
        assert!(
            requests
                .try_iter()
                .all(|req| !matches!(req, Request::Edit(..)))
        );
        reader.object_tool.confirm_remove = false;
        reader.set_tool(PageTool::Object);
        press(&mut reader, bounds.center(), true);
        frame(
            &mut reader,
            &ctx,
            vec![egui::Event::PointerMoved(point(pos2(0.65, 0.55)))],
        );
        frame(&mut reader, &ctx, vec![key(Key::Escape)]);
        press(&mut reader, pos2(0.65, 0.55), false);
        assert!(reader.selected_object().is_none());
        assert!(
            requests
                .try_iter()
                .all(|req| !matches!(req, Request::Edit(..)))
        );
    }

    #[test]
    fn editing_ink_and_shape_with_pointer_events_submits_one_edit_each() {
        let (mut reader, requests) = reader();
        let ctx = Context::default();
        let pdf_size = vec2(600.0, 800.0);
        let square = Rect::from_min_max(pos2(0.2, 0.2), pos2(0.4, 0.34));
        let ink = Rect::from_min_max(pos2(0.2, 0.56), pos2(0.42, 0.72));
        reader.editing = true;
        reader.page_text.insert(
            0,
            Some(PageText {
                links: Vec::new(),
                pictures: vec![],
                tilted: Vec::new(),
                size: pdf_size,
                glyphs: Vec::new(),
                runs: Vec::new(),
                objects: Vec::new(),
                annotations: vec![
                    AnnotationMark {
                        color: None,
                        highlight: false,
                        index: 0,
                        bounds: square,
                        note: None,
                        quads: Vec::new(),
                        editable: true,
                        movable: true,
                        geometry: Some(AnnotationGeometry::Rectangle),
                    },
                    AnnotationMark {
                        color: None,
                        highlight: false,
                        index: 1,
                        bounds: ink,
                        note: None,
                        quads: Vec::new(),
                        editable: true,
                        movable: false,
                        geometry: Some(AnnotationGeometry::Ink(vec![vec![ink.min, ink.max]])),
                    },
                ],
                fields: Vec::new(),
            }),
        );
        let rect = PageStrip::new(&reader.page_sizes, TEST_VIEW, 1.).page(0);
        let point = |local: Pos2| rect.lerp_inside(local.to_vec2());
        let press = |reader: &mut Reader, at: Pos2, down| {
            frame(
                reader,
                &ctx,
                vec![
                    egui::Event::PointerMoved(point(at)),
                    pointer(point(at), down),
                ],
            );
        };
        let drag = |reader: &mut Reader, from: Pos2, to: Pos2| {
            press(reader, from, true);
            frame(reader, &ctx, vec![egui::Event::PointerMoved(point(to))]);
            assert!(
                requests
                    .try_iter()
                    .all(|request| !matches!(request, Request::Edit(..)))
            );
            press(reader, to, false);
        };
        let move_by = vec2(0.28, -0.04);
        frame(&mut reader, &ctx, vec![]);
        drag(&mut reader, ink.center(), ink.center() + move_by);
        let mut edits: Vec<_> = requests
            .try_iter()
            .filter(|request| matches!(request, Request::Edit(..)))
            .collect();
        assert_eq!(edits.len(), 1);
        assert!(
            matches!(edits.pop(), Some(Request::Edit(0, Edit::MoveInk { index: 1, delta }))
            if (delta - move_by).length() < 0.001)
        );
        reader.busy = false;
        press(&mut reader, square.center(), true);
        press(&mut reader, square.center(), false);
        assert_eq!(reader.selected_annotation, Some(0));
        let resize_to = pos2(0.53, 0.48);
        drag(&mut reader, square.max, resize_to);
        assert!(
            matches!(requests.try_iter().find(|request| matches!(request, Request::Edit(..))),
            Some(Request::Edit(0, Edit::ResizeShape { index: 0, bounds }))
                if bounds.min.distance(square.min) < 0.001 && bounds.max.distance(resize_to) < 0.001)
        );
        reader.busy = false;
        drag(&mut reader, square.center(), square.center() + move_by);
        assert!(
            matches!(requests.try_iter().find(|request| matches!(request, Request::Edit(..))),
            Some(Request::Edit(0, Edit::ResizeShape { index: 0, bounds }))
                if bounds.min.distance(square.min + move_by) < 0.001 && bounds.max.distance(square.max + move_by) < 0.001)
        );
        reader.busy = false;
        reader.paint.ellipse = [112, 54, 220];
        reader.set_tool(PageTool::Shape(Outline::Ellipse));
        drag(&mut reader, square.min, square.max);
        assert!(
            matches!(requests.try_iter().find(|req|matches!(req,Request::Edit(..))),
            Some(Request::Edit(0, Edit::Review(Review::Shape(Outline::Ellipse, bounds), color))) if bounds.min.distance(square.min)<0.001 && color==[112,54,220])
        );
        assert!(reader.selection.is_none());
    }

    #[test]
    fn author_fields_without_accidentally_filling_them() {
        use crate::form_design::{Change, Kind};
        let (mut reader, requests) = reader();
        let ctx = Context::default();
        let size = vec2(600., 800.);
        let screen = size * ((TEST_VIEW.y - 38.) / size.y);
        let point =
            |at: Pos2| (page_origin(TEST_VIEW.x, screen.x) + at.to_vec2() * screen).to_pos2();
        let original = Rect::from_min_max(pos2(0.15, 0.27), pos2(0.40, 0.35));
        reader.editing = true;
        reader.page_text.insert(
            0,
            Some(PageText {
                links: Vec::new(),
                pictures: vec![],
                tilted: vec![],
                size,
                glyphs: vec![],
                runs: vec![],
                objects: vec![],
                annotations: vec![],
                fields: vec![FormField {
                    index: 5,
                    name: "Contact".into(),
                    description: "Name on pass".into(),
                    required: true,
                    bounds: original,
                    value: FormValue::Text {
                        value: "Existing".into(),
                        multiline: false,
                    },
                }],
            }),
        );
        reader.set_tool(PageTool::Field);
        let drag = |reader: &mut Reader, from: Pos2, to: Pos2| {
            let from = point(from);
            let to = point(to);
            frame(
                reader,
                &ctx,
                vec![egui::Event::PointerMoved(from), pointer(from, true)],
            );
            frame(reader, &ctx, vec![egui::Event::PointerMoved(to)]);
            frame(reader, &ctx, vec![pointer(to, false)]);
        };
        frame(&mut reader, &ctx, vec![]);
        let focus = Id::new("form-tool-test");
        ctx.memory_mut(|m| m.request_focus(focus));
        let insert = egui::Event::Key {
            key: Key::Insert,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frame(&mut reader, &ctx, vec![insert.clone()]);
        assert!(reader.designer.draft.is_some());
        reader.designer.draft = None;
        let query_id = Id::new("active-form-search");
        let mut query = String::new();
        let _ = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                ui.add(TextEdit::singleline(&mut query).id(query_id))
                    .request_focus();
            });
        });
        frame(&mut reader, &ctx, vec![insert]);
        assert!(reader.designer.draft.is_none());
        frame(&mut reader, &ctx, vec![]);
        let created = Rect::from_min_max(pos2(0.5, 0.51), pos2(0.83, 0.60));
        drag(&mut reader, created.max, created.min);
        assert!(reader.designer.draft.is_some());
        let submit = egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        frame(&mut reader, &ctx, vec![submit]);
        let edits: Vec<_> = requests
            .try_iter()
            .filter(|r| matches!(r, Request::Edit(..)))
            .collect();
        assert_eq!(edits.len(), 1);
        assert!(
            matches!(edits.first(),Some(Request::Edit(0,Edit::Design(Change::Add{bounds,spec})))
            if spec.kind==Kind::Text && bounds.min.distance(created.min)<0.001 && bounds.max.distance(created.max)<0.001)
        );
        reader.designer.draft = None;
        reader.busy = false;
        frame(&mut reader, &ctx, vec![]);
        frame(&mut reader, &ctx, vec![]);
        let delta = vec2(0.12, 0.08);
        drag(&mut reader, original.center(), original.center() + delta);
        assert!(requests.try_iter().any(|r|matches!(r,Request::InspectField {page:0,widget:5,proposed:Some(rect)}
            if rect.min.distance(original.min+delta)<0.001 && rect.max.distance(original.max+delta)<0.001)));
        reader.busy = false;
        drag(&mut reader, original.max, original.max + delta);
        assert!(requests.try_iter().any(
            |r| matches!(r,Request::InspectField {page:0,widget:5,proposed:Some(rect)}
            if rect.min.distance(original.min)<0.001 && rect.max.distance(original.max+delta)<0.001)
        ));
        assert!(reader.draft.is_none());
    }

    #[test]
    fn form_tab_and_shift_tab_move_focus_and_enter_opens_choice() {
        let (mut reader, requests) = reader();
        let ctx = Context::default();
        ctx.enable_accesskit();
        let field = |index, name: &str, top, value| FormField {
            index,
            required: false,
            description: String::new(),
            name: name.into(),
            bounds: Rect::from_min_size(pos2(0.2, top), vec2(0.4, 0.06)),
            value,
        };
        reader.page_text.insert(
            0,
            Some(PageText {
                links: Vec::new(),
                pictures: vec![],
                tilted: Vec::new(),
                size: vec2(600.0, 800.0),
                glyphs: Vec::new(),
                runs: Vec::new(),
                objects: Vec::new(),
                annotations: Vec::new(),
                fields: vec![
                    field(
                        1,
                        "Delivery",
                        0.2,
                        FormValue::Choice(ChoiceField {
                            kind: ChoiceKind::Dropdown,
                            labels: vec!["Collect".into(), "Email".into()],
                            selection: ChoiceSelection::Options(vec![0]),
                        }),
                    ),
                    field(2, "Reviewed", 0.3, FormValue::Checkbox(false)),
                ],
            }),
        );
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let focused = |output: FullOutput, label: &str| {
            output.platform_output.events.iter().any(|event| {
            matches!(event, egui::output::OutputEvent::FocusGained(info) if info.label.as_deref() == Some(label))
        })
        };
        let first = frame(&mut reader, &ctx, vec![]);
        let tree = first.platform_output.accesskit_update.unwrap();
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.label() == Some("Delivery"))
        );
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.label() == Some("Reviewed"))
        );
        frame(&mut reader, &ctx, vec![key(Key::F6, Modifiers::NONE)]);
        assert!(focused(
            frame(&mut reader, &ctx, vec![key(Key::Tab, Modifiers::NONE)]),
            "Reviewed"
        ));
        frame(&mut reader, &ctx, vec![key(Key::Tab, Modifiers::SHIFT)]);
        assert!(focused(frame(&mut reader, &ctx, vec![]), "Delivery"));
        frame(&mut reader, &ctx, vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(
            reader
                .choice_draft
                .as_ref()
                .is_some_and(|draft| draft.widget == 1)
        );
        for _ in 0..2 {
            frame(&mut reader, &ctx, vec![]);
        }
        frame(
            &mut reader,
            &ctx,
            vec![key(Key::ArrowDown, Modifiers::NONE)],
        );
        assert!(
            reader
                .choice_draft
                .as_ref()
                .is_some_and(|draft| draft.field.selection == ChoiceSelection::Options(vec![1]))
        );
        frame(&mut reader, &ctx, vec![]);
        frame(&mut reader, &ctx, vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(requests.try_iter().any(|request|matches!(request,Request::Edit(0,Edit::FillForm {
            widget:1, value:FormValue::Choice(ChoiceField{selection:ChoiceSelection::Options(ref indexes), ..})
        }) if indexes.as_slice()==[1])));
    }

    #[test]
    fn invalid_form_entry_can_be_corrected_from_the_keyboard() {
        let (mut reader, requests) = reader();
        let (events, rx) = std::sync::mpsc::channel();
        reader.rx = rx;
        let ctx = Context::default();
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        reader.draft = Some(TextDraft {
            target: TextTarget::Form {
                widget: 7,
                name: "Price".into(),
                multiline: false,
            },
            value: "1001".into(),
            focus: true,
        });
        for _ in 0..3 {
            frame(&mut reader, &ctx, vec![]);
        }
        frame(&mut reader, &ctx, vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(
            requests
                .try_iter()
                .any(|r| matches!(r, Request::Edit(_, Edit::FillForm { widget: 7, .. })))
        );
        frame(&mut reader, &ctx, vec![]);
        events
            .send(PdfEvent::Failure("Price too high".into()))
            .unwrap();
        reader.process_events(&ctx);
        for _ in 0..3 {
            frame(&mut reader, &ctx, vec![]);
        }
        assert_eq!(reader.error.as_deref(), Some("Price too high"));
        frame(
            &mut reader,
            &ctx,
            vec![
                key(Key::A, Modifiers::COMMAND),
                egui::Event::Text("47.25".into()),
            ],
        );
        assert_eq!(reader.draft.as_ref().unwrap().value, "47.25");
        assert!(reader.error.is_none());
        frame(&mut reader, &ctx, vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(
            requests
                .try_iter()
                .any(|r| matches!(r, Request::Edit(_, Edit::FillForm {
            widget: 7, value: FormValue::Text { value, .. },
        }) if value == "47.25"))
        );
    }

    #[test]
    fn form_tab_crosses_pages_and_restores_focus_for_shift_tab() {
        let (mut reader, requests) = reader();
        let (events, rx) = std::sync::mpsc::channel();
        reader.rx = rx;
        let ctx = Context::default();
        reader.info.as_mut().unwrap().pages = 3;
        let layer = |index| PageText {
            links: Vec::new(),
            pictures: vec![],
            tilted: Vec::new(),
            size: vec2(600.0, 800.0),
            glyphs: Vec::new(),
            runs: Vec::new(),
            objects: Vec::new(),
            annotations: Vec::new(),
            fields: vec![FormField {
                index,
                required: false,
                description: String::new(),
                name: format!("Field {index}"),
                bounds: Rect::from_min_size(pos2(0.2, 0.4), vec2(0.4, 0.1)),
                value: FormValue::Checkbox(false),
            }],
        };
        reader.page_text.insert(0, Some(layer(4)));
        reader.focus_form = Some(FormFocus::First);
        frame(&mut reader, &ctx, vec![]);
        let tab = |modifiers| egui::Event::Key {
            key: Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        frame(&mut reader, &ctx, vec![tab(Modifiers::NONE)]);
        assert!(requests.try_iter().any(|request| matches!(
            request,
            Request::FindForm {
                page: 0,
                backwards: false
            }
        )));
        events
            .send(PdfEvent::FormFound {
                field: Some((2, 9)),
                backwards: false,
            })
            .unwrap();
        events.send(PdfEvent::TextLayer(2, Ok(layer(9)))).unwrap();
        reader.process_events(&ctx);
        frame(&mut reader, &ctx, vec![]);
        assert!(matches!(reader.focused_field, Some((_, 2, 9))));
        frame(&mut reader, &ctx, vec![tab(Modifiers::SHIFT)]);
        assert!(requests.try_iter().any(|request| matches!(
            request,
            Request::FindForm {
                page: 2,
                backwards: true
            }
        )));
    }

    #[test]
    fn page_cursor_draws_both_contrast_colors_and_restores_the_system_cursor() {
        for theme in [ThemePreference::Light, ThemePreference::Dark] {
            let (mut reader, _) = reader();
            let ctx = Context::default();
            ctx.set_theme(theme);
            reader.set_tool(PageTool::Ink);
            let point = pos2(512.0, 320.0);
            frame(&mut reader, &ctx, vec![]);
            let output = frame(&mut reader, &ctx, vec![egui::Event::PointerMoved(point)]);
            assert_eq!(output.platform_output.cursor_icon, CursorIcon::None);
            for color in [Color32::BLACK, Color32::WHITE] {
                assert!(output.shapes.iter().any(|shape| {
                    matches!(&shape.shape, Shape::LineSegment { points, stroke }
                        if stroke.color == color && points[0].distance(point) < 12.0)
                }));
            }
            let outside = frame(
                &mut reader,
                &ctx,
                vec![egui::Event::PointerMoved(pos2(24.0, 320.0))],
            );
            assert_eq!(outside.platform_output.cursor_icon, CursorIcon::Default);
        }
    }

    #[test]
    fn switching_tabs_restores_view_and_quit_checks_inactive_changes() {
        let (mut reader, requests) = reader();
        let info = |name, dirty| Info {
            backup: Default::default(),
            recovered: None,
            path: Some(PathBuf::from(name)),
            pages: 5,
            dirty,
            can_undo: dirty,
            can_redo: false,
            can_undo_move: false,
            can_redo_move: false,
            form_alert: None,
            access: Default::default(),
            outline: Vec::new(),
        };
        let ctx = Context::default();
        reader.select_tab(Some((1, info("first.pdf", true))), None);
        reader.page = 2;
        reader.fit = Fit::Manual;
        reader.zoom = 2.0;
        reader.scroll_offset = vec2(12.0, 140.0);
        reader.select_tab(Some((2, info("second.pdf", false))), None);
        assert_eq!(reader.page, 0);
        reader.quit(&ctx);
        assert!(matches!(requests.try_recv(), Ok(Request::SelectTab(1))));
        assert!(std::mem::take(&mut reader.quit_after_tab_change));
        reader.busy = false;
        reader.select_tab(Some((1, info("first.pdf", true))), None);
        assert_eq!(reader.page, 2);
        assert_eq!(reader.zoom, 2.0);
        assert_eq!(reader.restored_scroll, Some(vec2(12.0, 140.0)));
        reader.quit(&ctx);
        assert!(matches!(reader.intent, Some(Intent::Quit)));
        assert!(!reader.allow_close);
    }

    #[test]
    fn canvas_consumes_control_wheel_and_trackpad_zoom() {
        for event in [
            egui::Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0.0, 6.0),
                modifiers: Modifiers::CTRL,
            },
            egui::Event::Zoom(1.25),
        ] {
            let (mut reader, _requests) = reader();
            let ctx = Context::default();
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024.0, 768.0))),
                events: vec![egui::Event::PointerMoved(pos2(540.0, 330.0)), event.clone()],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| reader.canvas(ctx));
            assert_eq!(reader.fit, Fit::Percent);
            assert!(
                reader.page_view.unwrap().bounds.width() > 600. * (728. / 800.),
                "canvas ignored {event:?}"
            );
        }
        let (mut reader, _requests) = reader();
        let ctx = Context::default();
        frame(
            &mut reader,
            &ctx,
            vec![
                egui::Event::PointerMoved(pos2(540.0, 330.0)),
                egui::Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(0.0, -5.0),
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        assert_eq!(reader.fit, Fit::Page);
    }

    #[test]
    fn dragging_text_backwards_copies_only_the_selected_lines() {
        let (mut reader, _requests) = reader();
        let ctx = Context::default();
        let chars = [
            ('A', Some(pos2(0.21, 0.30))),
            ('\r', None),
            ('\n', None),
            ('文', Some(pos2(0.21, 0.34))),
            ('B', Some(pos2(0.25, 0.34))),
            ('C', Some(pos2(0.29, 0.34))),
        ];
        let pdf_size = vec2(600.0, 800.0);
        reader.page_text.insert(
            0,
            Some(PageText {
                links: Vec::new(),
                pictures: vec![],
                tilted: Vec::new(),
                size: pdf_size,
                glyphs: chars
                    .into_iter()
                    .map(|(text, pos)| Glyph {
                        text,
                        bounds: pos.map(|pos| Rect::from_center_size(pos, vec2(0.035, 0.025))),
                    })
                    .collect(),
                runs: Vec::new(),
                objects: Vec::new(),
                annotations: Vec::new(),
                fields: Vec::new(),
            }),
        );
        let layer = reader.active_text().unwrap();
        assert_eq!(layer.copied_text(layer.matches("文b")[0]), "文B");

        let size = pdf_size * ((TEST_VIEW.y - 38.0) / pdf_size.y);
        let point =
            |local: Pos2| (page_origin(TEST_VIEW.x, size.x) + local.to_vec2() * size).to_pos2();
        let start = point(pos2(0.25, 0.34));
        let end = point(pos2(0.21, 0.30));
        frame(&mut reader, &ctx, vec![]);
        frame(
            &mut reader,
            &ctx,
            vec![egui::Event::PointerMoved(start), pointer(start, true)],
        );
        frame(&mut reader, &ctx, vec![egui::Event::PointerMoved(end)]);
        frame(&mut reader, &ctx, vec![pointer(end, false)]);
        let output = frame(&mut reader, &ctx, vec![egui::Event::Copy]);
        assert!(
            output.platform_output.commands.iter().any(
                |command| matches!(command, OutputCommand::CopyText(text) if text == "A\n文B")
            ),
            "{:?}",
            output.platform_output.commands
        );
    }

    #[test]
    fn dragging_the_scrollbar_keeps_the_active_page_in_sync() {
        let (mut reader, _requests) = reader();
        let ctx = Context::default();
        reader.info.as_mut().unwrap().pages = 5;
        let start = pos2(TEST_VIEW.x - 4., 70.);
        let end = pos2(TEST_VIEW.x - 4., 640.);
        frame(&mut reader, &ctx, vec![]);
        for _ in 0..10 {
            frame(&mut reader, &ctx, vec![egui::Event::PointerMoved(start)]);
        }
        frame(&mut reader, &ctx, vec![pointer(start, true)]);
        frame(&mut reader, &ctx, vec![egui::Event::PointerMoved(end)]);
        frame(&mut reader, &ctx, vec![]);
        let anchor = reader.scroll_offset.y + 0.25 * TEST_VIEW.y;
        let visible = reader.strip.as_ref().unwrap().page_at(anchor);
        assert!(visible > 0);
        assert_eq!(reader.page as usize, visible);
        frame(&mut reader, &ctx, vec![pointer(end, false)]);
        assert_eq!(reader.page as usize, visible);
    }

    #[test]
    fn changing_the_sidebar_width_keeps_page_154_in_view() {
        let (mut reader, _requests) = reader();
        let ctx = Context::default();
        reader.info.as_mut().unwrap().pages = 270;
        reader.page_sizes = vec![vec2(800., 600.); 270];
        reader.navigate(153);
        let draw = |reader: &mut Reader, width: f32| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 430.))),
                    ..Default::default()
                },
                |ctx| reader.canvas(ctx),
            );
            let view = reader.page_view.unwrap();
            let anchor = reader.scroll_offset.y + view.viewport.y * 0.25;
            assert_eq!(reader.strip.as_ref().unwrap().page_at(anchor), 153);
            (anchor - view.bounds.top()) / view.bounds.height()
        };
        let before = draw(&mut reader, 680.);
        let during = draw(&mut reader, 330.);
        let after = draw(&mut reader, 680.);
        assert!((before - during).abs() < 0.003 && (before - after).abs() < 0.003);
        assert_eq!(reader.page, 153);
    }

    #[test]
    fn new_tabs_default_to_continuous_and_retain_a_per_tab_view_choice() {
        let (mut reader, _requests) = reader();
        let info = || Info {
            pages: 4,
            ..self::reader().0.info.unwrap()
        };
        reader.select_tab(Some((1, info())), None);
        assert!(reader.continuous);
        reader.continuous = false;
        reader.page = 2;
        reader.select_tab(Some((2, info())), None);
        assert!(reader.continuous);
        reader.select_tab(Some((1, info())), None);
        assert!(!reader.continuous);
        assert_eq!(reader.page, 2);
    }

    fn command(key: Key, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            modifiers,
            pressed: true,
            repeat: false,
        }
    }

    #[test]
    fn percentage_commands_preserve_visible_edges_and_reading_line() {
        for continuous in [false, true] {
            let (mut reader, _requests) = reader();
            reader.continuous = continuous;
            reader.page_text.insert(0, None);
            let ctx = Context::default();
            let viewport = vec2(356., 307.);
            let draw = |reader: &mut Reader, viewport, events| {
                let _ = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, viewport)),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        reader.shortcuts(ctx);
                        reader.canvas(ctx);
                    },
                );
                reader
                    .page_view
                    .unwrap()
                    .bounds
                    .translate(-reader.scroll_offset)
            };
            draw(&mut reader, viewport, vec![]);
            let page = draw(
                &mut reader,
                viewport,
                vec![command(Key::Num1, Modifiers::COMMAND)],
            );
            assert!((page.width() - 800.).abs() < 0.05);
            assert!(
                page.top() > 18. && page.left() > 19.,
                "continuous={continuous}, {page:?}"
            );
            reader.restored_scroll = Some(vec2(0., 300.));
            let before = draw(&mut reader, viewport, vec![]);
            reader.zoom_to(1.375);
            let after = draw(
                &mut reader,
                viewport,
                vec![egui::Event::PointerMoved(pos2(243., 220.))],
            );
            let reading_line = |page: Rect| (viewport.y * 0.25 - page.top()) / page.height();
            assert!((reading_line(before) - reading_line(after)).abs() < 0.002);
            assert!(after.left() > 19.);
            let narrower = draw(&mut reader, viewport - vec2(90., 0.), vec![]);
            assert!((narrower.width() - after.width()).abs() < 0.05);
            assert!(
                narrower.left() > 19.,
                "side panel clipped text, {narrower:?}"
            );
            assert!((reading_line(narrower) - reading_line(after)).abs() < 0.002);
        }
    }

    #[test]
    fn percentage_gesture_follows_the_page_under_the_pointer() {
        let (mut reader, _requests) = reader();
        let ctx = Context::default();
        reader.info.as_mut().unwrap().pages = 8;
        reader.page_sizes = [vec2(900., 400.), vec2(600., 800.)].repeat(4);
        reader.zoom_to(0.1);
        frame(&mut reader, &ctx, vec![]);
        let point = |reader: &Reader| {
            reader.strip.as_ref().unwrap().page(3).center() - reader.scroll_offset
        };
        let pointer = point(&reader);
        frame(
            &mut reader,
            &ctx,
            vec![egui::Event::PointerMoved(pointer), egui::Event::Zoom(10.)],
        );
        assert!((pointer - point(&reader)).length() < 1.);
        assert_eq!(reader.page, 3);
        assert_eq!(reader.magnification(), Some(1.));
        frame(
            &mut reader,
            &ctx,
            vec![command(Key::Num2, Modifiers::COMMAND)],
        );
        assert_eq!(reader.fit, Fit::Width);
        assert!((reader.magnification().unwrap() - (TEST_VIEW.x - 40.) / 800.).abs() < 0.001);
        frame(
            &mut reader,
            &ctx,
            vec![command(Key::Num0, Modifiers::COMMAND)],
        );
        assert_eq!(reader.fit, Fit::Page);
        assert!(
            (reader.magnification().unwrap() - (TEST_VIEW.y - 40.) / (800. * POINT_SCALE)).abs()
                < 0.001
        );
    }

    #[test]
    fn percentage_command_uses_current_page_in_mixed_overview() {
        let (mut reader, _requests) = reader();
        let ctx = Context::default();
        reader.info.as_mut().unwrap().pages = 8;
        reader.page_sizes = [vec2(900., 400.), vec2(600., 800.)].repeat(4);
        reader.navigate(2);
        reader.zoom_to(0.1);
        frame(&mut reader, &ctx, vec![]);
        frame(
            &mut reader,
            &ctx,
            vec![command(Key::Num1, Modifiers::COMMAND)],
        );
        let page = reader
            .page_view
            .unwrap()
            .bounds
            .translate(-reader.scroll_offset);
        assert_eq!(reader.page, 2);
        assert!(
            (page.top() - 20.).abs() < 1. && page.left() > 19.,
            "{page:?}"
        );
    }

    #[test]
    fn percentage_toolbar_fits_minimum_window_with_large_page_numbers() {
        let (mut reader, _requests) = reader();
        let ctx = Context::default();
        appearance::configure(&ctx);
        let draw = |reader: &mut Reader, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(620., 470.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    reader.shortcuts(ctx);
                    reader.toolbar(ctx);
                },
            )
        };
        reader.info.as_mut().unwrap().pages = 99999;
        reader.page = 88887;
        let output = draw(&mut reader, vec![]);
        let view = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.text() == "檢視" => Some(t.visual_bounding_rect()),
                _ => None,
            })
            .expect("View menu is present");
        assert!(view.right() < 610., "view menu at {view:?}");
    }

    #[test]
    fn percentage_entry_commits_valid_values_and_discards_invalid_edits() {
        let (mut reader, _requests) = reader();
        reader.page_text.insert(0, None);
        let ctx = Context::default();
        let draw = |reader: &mut Reader, events| {
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, TEST_VIEW)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    reader.shortcuts(ctx);
                    reader.toolbar(ctx);
                    reader.canvas(ctx);
                },
            );
        };
        draw(&mut reader, vec![]);
        let id = reader.zoom_id();
        let edit = |reader: &mut Reader, text: &str| {
            let at = ctx.read_response(id).unwrap().rect.center();
            draw(
                reader,
                vec![egui::Event::PointerMoved(at), pointer(at, true)],
            );
            draw(reader, vec![pointer(at, false)]);
            draw(reader, vec![egui::Event::Text(text.into())]);
        };
        edit(&mut reader, "137.5%");
        draw(&mut reader, vec![command(Key::Enter, Modifiers::NONE)]);
        assert_eq!(reader.magnification(), Some(1.375));
        edit(&mut reader, "801");
        draw(&mut reader, vec![command(Key::Enter, Modifiers::NONE)]);
        assert!(ctx.memory(|m| m.has_focus(id)));
        assert_eq!(reader.magnification(), Some(1.375));
        draw(&mut reader, vec![command(Key::Escape, Modifiers::NONE)]);
        assert!(!ctx.memory(|m| m.has_focus(id)));
        assert_eq!(reader.magnification(), Some(1.375));
        edit(&mut reader, "75");
        draw(&mut reader, vec![command(Key::Tab, Modifiers::NONE)]);
        draw(&mut reader, vec![]);
        assert_eq!(reader.magnification(), Some(0.75));

        edit(&mut reader, "250");
        reader.select_tab(Some((78, self::reader().0.info.unwrap())), None);
        draw(&mut reader, vec![]);
        assert_ne!(id, reader.zoom_id());
        assert!(!ctx.memory(|m| m.has_focus(reader.zoom_id())));
        assert_eq!(reader.fit, Fit::Page);
    }

    #[test]
    fn percentage_steps_stop_at_the_limit_even_when_fit_is_outside_it() {
        let (mut reader, _requests) = reader();
        for (before, step) in [(0.08, 0.8), (0.1, 0.8), (8., 1.25), (9., 1.25)] {
            reader.zoom_by(step);
            assert!(!reader.apply_zoom(1., before));
            assert_eq!(reader.fit, Fit::Page);
        }
        assert!(reader.apply_zoom(1.25, 7.5));
        assert_eq!(reader.magnification(), Some(8.));
        assert!(reader.apply_zoom(0.8, 0.11));
        assert_eq!(reader.magnification(), Some(0.1));
    }

    #[test]
    fn fit_width_preserves_per_tab_history_and_scrolling_does_not_add_stops() {
        let (mut reader, _requests) = reader();
        let ctx = Context::default();
        let info = || Info {
            pages: 4,
            ..self::reader().0.info.unwrap()
        };
        reader.select_tab(Some((1, info())), None);
        reader.page_sizes = vec![
            vec2(600., 800.),
            vec2(800., 600.),
            vec2(540., 920.),
            vec2(600., 800.),
        ];
        frame(
            &mut reader,
            &ctx,
            vec![command(Key::Num2, Modifiers::COMMAND)],
        );
        assert_eq!(reader.fit, Fit::Width);
        for page in 0..4 {
            let r = reader.strip.as_ref().unwrap().page(page);
            assert!((r.width() - (TEST_VIEW.x - 40.)).abs() < 0.05);
        }
        reader.restored_scroll = Some(vec2(0., 274.));
        frame(&mut reader, &ctx, vec![]);
        let start = reader.current_place();
        assert!(start.y > 0.2);
        reader.navigate(2);
        frame(&mut reader, &ctx, vec![]);
        reader.zoom_by(1.2);
        frame(&mut reader, &ctx, vec![]);
        let dest = reader.current_place();
        assert_eq!(dest.fit, Fit::Percent);
        reader.select_tab(Some((2, info())), None);
        reader.travel(true);
        assert_eq!(reader.fit, Fit::Page);
        reader.select_tab(Some((1, info())), None);
        frame(
            &mut reader,
            &ctx,
            vec![command(Key::ArrowLeft, Modifiers::ALT)],
        );
        assert_eq!(reader.page, 0);
        assert_eq!(reader.fit, Fit::Width);
        assert!((reader.current_place().y - start.y).abs() < 0.003);
        let returned = reader.current_place();
        reader.travel(true);
        assert_eq!(reader.current_place(), returned);
        frame(
            &mut reader,
            &ctx,
            vec![command(Key::ArrowRight, Modifiers::ALT)],
        );
        assert_eq!(reader.page, 2);
        assert_eq!(reader.fit, Fit::Percent);
        assert_eq!(reader.zoom, dest.zoom);
        reader.travel(true);
        reader.navigate(3);
        reader.travel(false);
        assert_eq!(reader.page, 3);
        reader.continuous = false;
        reader.fit_width();
        frame(&mut reader, &ctx, vec![]);
        assert_eq!(reader.page_view.unwrap().bounds.width(), TEST_VIEW.x - 40.);
    }

    #[test]
    fn reopened_view_is_clamped_and_explicit_mode_wins() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("短版.pdf");
        let load = || library::Library::load(Some(temp.path()));
        let info = |pages| Info {
            pages,
            path: Some(path.clone()),
            ..self::reader().0.info.unwrap()
        };
        let mut first = reader().0;
        first.library = load();
        first.select_tab(Some((1, info(3))), None);
        first.restore_place(Place {
            page: 2,
            continuous: false,
            facing: Facing::default(),
            fit: Fit::Width,
            zoom: 1.,
            x: 0.5,
            y: 0.43,
        });
        first.save_positions();
        let mut second = reader().0;
        second.library = load();
        second.select_tab(Some((1, info(3))), None);
        assert_eq!(second.current_place(), first.current_place());
        let mut shorter = reader().0;
        shorter.library = load();
        shorter.force_view = true;
        shorter.select_tab(Some((1, info(2))), None);
        assert_eq!(shorter.page, 1);
        assert!(shorter.continuous);
        assert_eq!(shorter.current_place().y, 0.);
        assert_eq!(shorter.fit, Fit::Width);
        Ok(())
    }

    #[test]
    fn dragging_over_a_link_selects_text_and_opening_it_needs_confirmation() {
        let (mut reader, _) = reader();
        let ctx = Context::default();
        let url = url::Url::parse("https://example.invalid/test").unwrap();
        reader.page_text.insert(
            0,
            Some(PageText {
                links: vec![Link {
                    bounds: Rect::from_min_max(pos2(0.2, 0.4), pos2(0.8, 0.6)),
                    quads: vec![],
                    target: LinkTarget::Web(url.clone()),
                }],
                size: vec2(600., 800.),
                pictures: vec![],
                runs: vec![],
                objects: vec![],
                annotations: vec![],
                fields: vec![],
                tilted: vec![],
                glyphs: [0.3, 0.4, 0.5, 0.6]
                    .into_iter()
                    .map(|x| Glyph {
                        text: 'A',
                        bounds: Some(Rect::from_center_size(pos2(x, 0.5), vec2(0.04, 0.04))),
                    })
                    .collect(),
            }),
        );
        frame(&mut reader, &ctx, vec![]);
        let rect = reader.page_view.unwrap().bounds;
        let a = rect.lerp_inside(vec2(0.3, 0.5));
        let b = rect.lerp_inside(vec2(0.6, 0.5));
        frame(
            &mut reader,
            &ctx,
            vec![egui::Event::PointerMoved(a), pointer(a, true)],
        );
        frame(&mut reader, &ctx, vec![egui::Event::PointerMoved(b)]);
        frame(&mut reader, &ctx, vec![pointer(b, false)]);
        assert_eq!(reader.selection.unwrap().end, (0, 3));
        assert!(reader.website.is_none());
        let click = |r: &mut Reader, p| {
            frame(
                r,
                &ctx,
                vec![egui::Event::PointerMoved(p), pointer(p, true)],
            );
            frame(r, &ctx, vec![pointer(p, false)])
        };
        let dialog = click(&mut reader, a);
        let urls = |out: FullOutput| {
            out.platform_output
                .commands
                .into_iter()
                .filter_map(|cmd| match cmd {
                    OutputCommand::OpenUrl(url) => Some(url.url),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert!(urls(dialog).is_empty());
        assert_eq!(reader.website.as_ref(), Some(&url));
        frame(&mut reader, &ctx, vec![]);
        let cancel = frame(
            &mut reader,
            &ctx,
            vec![command(Key::Escape, Modifiers::NONE)],
        );
        assert!(urls(cancel).is_empty() && reader.website.is_none());
        reader.follow_link(LinkTarget::Web(url.clone()));
        for _ in 0..15 {
            frame(&mut reader, &ctx, vec![]);
        }
        let output = frame(&mut reader, &ctx, vec![]);
        let button = output
            .shapes
            .iter()
            .find_map(|shape| {
                if let Shape::Text(t) = &shape.shape
                    && t.galley.text() == "在瀏覽器開啟"
                {
                    return Some(t.pos + t.galley.size() * 0.5);
                }
                None
            })
            .expect("confirmation button");
        let accepted = click(&mut reader, button);
        assert_eq!(urls(accepted), [url.as_str()]);
        assert!(reader.website.is_none());
    }

    #[test]
    fn select_across_pages_in_both_directions_and_apply_once() {
        let (mut reader, requests) = reader();
        let ctx = Context::default();
        reader.info.as_mut().unwrap().pages = 3;
        let sizes = vec![vec2(984., 215.); 3];
        let layout = PageStrip::new(&sizes, TEST_VIEW, 1.);
        reader.page_sizes = sizes;
        for i in 0..3 {
            let mut text = PageText {
                links: Vec::new(),
                size: vec2(984., 215.),
                pictures: vec![],
                runs: vec![],
                objects: vec![],
                annotations: vec![],
                fields: vec![],
                glyphs: vec![],
                tilted: vec![],
            };
            if i != 1 {
                for (j, ch) in "ABCD".chars().enumerate() {
                    text.glyphs.push(Glyph {
                        text: ch,
                        bounds: Some(Rect::from_center_size(
                            pos2(0.2 + 0.04 * j as f32, 0.5),
                            vec2(0.025, 0.08),
                        )),
                    });
                }
            }
            reader.page_text.insert(i, Some(text));
        }
        frame(&mut reader, &ctx, vec![]);
        let a = layout.page(0).lerp_inside(vec2(0.24, 0.5));
        let b = layout.page(2).lerp_inside(vec2(0.28, 0.5));
        let forward = TextSpan {
            anchor: (0, 1),
            end: (2, 2),
        };
        let reverse = TextSpan {
            anchor: (2, 2),
            end: (0, 1),
        };
        for (from, to, expected) in [(a, b, forward), (b, a, reverse)] {
            frame(
                &mut reader,
                &ctx,
                vec![Event::PointerMoved(from), pointer(from, true)],
            );
            frame(&mut reader, &ctx, vec![Event::PointerMoved(to)]);
            frame(&mut reader, &ctx, vec![pointer(to, false)]);
            assert_eq!(reader.selection, Some(expected));
            assert_eq!(reader.page, expected.end.0);
            for (i, wanted) in [(0, "BCD"), (1, ""), (2, "ABC")] {
                let layer = reader.page_text[&i].as_ref().unwrap();
                assert_eq!(
                    expected
                        .on_page(i, layer)
                        .map(|r| layer.copied_text(r))
                        .unwrap_or_default(),
                    wanted
                );
            }
        }
        frame(&mut reader, &ctx, vec![Event::Copy]);
        assert!(
            requests
                .try_iter()
                .any(|r| matches!(r,Request::CopySpan(s) if s==reverse))
        );
        reader.busy = false;
        reader.set_tool(PageTool::Markup(Markup::Highlight));
        frame(
            &mut reader,
            &ctx,
            vec![Event::PointerMoved(a), pointer(a, true)],
        );
        frame(&mut reader, &ctx, vec![Event::PointerMoved(b)]);
        frame(&mut reader, &ctx, vec![pointer(b, false)]);
        assert_eq!(requests.try_iter().filter(|r|matches!(r, Request::Edit(_,Edit::MarkAcross(s,Markup::Highlight,_)) if *s==forward)).count(),1);
        assert!(reader.selection.is_none());
    }

    #[test]
    fn continuous_view_selects_text_on_the_second_visible_page() {
        let (mut reader, _requests) = reader();
        let ctx = Context::default();
        reader.info.as_mut().unwrap().pages = 2;
        assert!(reader.continuous);
        reader.page_sizes = vec![vec2(760.0, 220.0), vec2(380.0, 480.0)];
        let strip = PageStrip::new(&reader.page_sizes, TEST_VIEW, 1.0);
        let page = strip.page(1);
        let local = [pos2(0.3, 0.2), pos2(0.35, 0.2)];
        reader.page_text.insert(
            1,
            Some(PageText {
                links: Vec::new(),
                pictures: vec![],
                tilted: Vec::new(),
                size: reader.page_sizes[1],
                glyphs: ['A', 'B']
                    .into_iter()
                    .zip(local)
                    .map(|(text, center)| Glyph {
                        text,
                        bounds: Some(Rect::from_center_size(center, vec2(0.04, 0.04))),
                    })
                    .collect(),
                runs: Vec::new(),
                objects: Vec::new(),
                annotations: Vec::new(),
                fields: Vec::new(),
            }),
        );
        let [start, end] = local.map(|point| page.min + point.to_vec2() * page.size());
        frame(&mut reader, &ctx, vec![]);
        let hover = frame(&mut reader, &ctx, vec![egui::Event::PointerMoved(start)]);
        assert_eq!(hover.platform_output.cursor_icon, CursorIcon::None);
        assert_eq!(reader.page, 0);
        frame(
            &mut reader,
            &ctx,
            vec![egui::Event::PointerMoved(start), pointer(start, true)],
        );
        frame(&mut reader, &ctx, vec![egui::Event::PointerMoved(end)]);
        frame(&mut reader, &ctx, vec![pointer(end, false)]);
        assert_eq!(reader.page, 1);
        let output = frame(&mut reader, &ctx, vec![egui::Event::Copy]);
        assert!(
            output.platform_output.commands.iter().any(|command| {
                matches!(command, OutputCommand::CopyText(text) if text == "AB")
            })
        );
    }

    #[test]
    fn placing_text_starts_a_focused_draft_on_click() {
        let (mut reader, requests) = reader();
        let ctx = Context::default();
        reader.tool = PageTool::Text;
        let point = pos2(500.0, 280.0);
        frame(&mut reader, &ctx, vec![]);
        frame(
            &mut reader,
            &ctx,
            vec![egui::Event::PointerMoved(point), pointer(point, true)],
        );
        frame(&mut reader, &ctx, vec![pointer(point, false)]);
        assert!(reader.draft.is_some());
        assert!(
            !requests
                .try_iter()
                .any(|request| matches!(request, Request::Edit(..)))
        );
        frame(
            &mut reader,
            &ctx,
            vec![egui::Event::Text("Margin note".into())],
        );
        assert_eq!(reader.draft.as_ref().unwrap().value, "Margin note");
    }

    #[test]
    fn zoom_keeps_the_same_page_point_under_the_pointer() {
        let viewport = 900.0;
        let before = vec2(1050.0, 1485.0);
        let after = before * 1.25;
        let offset = vec2(140.0, 89.0);
        let anchor = vec2(325.0, 230.0);
        let after_offset = zoom_scroll_offset(viewport, before, after, offset, anchor);
        let relative =
            |size: Vec2, scroll| (anchor + scroll - page_origin(viewport, size.x)) / size;
        assert!((relative(before, offset) - relative(after, after_offset)).length() < 0.00001);
    }
}
