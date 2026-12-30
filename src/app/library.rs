//! Per-profile recent files. The PDF worker never needs the reading history.
use super::*;
use serde::{Deserialize, Serialize};
use std::{fs, io::Write};

const LIMIT: usize = 12;
const DEBOUNCE: Duration = Duration::from_millis(900);

#[derive(Serialize, Deserialize, Clone)]
#[serde(from = "StoredEntry", into = "StoredEntry")]
struct Entry {
    path: PathBuf,
    place: Option<Place>,
}

// Alpha.15 ignores extra fields but rejects the entire list on a new
// fit variant. Give it a fit-page view and store the fixed scale beside it.
#[derive(Serialize, Deserialize)]
struct StoredEntry {
    path: PathBuf,
    place: Option<Place>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_fixed_zoom"
    )]
    fixed_zoom: Option<f32>,
}

// A malformed optional scale must not invalidate unrelated entries or the
// user's decision to disable reading history.
fn read_fixed_zoom<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<f32>, D::Error> {
    let value = <&ron::value::RawValue>::deserialize(input)?;
    Ok(value.into_rust().unwrap_or_default())
}

impl From<Entry> for StoredEntry {
    fn from(Entry { path, mut place }: Entry) -> Self {
        let mut fixed_zoom = None;
        if let Some(view) = &mut place
            && view.fit == Fit::Percent
        {
            fixed_zoom = Some(view.zoom);
            view.fit = Fit::Page;
            view.zoom = 1.;
        }
        Self {
            path,
            place,
            fixed_zoom,
        }
    }
}

impl From<StoredEntry> for Entry {
    fn from(saved: StoredEntry) -> Self {
        let mut place = saved.place;
        if let (Some(view), Some(zoom)) = (place, saved.fixed_zoom) {
            let fixed = Place {
                fit: Fit::Percent,
                zoom,
                ..view
            };
            if fixed.valid() {
                place = Some(fixed);
            }
        }
        Self {
            path: saved.path,
            place,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct List {
    disabled: bool,
    files: Vec<Entry>,
}

impl List {
    fn read(path: &Path) -> Self {
        let mut list = fs::metadata(path)
            .ok()
            .filter(|m| m.len() < 512 * 1024)
            .and_then(|_| fs::read_to_string(path).ok())
            .and_then(|s| ron::from_str::<Self>(&s).ok())
            .unwrap_or_default();
        if list.disabled {
            list.files.clear();
        }
        list.files
            .retain(|f| f.path.is_absolute() && f.path.file_name().is_some());
        list.files.truncate(LIMIT);
        for entry in &mut list.files {
            entry.place = entry.place.filter(|p| p.valid());
        }
        list
    }

    fn apply(&mut self, change: &Change) {
        match change {
            Change::Open(path) if !self.disabled => {
                let entry = self
                    .files
                    .iter()
                    .position(|f| &f.path == path)
                    .map(|i| self.files.remove(i))
                    .unwrap_or_else(|| Entry {
                        path: path.clone(),
                        place: None,
                    });
                self.files.insert(0, entry);
                self.files.truncate(LIMIT);
            }
            Change::Position(path, view) => {
                if let Some(file) = self.files.iter_mut().find(|entry| &entry.path == path) {
                    file.place = Some(*view);
                }
            }
            Change::Remove(path) => self.files.retain(|f| &f.path != path),
            Change::Clear { disable } => {
                self.disabled = *disable;
                self.files.clear();
            }
            Change::Open(_) => {}
        }
    }
}

enum Change {
    Open(PathBuf),
    Position(PathBuf, Place),
    Remove(PathBuf),
    Clear { disable: bool },
}

#[derive(Default)]
pub(super) struct Library {
    path: Option<PathBuf>,
    list: List,
    pending: Vec<Change>,
    changed: Option<Instant>,
    pub showing: bool,
    confirm_clear: Option<bool>,
    warning: bool,
}

impl Library {
    pub fn load(profile: Option<&Path>) -> Self {
        let Some(dir) = profile else {
            return Self::default();
        };
        let path = dir.join("recent.ron");
        Self {
            list: List::read(&path),
            path: Some(path),
            ..Default::default()
        }
    }

    fn change(&mut self, change: Change) {
        if self.path.is_none() {
            return;
        }
        match &change {
            Change::Position(path, place) => {
                if !self
                    .list
                    .files
                    .iter()
                    .any(|f| f.path == *path && f.place != Some(*place))
                {
                    return;
                }
                if let Some(Change::Position(last, old)) = self.pending.last_mut()
                    && last == path
                {
                    *old = *place;
                    self.list.apply(&change);
                    self.changed = Some(Instant::now());
                    return;
                }
            }
            Change::Clear { .. } => self.pending.clear(),
            _ => {}
        }
        self.list.apply(&change);
        self.pending.push(change);
        self.changed = Some(Instant::now());
    }

    pub fn opened(&mut self, path: &Path) -> Option<Place> {
        if self.path.is_none() || self.list.disabled {
            return None;
        }
        let path = std::path::absolute(path).ok()?;
        path.to_str()?;
        self.change(Change::Open(path));
        self.list.files.first()?.place
    }

    fn position(&mut self, path: &Path, place: Place) {
        if self.path.is_none() || self.list.disabled || !place.valid() {
            return;
        }
        if let Some(file) = self.list.files.iter().find(|f| path == f.path) {
            if file.place == Some(place) {
                return;
            }
            self.change(Change::Position(file.path.clone(), place));
        } else if path.is_relative()
            && let Ok(path) = std::path::absolute(path)
        {
            self.change(Change::Position(path, place));
        }
    }

    // Merge changes under a short lock. Another process clearing its list
    // must not have removed entries added back by an older open window.
    fn write(&mut self) -> anyhow::Result<()> {
        let Some(path) = self.path.as_deref() else {
            return Ok(());
        };
        let folder = path.parent().unwrap();
        fs::create_dir_all(folder)?;
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(folder.join("recent.lock"))?;
        lock.try_lock()?;
        let mut list = List::read(path);
        for change in &self.pending {
            list.apply(change);
        }
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        file.write_all(ron::to_string(&list)?.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        self.list = list;
        self.pending.clear();
        Ok(())
    }

    fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        self.warning = self.write().is_err();
        self.changed = self.warning.then(Instant::now);
    }

    fn reload(&mut self) {
        self.flush();
        if !self.warning
            && let Some(path) = &self.path
        {
            self.list = List::read(path);
        }
        self.confirm_clear = None;
        self.showing = true;
    }
}

impl Reader {
    pub(super) fn remember_position(&mut self) {
        if let Some(path) = self.info.as_ref().and_then(|i| i.path.as_deref()) {
            self.library.position(path, self.current_place());
        }
    }

    pub(super) fn save_positions(&mut self) {
        self.remember_position();
        self.library.flush();
    }

    pub(super) fn update_positions(&mut self, ctx: &Context) {
        if self.page_view.is_some() && !self.busy && self.selecting.is_none() {
            self.remember_position();
        }
        if let Some(changed) = self.library.changed {
            let delay = if self.library.warning {
                Duration::from_secs(10)
            } else {
                DEBOUNCE
            };
            let remaining = delay.saturating_sub(changed.elapsed());
            if remaining.is_zero() {
                self.library.flush();
                if self.library.warning {
                    ctx.request_repaint_after(Duration::from_secs(10));
                }
            } else {
                ctx.request_repaint_after(remaining);
            }
        }
    }

    pub(super) fn library_button(&mut self, ui: &mut Ui, menu: bool) {
        if ui
            .add_enabled(!self.busy, button("最近檔案"))
            .on_hover_text("管理閱讀位置和最近開啟的文件")
            .clicked()
        {
            if menu {
                ui.close();
            }
            self.remember_position();
            self.library.reload();
        }
    }

    pub(super) fn recent_count(&self) -> usize {
        self.library.list.files.len()
    }

    pub(super) fn recent_home(&mut self, ui: &mut Ui, area: Rect, rows: usize) {
        let colors = Palette::current(ui.ctx());
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(area)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                ui.horizontal(|ui| {
                    ui.strong("最近檔案");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("查看全部").clicked() {
                            self.library.reload();
                        }
                    });
                });
                ui.add_space(4.);
                for entry in self.library.list.files.iter().take(rows) {
                    if recent_row(ui, entry, colors, false, self.busy).0 {
                        let path = entry.path.clone();
                        self.open_recent(path);
                        break;
                    }
                }
            },
        );
    }

    fn open_recent(&mut self, path: PathBuf) {
        if self.request(Request::OpenRecent(path)) {
            self.library.showing = false;
        }
    }

    pub(super) fn library_dialog(&mut self, ctx: &Context) {
        let colors = Palette::current(ctx);
        let library = &mut self.library;
        let mut open = None;
        let mut remove = None;
        let mut close = false;
        let modal = Modal::new(Id::new("recent_files")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 62.).min(528.));
            if let Some(disable) = library.confirm_clear {
                ui.heading(if disable {
                    "關閉閱讀紀錄？"
                } else {
                    "清除所有閱讀紀錄？"
                });
                ui.label("會從這部電腦移除最近檔案清單及閱讀位置，原始 PDF 仍會保留。");
                ui.add_space(10.);
                ui.horizontal(|ui| {
                    if ui.button("取消").clicked() {
                        library.confirm_clear = None;
                    }
                    if ui
                        .add(primary(
                            if disable {
                                "關閉並清除"
                            } else {
                                "清除紀錄"
                            },
                            colors,
                        ))
                        .clicked()
                    {
                        library.change(Change::Clear { disable });
                        library.flush();
                        library.confirm_clear = None;
                        self.error = None;
                    }
                });
                return;
            }
            ui.horizontal(|ui| {
                ui.heading("最近檔案");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui.button("關閉").clicked();
                });
            });
            ui.label(
                RichText::new("只在本機記住最近開啟的 12 份文件和閱讀位置。").color(colors.muted),
            );
            ui.add_space(8.);
            if library.warning || library.path.is_none() {
                ui.colored_label(colors.error, "無法更新本機紀錄。請確認設定資料夾可以寫入。");
            }
            if let Some(error) = &self.error {
                ui.add(Label::new(RichText::new(error).color(colors.error)).wrap());
            }
            if library.list.files.is_empty() {
                ui.add_space(10.);
                ui.label(if library.list.disabled {
                    "閱讀紀錄已關閉"
                } else {
                    "目前沒有最近開啟的 PDF"
                });
                ui.add_space(12.);
            } else {
                ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 248.).clamp(84., 405.))
                    .show(ui, |ui| {
                        for entry in &library.list.files {
                            let action = recent_row(ui, entry, colors, true, self.busy);
                            if action.0 {
                                open = Some(entry.path.clone());
                            }
                            if action.1 {
                                remove = Some(entry.path.clone());
                            }
                        }
                    });
            }
            ui.separator();
            ui.horizontal(|ui| {
                let mut remember = !library.list.disabled;
                if ui
                    .add_enabled(
                        library.path.is_some(),
                        Checkbox::new(&mut remember, "記住檔案和閱讀位置"),
                    )
                    .changed()
                {
                    if remember {
                        library.change(Change::Clear { disable: false });
                        library.flush();
                    } else {
                        library.confirm_clear = Some(true);
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(!library.list.files.is_empty(), button("清除全部"))
                        .clicked()
                    {
                        library.confirm_clear = Some(false);
                    }
                });
            });
        });
        if close || modal.should_close() {
            if library.confirm_clear.take().is_none() {
                library.showing = false;
                self.error = None;
            }
        } else if let Some(path) = remove {
            library.change(Change::Remove(path));
            library.flush();
            self.error = None;
        } else if let Some(path) = open {
            self.open_recent(path);
        }
    }
}

fn recent_row(
    ui: &mut Ui,
    entry: &Entry,
    colors: Palette,
    details: bool,
    busy: bool,
) -> (bool, bool) {
    let name = file_name(&entry.path);
    let page = entry
        .place
        .map(|p| format!("第 {} 頁", p.page.saturating_add(1)))
        .unwrap_or_default();
    let mut open = false;
    let mut remove = false;
    ui.push_id(&entry.path, |ui| {
        ui.horizontal(|ui| {
            let space = if details { 144. } else { 96. };
            let width = (ui.available_width() - space).max(110.);
            ui.vertical(|ui| {
                ui.set_width(width);
                open = ui
                    .add_enabled(
                        !busy,
                        Button::new(RichText::new(name).color(colors.accent))
                            .frame(false)
                            .min_size(vec2(0., 26.))
                            .truncate(),
                    )
                    .on_hover_text(entry.path.display().to_string())
                    .clicked();
                if details {
                    ui.add(
                        Label::new(
                            RichText::new(entry.path.display().to_string())
                                .small()
                                .color(colors.muted),
                        )
                        .truncate(),
                    )
                    .on_hover_text(entry.path.display().to_string());
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if details {
                    remove = ui
                        .button("移除")
                        .on_hover_text("只移除紀錄，保留 PDF")
                        .clicked();
                }
                ui.label(RichText::new(page).color(colors.muted));
            });
        });
        if details {
            ui.separator();
        }
    });
    (open, remove)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(page: i32) -> Place {
        Place {
            page,
            continuous: false,
            facing: Facing::default(),
            fit: Fit::Width,
            zoom: 1.,
            x: 0.5,
            y: 0.32,
        }
    }

    #[test]
    fn percentage_zoom_keeps_recent_files_readable_in_alpha15() -> anyhow::Result<()> {
        // The old reader discards its whole list on an unknown fit variant.
        #[derive(Deserialize)]
        enum OldFit {
            Page,
            Width,
            Manual,
        }
        #[derive(Deserialize)]
        struct OldPlace {
            page: i32,
            fit: OldFit,
            zoom: f32,
        }
        #[derive(Deserialize)]
        struct OldEntry {
            path: PathBuf,
            place: Option<OldPlace>,
        }
        #[derive(Deserialize)]
        struct OldList {
            files: Vec<OldEntry>,
        }

        let dir = tempfile::tempdir()?;
        let path = dir.path().join("recent.ron");
        let file = dir.path().join("百分比.pdf");
        let mut library = Library::load(Some(dir.path()));
        library.opened(&dir.path().join("other.pdf"));
        library.opened(&file);
        let saved = Place {
            fit: Fit::Percent,
            facing: Facing {
                enabled: true,
                cover: true,
            },
            zoom: 1.375,
            ..place(3)
        };
        library.position(&file, saved);
        library.flush();

        let legacy: OldList = ron::from_str(&fs::read_to_string(path)?)?;
        assert_eq!(legacy.files.len(), 2);
        assert_eq!(legacy.files[0].path, file);
        let old = legacy.files[0].place.as_ref().unwrap();
        assert_eq!(old.page, 3);
        assert!(matches!(old.fit, OldFit::Page));
        assert_eq!(old.zoom, 1.);
        assert_eq!(Library::load(Some(dir.path())).opened(&file), Some(saved));
        Ok(())
    }

    #[test]
    fn legacy_and_fixed_views_survive_writes_from_other_windows() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("recent.ron");
        let original = dir.path().join("relative.pdf");
        let current = dir.path().join("fixed.pdf");
        let load = || Library::load(Some(dir.path()));
        let file = ron::to_string(&original)?;
        for (fit, zoom) in [(Fit::Manual, 1.85), (Fit::Width, 1.), (Fit::Page, 1.)] {
            fs::write(
                &path,
                format!(
                    "(disabled:false,files:[(path:{file},place:Some((page:2,continuous:false,fit:{fit:?},zoom:{zoom:?},x:0.5,y:0.32)))])"
                ),
            )?;
            let old = Place {
                fit,
                zoom,
                ..place(2)
            };
            let mut first = load();
            assert_eq!(first.opened(&original), Some(old));
            let mut second = load();
            second.opened(&current);
            let fixed = Place {
                fit: Fit::Percent,
                zoom: 0.1,
                continuous: true,
                ..place(9)
            };
            second.position(&current, fixed);
            second.flush();
            first.flush();
            let mut next = load();
            assert_eq!(next.opened(&current), Some(fixed));
            assert_eq!(next.opened(&original), Some(old));
            next.change(Change::Clear { disable: true });
            next.flush();
            second.position(&current, Place { zoom: 8., ..fixed });
            second.opened(&original);
            second.flush();
            assert!(load().list.disabled && load().list.files.is_empty());
            assert!(!fs::read_to_string(&path)?.contains(".pdf"));
        }
        Ok(())
    }

    #[test]
    fn malformed_fixed_zoom_falls_back_without_dropping_the_file() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("recent.ron");
        let file = dir.path().join("bad-zoom.pdf");
        let quoted = ron::to_string(&file)?;
        for value in ["0.0", "8.1", "NaN", "inf", r#""bad""#] {
            fs::write(
                &path,
                format!(
                    "(disabled:false,files:[(path:{quoted},place:Some((page:3,continuous:false,fit:Page,zoom:1.0,x:0.5,y:0.32)),fixed_zoom:Some({value}))])"
                ),
            )?;
            let mut library = Library::load(Some(dir.path()));
            assert_eq!(
                library.opened(&file),
                Some(Place {
                    fit: Fit::Page,
                    ..place(3)
                }),
                "{value}"
            );
        }
        Ok(())
    }

    #[test]
    fn reopen_limit_clear_and_opt_out_across_windows() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let load = || Library::load(Some(dir.path()));
        let mut lib = load();
        for i in 0..LIMIT + 1 {
            let p = dir.path().join(format!("組合 {i}.pdf"));
            lib.opened(&p);
            lib.position(&p, place(i as i32));
        }
        lib.flush();
        assert!(!lib.warning);
        let mut second = load();
        assert_eq!(second.list.files.len(), LIMIT);
        let path = dir.path().join("組合 1.pdf");
        assert_eq!(second.opened(&path), Some(place(1)));
        second.position(&path, place(2));
        second.position(&path, place(3));
        second.flush();
        assert_eq!(load().list.files[0].place, Some(place(3)));
        lib.change(Change::Remove(path.clone()));
        lib.flush();
        second.position(&path, place(4));
        second.flush();
        assert!(load().list.files.iter().all(|f| f.path != path));
        second.change(Change::Clear { disable: true });
        second.flush();
        lib.opened(&path);
        lib.flush();
        assert!(load().list.files.is_empty() && load().list.disabled);
        assert!(!fs::read_to_string(dir.path().join("recent.ron"))?.contains(".pdf"));
        second.change(Change::Clear { disable: false });
        second.flush();
        assert!(!load().list.disabled && load().list.files.is_empty());
        Ok(())
    }

    #[test]
    fn corrupt_or_incomplete_history_never_blocks_startup() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("recent.ron");
        fs::write(&path, "invalid")?;
        assert!(List::read(&path).files.is_empty());
        let mut library = Library::load(Some(dir.path()));
        let file = dir.path().join("valid.pdf");
        library.opened(&file);
        library.position(
            &file,
            Place {
                zoom: f32::NAN,
                ..place(2)
            },
        );
        library.flush();
        assert_eq!(List::read(&path).files[0].place, None);
        Ok(())
    }
}
