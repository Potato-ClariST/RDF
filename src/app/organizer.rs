//! Page organization is a document view. Moves participate in the document's
//! undo stack. Merge and split always create new outputs.
use super::organize_grid::{self as grid, GridState, Tile};
use super::organize_sources::{self as sources, Source, SourceList};
use super::organize_split::{SplitMode, SplitPanel};
use super::*;
use crate::job::Job;
use crate::pdf::organize::{Focus, MovePlan};
use crate::pdf::organizer_io::{self as io, Input, Output, Piece, Reply, Task};
mod controls;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Reorder,
    Merge,
    Split,
}

#[derive(Clone, Copy)]
enum Movement {
    Undo,
    Redo,
}

struct Segment {
    index: usize,
    page: usize,
    start: usize,
    end: usize,
}

#[derive(Default)]
struct Sequence {
    segments: Vec<Segment>,
    count: usize,
    invalid: Option<String>,
}

impl Sequence {
    fn from_list(list: &[Source]) -> Self {
        let mut seq = Self::default();
        for (index, item) in list.iter().enumerate() {
            match sources::parse_ranges(&item.range, item.page_count) {
                Ok(ranges) => {
                    for range in ranges {
                        let end = seq.count + range.len();
                        seq.segments.push(Segment {
                            index,
                            page: range.start,
                            start: seq.count,
                            end,
                        });
                        seq.count = end;
                    }
                }
                Err(e) => {
                    seq.invalid
                        .get_or_insert_with(|| format!("{} · {e}", item.name));
                }
            }
        }
        seq
    }
    fn locate(&self, position: usize) -> Option<(usize, usize)> {
        let s = self
            .segments
            .get(self.segments.partition_point(|s| s.end <= position))?;
        Some((s.index, s.page + position - s.start))
    }
}

struct Operation {
    name: &'static str,
    stop: Job,
}

pub(super) struct Workspace {
    mode: Mode,
    title: String,
    stem: String,
    grid: GridState,
    merge_grid: GridState,
    sources: Vec<Source>,
    seq: Sequence,
    list: SourceList,
    entries: HashMap<usize, Input>,
    next_id: usize,
    split: SplitPanel,
    folder: Option<PathBuf>,
    target: Option<PathBuf>,
    previews: HashMap<(usize, i32), TextureHandle>,
    pending: HashSet<(usize, i32)>,
    failed: HashSet<(usize, i32)>,
    scale: f32,
    operation: Option<Operation>,
    result: Option<PathBuf>,
}

impl Workspace {
    fn new(info: &Info, active: usize, mode: Mode) -> Self {
        let title = document_title(info).to_owned();
        let stem = Path::new(&title)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("RDF")
            .chars()
            .take(64)
            .collect::<String>();
        let sources = vec![Source {
            id: 0,
            name: title.clone(),
            page_count: info.pages as usize,
            current: true,
            range: String::new(),
        }];
        Self {
            mode,
            title,
            split: SplitPanel::new(&stem),
            stem,
            grid: GridState::new(active),
            merge_grid: GridState::new(0),
            seq: Sequence::from_list(&sources),
            sources,
            list: SourceList::default(),
            entries: HashMap::new(),
            next_id: 1,
            folder: None,
            target: None,
            previews: HashMap::new(),
            pending: HashSet::new(),
            failed: HashSet::new(),
            scale: 1.,
            operation: None,
            result: None,
        }
    }

    pub(super) fn set_focus(&mut self, focus: &Focus) {
        self.grid.set_selection(
            focus.active as usize,
            focus.selected.iter().map(|i| *i as usize).collect(),
        );
        self.result = None;
    }

    fn update_list(&mut self, focus: Option<usize>) {
        self.seq = Sequence::from_list(&self.sources);
        let page = self
            .seq
            .segments
            .iter()
            .find(|row| Some(self.sources[row.index].id) == focus)
            .map_or(0, |row| row.start);
        self.merge_grid.set_selection(page, vec![page]);
        self.result = None;
    }

    fn list_action(&mut self, action: sources::Action) {
        let focus = match action {
            sources::Action::Move { id, before } => {
                if let Some(i) = self.sources.iter().position(|s| s.id == id) {
                    let item = self.sources.remove(i);
                    let at = before - usize::from(i < before);
                    self.sources.insert(at.min(self.sources.len()), item);
                }
                Some(id)
            }
            sources::Action::Remove(id) => {
                self.sources.retain(|s| s.id != id);
                self.entries.remove(&id);
                self.previews.retain(|(key, _), _| *key != id);
                self.pending.retain(|(key, _)| *key != id);
                self.failed.retain(|(key, _)| *key != id);
                self.list.selected()
            }
            sources::Action::Range(id) => Some(id),
        };
        self.update_list(focus);
    }

    fn add(&mut self, reader: &mut Reader, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        self.mode = Mode::Merge;
        if paths.len() + self.sources.len() > io::MAX_SOURCES {
            reader.error = Some("最多可合併 64 份 PDF".into());
            return;
        }
        let existing = self.entries.values().map(Input::len).sum();
        let job = Job::default();
        if reader.request(Request::Organize(Task::Add {
            paths,
            existing,
            job: job.clone(),
        })) {
            self.operation = Some(Operation {
                name: "正在加入文件",
                stop: job,
            });
            self.result = None;
        }
    }

    fn parts(&self) -> Result<Vec<Piece>, String> {
        self.sources
            .iter()
            .map(|item| {
                let ranges = sources::parse_ranges(&item.range, item.page_count)?;
                let source = if item.current {
                    None
                } else {
                    Some(
                        self.entries
                            .get(&item.id)
                            .ok_or("請重新加入來源檔案")?
                            .clone(),
                    )
                };
                Ok(Piece { source, ranges })
            })
            .collect()
    }

    fn move_pages(&mut self, reader: &mut Reader, pages: &[usize], before: usize) {
        if pages.is_empty() {
            return;
        }
        let selected = pages.iter().map(|p| *p as i32).collect::<Vec<_>>();
        match MovePlan::new(reader.count(), &selected, before as i32) {
            Ok(plan) if !plan.is_noop() => {
                reader.request(Request::Edit(
                    self.grid.active() as i32,
                    Edit::MovePages(plan),
                ));
            }
            Ok(_) => {}
            Err(e) => reader.error = Some(e.to_string()),
        }
    }
}

impl Reader {
    pub(super) fn can_organize(&self) -> bool {
        !self.busy
            && self.count() > 0
            && self.access().edit
            && self.redactions.is_none()
            && self.draft.is_none()
            && self.choice_draft.is_none()
            && self.designer.draft.is_none()
            && self.intent.is_none()
            && !self.tools.modal()
    }

    pub(super) fn open_organizer(&mut self, mode: Mode) {
        if !self.can_organize() || (mode != Mode::Reorder && !io::permitted(self.access())) {
            return;
        }
        if let Some(info) = &self.info {
            #[cfg(windows)]
            self.speech.close();
            self.organizer = Some(Box::new(Workspace::new(info, self.page as usize, mode)));
            self.set_tool(PageTool::Select);
            self.error = None;
            self.status.clear();
        }
    }

    pub(super) fn organizer_reply(&mut self, ctx: &Context, reply: Reply) {
        if !matches!(reply, Reply::Preview { .. }) {
            self.busy = false;
        }
        let Some(org) = &mut self.organizer else {
            return;
        };
        match reply {
            Reply::Preview {
                id,
                source,
                page,
                image,
            } => {
                if org
                    .entries
                    .get(&id)
                    .is_some_and(|entry| entry.same(&source))
                {
                    let key = (id, page);
                    org.pending.remove(&key);
                    match image {
                        Ok(data) => {
                            org.previews.insert(
                                key,
                                ctx.load_texture(
                                    format!("source-{id}-{page}"),
                                    data,
                                    TextureOptions::LINEAR,
                                ),
                            );
                        }
                        Err(_) => {
                            org.failed.insert(key);
                        }
                    }
                }
            }
            Reply::Added(inputs) => {
                let first = org.next_id;
                for input in inputs {
                    let id = org.next_id;
                    org.next_id += 1;
                    org.sources.push(Source {
                        id,
                        name: file_name(&input.path).into(),
                        page_count: input.pages,
                        current: false,
                        range: String::new(),
                    });
                    org.entries.insert(id, input);
                }
                org.list.select(first);
                org.update_list(Some(first));
                org.operation = None;
            }
            Reply::Finished {
                path,
                count,
                first_part,
            } => {
                org.operation = None;
                self.status = if first_part.is_some() {
                    format!("已分割成 {count} 份 PDF · {}", path.display())
                } else {
                    format!("已合併 {count} 頁 · {}", path.display())
                };
                org.result = Some(first_part.unwrap_or(path));
            }
        }
    }
}
impl Workspace {
    fn footer(&mut self, reader: &mut Reader, ctx: &Context, colors: Palette, close: &mut bool) {
        TopBottomPanel::bottom("arrange-footer")
            .frame(surface(colors.surface, 10, colors.border))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(26.);
                    if let Some(error) = &reader.error {
                        ui.add(Label::new(RichText::new(error).color(colors.error)).truncate())
                            .on_hover_text(error);
                        return;
                    }
                    if let Some(path) = &self.result
                        && ui
                            .add_enabled(
                                !reader.busy,
                                primary(
                                    if self.mode == Mode::Merge {
                                        "開啟合併檔"
                                    } else {
                                        "開啟第一份"
                                    },
                                    colors,
                                ),
                            )
                            .clicked()
                    {
                        reader.pending_open.push_back(path.clone());
                        *close = true;
                    }
                    if !reader.status.is_empty() {
                        ui.add(Label::new(&reader.status).truncate())
                            .on_hover_text(&reader.status);
                        return;
                    }
                    if self.mode == Mode::Reorder {
                        ui.add(Label::new(RichText::new(&self.title).strong()).truncate());
                        if reader.dirty() {
                            ui.label(RichText::new("尚未儲存").color(colors.accent));
                        }
                        if ui.available_width() > 335. {
                            ui.separator();
                            ui.label(
                                RichText::new("雙擊頁面返回文件。另存新檔可保留原檔。")
                                    .color(colors.muted),
                            );
                        }
                        return;
                    }
                    if self.mode == Mode::Merge
                        && let Some(e) = &self.seq.invalid
                    {
                        ui.add(Label::new(RichText::new(e).color(colors.error)).truncate())
                            .on_hover_text(e);
                        return;
                    }
                    let destination = if self.mode == Mode::Merge {
                        &self.target
                    } else {
                        &self.folder
                    };
                    let label = if let Some(path) = destination {
                        if path.exists() {
                            RichText::new(format!("名稱已使用，請另選位置 · {}", path.display()))
                                .color(colors.error)
                        } else {
                            RichText::new(format!("輸出至  {}", path.display()))
                        }
                    } else {
                        let hint = match self.mode {
                            Mode::Merge if self.sources.len() < 2 => {
                                "請加入另一份 PDF，確認頁序後選擇檔名。"
                            }
                            Mode::Merge => "按「選擇檔名」指定新檔案，原有文件會保留。",
                            _ => "按「選擇資料夾」，會在選定位置建立新資料夾。",
                        };
                        RichText::new(hint).color(colors.muted)
                    };
                    ui.add(Label::new(label.clone()).truncate())
                        .on_hover_text(label);
                });
            });
    }

    fn cards(&mut self, reader: &mut Reader, ui: &mut Ui, close: &mut bool) {
        let merge = self.mode == Mode::Merge;
        let count = if merge {
            self.seq.count
        } else {
            reader.count() as usize
        };
        let focused = if merge {
            &mut self.merge_grid
        } else {
            &mut self.grid
        };
        focused.set_zoom(self.scale);
        let mode = match self.mode {
            Mode::Reorder => grid::Mode::Reorder,
            Mode::Merge => grid::Mode::Preview,
            Mode::Split if self.split.mode() == SplitMode::Gaps => {
                grid::Mode::Split(self.split.cuts())
            }
            Mode::Split => grid::Mode::Inspect,
        };
        let mut visible = HashSet::new();
        let mut need = Vec::new();
        let action = focused.show(ui, count, mode, |position| {
            let (id, name, page) = if merge {
                let (n, page) = self.seq.locate(position).expect("indexed merge preview");
                (self.sources[n].id, &self.sources[n].name, page as i32)
            } else {
                (0, &self.title, position as i32)
            };
            let key = Render {
                page,
                width: THUMB_WIDTH,
            };
            visible.insert((id, page));
            let texture = if id == 0 {
                reader.textures.get(&key)
            } else {
                self.previews.get(&(id, page))
            };
            if texture.is_none() {
                need.push((id, key));
            }
            Tile {
                source: name,
                page,
                texture: texture.map(|t| (t.id(), t.size_vec2())),
            }
        });
        if self.previews.len() > 56 {
            self.previews.retain(|key, _| visible.contains(key));
        }
        if reader.textures.len() > 72 {
            reader
                .textures
                .retain(|key, _| key.width != THUMB_WIDTH || visible.contains(&(0, key.page)));
        }
        if !reader.busy {
            for (id, key) in need {
                if self.pending.len() + reader.pending.len() >= 3 {
                    break;
                }
                if id == 0 {
                    reader.queue_render(key);
                    continue;
                }
                let k = (id, key.page);
                if !self.failed.contains(&k)
                    && !self.pending.contains(&k)
                    && let Some(source) = self.entries.get(&id)
                    && reader.send(Request::Organize(Task::Thumbnail {
                        id,
                        source: source.clone(),
                        key,
                    }))
                {
                    self.pending.insert(k);
                }
            }
        }
        match action {
            Some(grid::Action::Move { pages, before }) => self.move_pages(reader, &pages, before),
            Some(grid::Action::Open(index)) if merge => {
                if let Some((source, _)) = self.seq.locate(index) {
                    self.list.select(self.sources[source].id);
                }
            }
            Some(grid::Action::Open(index)) => {
                self.grid.set_selection(index, vec![index]);
                *close = true;
            }
            Some(grid::Action::Split(before)) => self.split.toggle_gap(before, count),
            None => {}
        }
    }
}

impl Reader {
    pub(super) fn organizer_ui(&mut self, ctx: &Context) {
        let mut view = self.organizer.take().unwrap();
        let mut close = false;
        let colors = Palette::current(ctx);
        if !self.busy {
            view.operation = None;
            if let Some(info) = self.info.as_ref() {
                let title = document_title(info);
                if title != view.title {
                    view.title = title.to_owned();
                    if let Some(current) = view.sources.iter_mut().find(|s| s.current) {
                        current.name = title.into();
                    }
                }
            }
        }
        view.commands(self, ctx, &mut close);
        view.top(self, ctx, colors, &mut close);
        view.strip(self, ctx, colors);
        view.footer(self, ctx, colors, &mut close);
        if view.mode != Mode::Reorder {
            let width = if ctx.content_rect().width() < 790. {
                236.
            } else {
                276.
            };
            SidePanel::left("arrange-options")
                .exact_width(width)
                .resizable(false)
                .frame(surface(colors.surface, 10, colors.border))
                .show(ctx, |ui| {
                    if self.busy || self.intent.is_some() {
                        ui.disable();
                    }
                    if view.mode == Mode::Merge {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("合併次序").strong());
                            ui.label(
                                RichText::new("頁碼留空代表全部")
                                    .size(12.)
                                    .color(colors.muted),
                            );
                        });
                        ui.add_space(4.);
                        if let Some(action) = view.list.show(ui, &mut view.sources) {
                            view.list_action(action);
                            self.status.clear();
                            self.error = None;
                        }
                    } else if let Some(start) = view.split.show(ui, self.count() as usize) {
                        view.grid.set_selection(start, vec![start]);
                    }
                });
        }
        CentralPanel::default()
            .frame(Frame::new().fill(colors.workspace))
            .show(ctx, |ui| {
                if self.busy || self.intent.is_some() {
                    ui.disable();
                }
                view.cards(self, ui, &mut close);
            });
        if view.split.take_changed() {
            view.result = None;
            self.status.clear();
            self.error = None;
            if let Some(folder) = &view.folder
                && folder.exists()
                && let Some(parent) = folder.parent()
            {
                view.folder = Some(view.next_folder(parent));
            }
            ctx.request_repaint();
        }
        if close && !self.busy && self.intent.is_none() {
            let page = view.grid.active() as i32;
            if self.page != page {
                self.navigate(page);
            }
            self.error = None;
            ctx.request_repaint();
        } else {
            self.organizer = Some(view);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, page_count: usize, range: &str) -> Source {
        Source {
            id: 1,
            name: name.into(),
            page_count,
            current: false,
            range: range.into(),
        }
    }

    #[test]
    fn preview_resolves_ranges_across_source_boundaries_without_expanding_pages() {
        let sequence = Sequence::from_list(&[
            row("cover", 2, "2"),
            row("main", 100_000, ""),
            row("notes", 10, "6-7,2,9-10"),
        ]);
        assert_eq!(sequence.invalid, None);
        assert_eq!(sequence.count, 100_006);
        assert_eq!(sequence.segments.len(), 5);
        for (at, source, page) in [
            (0, 0, 1),
            (1, 1, 0),
            (100_000, 1, 99_999),
            (100_001, 2, 5),
            (100_003, 2, 1),
            (100_005, 2, 9),
        ] {
            assert_eq!(sequence.locate(at), Some((source, page)));
        }
        assert_eq!(sequence.locate(sequence.count), None);
    }
    #[test]
    fn invalid_range_identifies_the_first_bad_file_and_does_not_shift_preview_indices() {
        let seq = Sequence::from_list(&[
            row("bad", 10, "0"),
            row("good", 2, ""),
            row("also invalid", 1, "7"),
        ]);
        assert!(seq.invalid.as_ref().unwrap().starts_with("bad"));
        assert_eq!(seq.locate(0), Some((1, 0)));
        assert_eq!(seq.locate(1), Some((1, 1)));
        assert_eq!(seq.locate(2), None);
    }
}
