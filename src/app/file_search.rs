//! Explicitly selected files and their previews live only in this window.
use super::*;
use crate::{
    job::Job,
    pdf::{
        Query,
        file_search::{Batch, MAX_FILES, MAX_ROWS, Origin},
    },
};

enum Row {
    Hit(usize, Origin, Match),
    Issue(usize, &'static str),
}

#[derive(Default)]
pub(super) struct State {
    pub showing: bool,
    pub pending_page: Option<i32>,
    query: String,
    options: SearchOptions,
    paths: Vec<PathBuf>,
    running: Option<Job>,
    rows: Vec<Row>,
    count: usize,
    finished: usize,
    progress: Option<(usize, i32, i32)>,
    notice: Option<String>,
    focus: bool,
    selected: Option<usize>,
}

impl State {
    fn stop(&mut self) {
        if let Some(job) = self.running.take() {
            job.cancel();
            self.notice = Some("搜尋已停止，保留已找到的結果。".into());
        }
    }

    fn reset_results(&mut self) {
        self.stop();
        self.notice = None;
        self.rows.clear();
        self.count = 0;
        self.finished = 0;
        self.progress = None;
        self.selected = None;
    }

    pub(super) fn clear(&mut self) {
        self.stop();
        *self = Self::default();
    }

    fn choose(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        self.reset_results();
        if paths.len() > MAX_FILES {
            self.paths.clear();
            self.notice = Some(format!("一次最多選取 {MAX_FILES} 份 PDF，請重新選取。"));
        } else {
            self.paths = paths;
        }
    }

    pub(super) fn receive(&mut self, batch: Batch) {
        // The UI cancels the shared job before changing the list or term.
        if self.running.is_none() || batch.job.cancelled() || batch.file >= self.paths.len() {
            return;
        }
        if let Some(origin) = batch.origin {
            for hit in batch.hits {
                self.count += hit.count;
                self.rows.push(Row::Hit(batch.file, origin, hit));
            }
        }
        if let Some(issue) = batch.issue {
            self.rows.push(Row::Issue(batch.file, issue));
        }
        self.progress = Some((batch.file, batch.scanned, batch.total));
        self.finished =
            batch.file + usize::from(batch.scanned == batch.total || batch.issue.is_some());
        if batch.done {
            self.running = None;
            if batch.limited {
                self.notice = Some(format!("已達 {MAX_ROWS} 頁結果上限，請縮小搜尋範圍。"));
            }
        }
    }

    fn list(&self, ui: &mut Ui, height: f32) -> Option<usize> {
        if self.rows.is_empty() {
            return None;
        }
        let mut selected = None;
        let colors = Palette::current(ui.ctx());
        let row_height = ui.text_style_height(&TextStyle::Body) * 2. + 20.;
        // A modal sizes to its children. Reserve whole rows even during its
        // initial measuring pass, when available_height may be near zero.
        let gap = ui.spacing().item_spacing.y;
        let pitch = row_height + gap;
        let visible = ((height + gap) / pitch)
            .floor()
            .max(2.)
            .min(self.rows.len() as f32);
        let height = visible * pitch - gap;
        ScrollArea::vertical()
            .id_salt(("file-results", &self.query, self.options))
            .min_scrolled_height(height)
            .max_height(height)
            .auto_shrink([false, true])
            .show_rows(ui, row_height, self.rows.len(), |ui, range| {
                for index in range {
                    let (file, meta, body, valid) = match &self.rows[index] {
                        Row::Hit(file, origin, hit) => {
                            let tab = if matches!(origin, Origin::Tab(..)) {
                                "分頁 · "
                            } else {
                                ""
                            };
                            (
                                *file,
                                format!("{tab}第 {} 頁 · {} 筆", hit.page + 1, hit.count),
                                hit.excerpt.as_str(),
                                true,
                            )
                        }
                        Row::Issue(file, message) => (*file, "略過".into(), *message, false),
                    };
                    let path = &self.paths[file];
                    let (area, response) = ui.allocate_exact_size(
                        vec2(ui.available_width(), row_height),
                        if valid {
                            Sense::click()
                        } else {
                            Sense::hover()
                        },
                    );
                    response.widget_info(|| {
                        WidgetInfo::labeled(
                            if valid {
                                WidgetType::Button
                            } else {
                                WidgetType::Label
                            },
                            valid,
                            format!("{} · {meta} · {body}", file_name(path)),
                        )
                    });
                    if self.selected == Some(index)
                        || (valid && (response.hovered() || response.has_focus()))
                    {
                        ui.painter().rect_filled(area, 6., colors.selection);
                    }
                    let mut row = ui.new_child(UiBuilder::new().max_rect(area.shrink(7.)));
                    row.spacing_mut().item_spacing.y = 2.;
                    row.spacing_mut().interact_size.y = ui.text_style_height(&TextStyle::Body);
                    row.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(meta).size(14.).color(if valid {
                                colors.accent
                            } else {
                                colors.error
                            }));
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add(
                                    Label::new(RichText::new(file_name(path)).strong())
                                        .truncate()
                                        .selectable(false),
                                );
                            });
                        });
                    });
                    row.add(
                        Label::new(RichText::new(body).size(14.).color(colors.muted))
                            .truncate()
                            .selectable(false),
                    );
                    if response.clicked() && valid {
                        selected = Some(index);
                    }
                    response.on_hover_text(format!("{}\n{body}", path.display()));
                }
            });
        selected
    }
}

impl Reader {
    pub(super) fn file_search_link(&mut self, ui: &mut Ui) {
        let state = &mut self.file_search;
        let label = if state.progress.is_some() {
            format!("多檔結果 · {} 筆", state.count)
        } else {
            "搜尋多份 PDF".into()
        };
        if ui
            .add_enabled(
                !self.busy && self.redactions.is_none(),
                egui::Link::new(label),
            )
            .clicked()
        {
            if state.paths.is_empty() {
                state.query = self.query.clone();
                state.options = self.search_options;
            }
            state.showing = true;
            state.focus = state.progress.is_none();
            self.find.review = false;
        }
    }

    fn start_file_search(&mut self) {
        let state = &mut self.file_search;
        if state.query.trim().is_empty() || state.paths.is_empty() || self.busy {
            return;
        }
        state.reset_results();
        let query = Query {
            options: state.options,
            ..Query::new(&state.query)
        };
        let paths = state.paths.clone();
        let job = query.job.clone();
        if self.send(Request::SearchFiles(paths, query)) {
            self.file_search.running = Some(job);
        } else {
            self.file_search.notice = Some("無法啟動搜尋，請重新開啟程式。".into());
        }
    }

    fn visit_file_hit(&mut self, index: usize) {
        let state = &self.file_search;
        let Some(Row::Hit(file, origin, hit)) = state.rows.get(index) else {
            return;
        };
        let page = hit.page;
        let request = Request::OpenMatch(state.paths[*file].clone(), *origin);
        if self.request(request) {
            self.file_search.pending_page = Some(page);
            self.file_search.selected = Some(index);
            self.file_search.showing = false;
        }
    }

    pub(super) fn finish_file_jump(&mut self) {
        if self.info.is_none() {
            self.file_search.clear();
            return;
        }
        let Some(page) = self.file_search.pending_page.take() else {
            return;
        };
        if !(0..self.count()).contains(&page) || !self.access().copy {
            self.status = "文件已變更，請重新搜尋".into();
            return;
        }
        self.panel = Panel::Search;
        self.replacement = Default::default();
        self.query = self.file_search.query.clone();
        self.search_options = self.file_search.options;
        self.navigate(page);
        // Rebuild the ordinary document search so F3 and Ctrl+H always see
        // the entire live tab, even if a multi-file scan stopped early.
        self.begin_search(true);
    }

    pub(super) fn file_search_dialog(&mut self, ctx: &Context) {
        let state = &mut self.file_search;
        let colors = Palette::current(ctx);
        let mut start = false;
        let mut close = false;
        let mut target = None;
        let size = ctx.content_rect().size();
        let limits = format!(
            "只搜尋選取的 PDF，已開啟的檔案使用目前分頁內容。每次最多 {MAX_FILES} 份，每份 128 MiB。"
        );
        let modal = Modal::new(Id::new("file-search")).show(ctx, |ui| {
            ui.set_width((size.x - 80.).clamp(310., 660.));
            ui.horizontal(|ui| {
                ui.heading("搜尋多份 PDF");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = ui.button("關閉").clicked();
                    if !state.paths.is_empty()
                        && ui
                            .button("清除")
                            .on_hover_text("清除已選檔案、搜尋字詞及結果")
                            .clicked()
                    {
                        state.clear();
                        state.showing = true;
                        state.focus = true;
                    }
                });
            });
            ui.add_space(4.);
            let field = ui.add_sized(
                [ui.available_width(), 32.],
                TextEdit::singleline(&mut state.query).hint_text("輸入要搜尋的文字"),
            );
            if std::mem::take(&mut state.focus) {
                field.request_focus();
                if let Some(mut text) = TextEdit::load_state(ctx, field.id) {
                    use egui::text::{CCursor, CCursorRange};
                    text.cursor.set_char_range(Some(CCursorRange::two(
                        CCursor::new(0),
                        CCursor::new(state.query.chars().count()),
                    )));
                    text.store(ctx, field.id);
                }
            }
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let options = state.options;
            find::options_ui(ui, &mut state.options);
            if field.changed() || state.options != options {
                start = !field.changed() && (state.running.is_some() || state.progress.is_some());
                state.reset_results();
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(if state.paths.is_empty() {
                        "選取 PDF…"
                    } else {
                        "重新選取…"
                    })
                    .clicked()
                    && let Some(paths) = rfd::FileDialog::new()
                        .set_title("選取要搜尋的 PDF")
                        .add_filter("PDF", &["pdf"])
                        .pick_files()
                {
                    state.choose(paths);
                }
                if !state.paths.is_empty() {
                    ui.label(format!("已選 {} 份", state.paths.len()))
                        .on_hover_ui(|ui| {
                            for path in state.paths.iter().take(12) {
                                ui.label(path.display().to_string());
                            }
                            if state.paths.len() > 12 {
                                ui.label("…");
                            }
                        });
                }
                if state.running.is_some() {
                    if ui.button("停止搜尋").clicked() {
                        state.stop();
                    }
                } else {
                    let ready = !state.query.trim().is_empty() && !state.paths.is_empty();
                    start |= ui.add_enabled(ready, primary("開始搜尋", colors)).clicked()
                        || (ready && enter);
                }
            });
            ui.label(RichText::new(limits).size(14.).color(colors.muted));
            if let Some(notice) = &state.notice {
                ui.label(notice);
            }
            if state.running.is_some() || state.progress.is_some() {
                ui.separator();
                let files = state.paths.len();
                if state.running.is_some() {
                    let (file, page, pages) = state.progress.unwrap_or_default();
                    let fraction = (file as f32 + page as f32 / pages.max(1) as f32) / files as f32;
                    let status = if page < pages {
                        format!(
                            "第 {} / {files} 份 · 第 {page} / {pages} 頁 · {} 筆",
                            file + 1,
                            state.count
                        )
                    } else {
                        format!(
                            "搜尋中 · 已完成 {} / {files} 份 · {} 筆",
                            state.finished, state.count
                        )
                    };
                    ui.add(ProgressBar::new(fraction).text(status));
                } else {
                    ui.strong(format!(
                        "已處理 {} / {files} 份 · 共 {} 筆",
                        state.finished, state.count
                    ));
                }
                if state.rows.is_empty() && state.running.is_none() && state.notice.is_none() {
                    ui.label("找不到相符的文字");
                }
                target = state.list(ui, (size.y - 326.).clamp(76., 420.));
            }
        });
        if close || modal.should_close() {
            state.stop();
            state.showing = false;
        } else if let Some(index) = target {
            self.visit_file_hit(index);
        } else if start {
            self.start_file_search();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::interaction_tests::reader;

    fn result(job: Job) -> Batch {
        Batch {
            job,
            file: 1,
            origin: Some(Origin::Tab(3, 0)),
            scanned: 2,
            total: 2,
            hits: vec![Match {
                page: 1,
                count: 1,
                excerpt: "Work schedule".into(),
            }],
            issue: None,
            limited: false,
            done: true,
        }
    }

    #[test]
    fn file_search_modal_fits_whole_rows_and_scrolls_in_the_minimum_window() {
        for (size, expected) in [(vec2(1280., 850.), 5), (vec2(620., 470.), 2)] {
            let (mut reader, _requests) = reader();
            let ctx = Context::default();
            appearance::configure(&ctx);
            let state = &mut reader.file_search;
            state.showing = true;
            state.choose(vec!["one.pdf".into(), "two.pdf".into()]);
            state.query = "Monday".into();
            let job = Job::default();
            state.running = Some(job.clone());
            let mut batch = result(job);
            batch.hits = (0..5)
                .map(|page| Match {
                    page,
                    count: 1,
                    excerpt: format!("Preview {page}"),
                })
                .collect();
            state.receive(batch);
            let mut draw = |events| {
                ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                        events,
                        ..Default::default()
                    },
                    |ctx| reader.file_search_dialog(ctx),
                )
            };
            let visible = |out: &FullOutput| {
                out.shapes
                    .iter()
                    .filter_map(|s| {
                        if let Shape::Text(t) = &s.shape
                            && t.galley.text().starts_with("Preview ")
                            && s.clip_rect.contains_rect(t.visual_bounding_rect())
                        {
                            Some((
                                t.galley.text().to_owned(),
                                t.visual_bounding_rect().center(),
                            ))
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>()
            };
            for _ in 0..6 {
                draw(vec![]);
            }
            let rows = visible(&draw(vec![]));
            assert!(rows.len() >= expected, "only {rows:?} visible at {size:?}");
            if expected == 2 {
                let pointer = rows[0].1;
                for _ in 0..15 {
                    draw(vec![
                        egui::Event::PointerMoved(pointer),
                        egui::Event::MouseWheel {
                            unit: MouseWheelUnit::Point,
                            delta: vec2(0., -40.),
                            modifiers: Modifiers::NONE,
                        },
                    ]);
                }
                assert!(
                    visible(&draw(vec![]))
                        .iter()
                        .any(|(text, _)| text == "Preview 4")
                );
            }
        }
    }

    #[test]
    fn file_search_requires_an_explicit_selection_and_ignores_cancelled_results() {
        let (mut reader, requests) = reader();
        reader.file_search.query = "schedule".into();
        reader.start_file_search();
        assert!(requests.try_recv().is_err());
        reader
            .file_search
            .choose(vec![PathBuf::from("any.pdf"); MAX_FILES + 1]);
        assert!(reader.file_search.paths.is_empty() && reader.file_search.notice.is_some());
        let selected = vec![PathBuf::from("one.pdf"), PathBuf::from("two.pdf")];
        reader.file_search.choose(selected.clone());
        reader.start_file_search();
        let Request::SearchFiles(paths, stale) = requests.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(paths, selected);
        reader.file_search.stop();
        assert!(stale.job.cancelled());
        reader.start_file_search();
        let Request::SearchFiles(_, query) = requests.try_recv().unwrap() else {
            panic!()
        };
        reader.file_search.receive(result(stale.job));
        assert!(reader.file_search.rows.is_empty() && reader.file_search.running.is_some());
        reader.file_search.receive(result(query.job));
        assert_eq!(reader.file_search.count, 1);
        assert!(reader.file_search.running.is_none());
        reader.file_search.clear();
        assert!(reader.file_search.query.is_empty() && reader.file_search.paths.is_empty());
    }

    #[test]
    fn clicking_a_file_preview_opens_the_selected_page_and_its_first_match() {
        let (mut reader, requests) = reader();
        let state = &mut reader.file_search;
        state.query = "schedule".into();
        state.options = SearchOptions {
            match_case: true,
            whole_word: true,
        };
        state.choose(vec!["one.pdf".into(), "two.pdf".into()]);
        let job = Job::default();
        state.running = Some(job.clone());
        state.receive(result(job));
        let ctx = Context::default();
        appearance::configure(&ctx);
        let draw = |events| {
            let mut clicked = None;
            let _output = ctx.run(
                RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(540., 340.))),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        clicked = state.list(ui, 250.);
                    });
                },
            );
            clicked
        };
        let pos = pos2(50., 45.);
        let mouse = |pressed| egui::Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        draw(vec![]);
        draw(vec![egui::Event::PointerMoved(pos), mouse(true)]);
        let clicked = draw(vec![mouse(false)]).expect("preview row must be clickable");
        reader.visit_file_hit(clicked);
        let Request::OpenMatch(path, origin) = requests.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(path, PathBuf::from("two.pdf"));
        assert_eq!(origin, Origin::Tab(3, 0));
        let mut info = reader.info.take().unwrap();
        info.pages = 2;
        info.path = Some(path);
        let (tx, rx) = std::sync::mpsc::channel();
        reader.rx = rx;
        tx.send(PdfEvent::TabSelected {
            active: Some((3, info)),
            closed: None,
        })
        .unwrap();
        reader.process_events(&ctx);
        assert_eq!(reader.page, 1);
        assert_eq!(reader.query, "schedule");
        let Request::Search(mut query) = requests.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(query.options, reader.file_search.options);
        query.next = None;
        reader.receive_matches(query, result(Job::default()).hits);
        assert_eq!(reader.current_hit(), Some(0));
        assert!(reader.find.reveal && !reader.file_search.showing);
        assert_eq!(reader.file_search.count, 1);
    }
}
