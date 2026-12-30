//! Occurrence navigation and cooperative search in the document sidebar.
use super::*;
use crate::{job::Job, pdf::Query};

/// A shortcut or accessibility activation and the first characters can arrive
/// in one frame. Set focus and selection before either TextEdit handles input.
pub(super) fn focus_input(ctx: &Context, id: Id, value: &str) {
    use egui::text::{CCursor, CCursorRange};
    ctx.memory_mut(|m| m.request_focus(id));
    let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(0),
        CCursor::new(value.chars().count()),
    )));
    state.store(ctx, id);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Hit {
    pub page: i32,
    pub within: usize,
}

#[derive(Default)]
pub(super) struct State {
    pub running: Option<Job>,
    pub active: Option<Hit>,
    scanned: i32,
    ordinal: usize,
    jump_back: Option<bool>,
    // This state belongs to a single query. Edits, cancellations and tab
    // switches discard pending previews and continuation positions with it.
    pub review: bool,
    pub pending_preview: bool,
    pub stopped: bool,
    pub resume: Option<Hit>,
    pub(super) reveal: bool,
    row: Option<usize>,
}

fn destination(results: &[Match], active: Option<Hit>, page: i32, back: bool) -> Option<Hit> {
    if results.is_empty() {
        return None;
    }
    let split = results.partition_point(|m| m.page < page);
    let here = results.get(split).filter(|m| m.page == page);
    let last = |m: &Match| Hit {
        page: m.page,
        within: m.count - 1,
    };
    let first = |m: &Match| Hit {
        page: m.page,
        within: 0,
    };
    if let Some(row) = here {
        if let Some(at) = active.filter(|at| at.page == page) {
            if back && at.within > 0 {
                return Some(Hit {
                    within: at.within - 1,
                    ..at
                });
            }
            if !back && at.within + 1 < row.count {
                return Some(Hit {
                    within: at.within + 1,
                    ..at
                });
            }
        } else {
            return Some(if back { last(row) } else { first(row) });
        }
    }
    Some(if back {
        last(&results[split.checked_sub(1).unwrap_or(results.len() - 1)])
    } else {
        first(&results[(split + usize::from(here.is_some())) % results.len()])
    })
}

// Removing one occurrence shifts its successor into the old slot. If the
// replacement includes the term, the caller advances past those new matches.
fn following(rows: &[Match], at: Hit) -> Option<Hit> {
    let index = rows.partition_point(|row| row.page < at.page);
    let same = rows.get(index).is_some_and(|row| row.page == at.page);
    if same && at.within < rows[index].count {
        return Some(at);
    }
    let row = rows
        .get(index + usize::from(same))
        .or_else(|| rows.first())?;
    Some(Hit {
        page: row.page,
        within: 0,
    })
}

pub(super) fn options_ui(ui: &mut Ui, options: &mut SearchOptions) {
    let colors = Palette::current(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        // The ordinary inactive background equals the sidebar in both themes.
        let idle = &mut ui.visuals_mut().widgets.inactive;
        idle.bg_fill = colors.surface;
        idle.bg_stroke = Stroke::new(1.0_f32, colors.muted);
        idle.fg_stroke = Stroke::new(2.0_f32, colors.accent);
        ui.checkbox(
            &mut options.match_case,
            RichText::new("區分大小寫").size(14.),
        )
        .on_hover_text("例如搜尋 PDF 時，不包含 pdf。");
        ui.checkbox(&mut options.whole_word, RichText::new("完整字詞").size(14.))
            .on_hover_text("例如搜尋 day 時，不包含 Monday。");
    });
}

impl Reader {
    pub(super) fn reset_search(&mut self) {
        if let Some(job) = self.find.running.take() {
            job.cancel();
        }
        self.find = State::default();
        self.replacement.preview = None;
        self.search_refresh = false;
        self.search_marks.clear();
        self.match_count = 0;
        self.results = None;
    }

    pub(super) fn stop_search(&mut self) {
        self.reset_search();
        self.find.stopped = true;
    }

    pub(super) fn set_search_options(&mut self, options: SearchOptions) {
        if options != self.search_options {
            self.search_options = options;
            self.reset_search();
            // Refresh in place. In particular a page-scoped replacement
            // should not move to another page just because a filter changed.
            self.search_refresh = !self.query.trim().is_empty();
            self.refresh_search();
        }
    }

    pub(super) fn begin_search(&mut self, jump: bool) {
        if self.busy || self.query.trim().is_empty() {
            return;
        }
        self.reset_search();
        let query = Query {
            options: self.search_options,
            ..Query::new(&self.query)
        };
        let job = query.job.clone();
        if self.send(Request::Search(query)) {
            self.find.running = Some(job);
            self.find.jump_back = jump.then_some(false);
        }
    }

    pub(super) fn receive_matches(&mut self, q: Query, batch: Vec<Match>) {
        if q.job.cancelled() || q.text != self.query.trim() || q.options != self.search_options {
            return;
        }
        self.find.scanned = q.next.unwrap_or_else(|| self.count());
        if q.next.is_none() {
            self.find.running = None;
        }
        self.match_count += batch.iter().map(|m| m.count).sum::<usize>();
        let current_added = batch.iter().any(|m| m.page == self.page);
        let results = self.results.get_or_insert_with(Vec::new);
        results.extend(batch);
        let can_jump = q.next.is_none()
            || if self.find.jump_back == Some(true) {
                self.find.scanned > self.page
                    && results.first().is_some_and(|m| m.page <= self.page)
            } else {
                results.last().is_some_and(|m| m.page >= self.page)
            };
        if current_added {
            self.update_search_marks();
        }
        if self.busy || self.panel != Panel::Search {
            self.find.review = false;
            self.find.resume = None;
            return;
        }
        if can_jump && let Some(back) = self.find.jump_back.take() {
            self.step_match(back);
        }
        if q.next.is_none() {
            if let Some(previous) = self.find.resume.take()
                && self.page == previous.page
                && self.find.active.is_none()
                && let Some(rows) = &self.results
                && let Some(next) = following(rows, previous)
            {
                self.go_to_hit(next);
            }
            if std::mem::take(&mut self.find.review) {
                self.review_current_results();
            }
        }
    }

    pub(super) fn step_match(&mut self, back: bool) {
        if self.busy {
            return;
        }
        if self.results.is_none() || (self.match_count == 0 && self.find.running.is_some()) {
            if self.find.running.is_none() {
                self.begin_search(false);
            }
            self.find.jump_back = Some(back);
            return;
        }
        if let Some(results) = &self.results
            && let Some(hit) = destination(results, self.find.active, self.page, back)
        {
            self.go_to_hit(hit);
        }
    }

    fn go_to_hit(&mut self, hit: Hit) {
        let Some(results) = &self.results else { return };
        let Ok(row) = results.binary_search_by_key(&hit.page, |m| m.page) else {
            return;
        };
        self.find.ordinal = results[..row].iter().map(|m| m.count).sum::<usize>() + hit.within + 1;
        if self.find.active.is_none_or(|h| h.page != hit.page) {
            self.find.row = Some(row);
        }
        self.find.jump_back = None;
        self.find.reveal = true;
        self.find.active = Some(hit);
        self.selection = None;
        self.navigate(hit.page);
    }

    pub(super) fn current_hit(&self) -> Option<usize> {
        self.find
            .active
            .filter(|a| a.page == self.page && self.panel == Panel::Search)
            .map(|a| a.within)
    }

    pub(super) fn reveal_hit(&mut self, page: Rect, viewport: Vec2) -> Option<Vec2> {
        if let Some(offset) = self.take_object_reveal(page, viewport) {
            return Some(offset);
        }
        if !self.find.reveal {
            return None;
        }
        let active = self.current_hit()?;
        if !self.page_text.contains_key(&self.page) {
            return None;
        }
        self.find.reveal = false;
        let range = *self.search_marks.get(active)?;
        let area = self.active_text()?.highlights(range).reduce(Rect::union)?;
        let mark = annotation_pixels(page, area);
        let left = if mark.width() > viewport.x - 40. {
            mark.left() - 20.
        } else {
            mark.center().x - viewport.x * 0.5
        };
        Some(vec2(left, mark.center().y - viewport.y * 0.4).max(Vec2::ZERO))
    }

    pub(super) fn search_panel(&mut self, ui: &mut Ui) {
        let height = ui.available_height();
        if height < if self.replacement.open { 376. } else { 256. } {
            ScrollArea::vertical()
                .id_salt("compact-search")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 3.;
                    ui.spacing_mut().interact_size.y = 23.;
                    ui.spacing_mut().button_padding.y = 2.;
                    self.search_contents(ui, Some((height - 32.).max(84.)));
                });
        } else {
            self.search_contents(ui, None);
        }
    }

    fn search_contents(&mut self, ui: &mut Ui, compact_height: Option<f32>) {
        let colors = Palette::current(ui.ctx());
        ui.add_space(if compact_height.is_some() { 2. } else { 5. });
        let id = Id::new(("find-term", self.active_tab));
        let opening = std::mem::take(&mut self.focus_search);
        if opening {
            focus_input(ui.ctx(), id, &self.query);
        } else {
            self.prepare_replacement_focus(ui.ctx());
        }
        let field = ui.add_sized(
            [ui.available_width(), 30.],
            TextEdit::singleline(&mut self.query)
                .id(id)
                .hint_text("搜尋文件內容"),
        );
        if opening && compact_height.is_some() {
            field.scroll_to_me(Some(Align::Min));
        }
        self.keyboard.track(&field, FocusTarget::Search);
        keyboard::named(&field, "搜尋文件內容", "Ctrl+F");
        ui.ctx().accesskit_node_builder(field.id, |node| {
            node.set_description("按 Enter 或 F3 找下一筆，按向下鍵前往結果清單")
        });
        if field.changed() {
            self.reset_search();
        }
        let enter = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        let ready = !self.busy && !self.query.trim().is_empty();
        // Keep the two text fields adjacent in egui's keyboard focus order.
        let replacing = self.replacement_input(ui, enter && ready);
        let mut options = self.search_options;
        options_ui(ui, &mut options);
        self.set_search_options(options);
        ui.horizontal(|ui| {
            if self.find.running.is_some() {
                if ui.button("停止搜尋").clicked() {
                    self.stop_search();
                }
            } else if ui.add_enabled(ready, button("搜尋全文")).clicked() {
                self.begin_search(true);
            }
            let enabled = !self.busy && self.match_count > 0;
            if ui
                .add_enabled(enabled, button("上個"))
                .on_hover_text("上一筆 · Shift+F3")
                .clicked()
            {
                self.step_match(true);
            }
            if ui
                .add_enabled(enabled, button("下個"))
                .on_hover_text("下一筆 · F3")
                .clicked()
            {
                self.step_match(false);
            }
        });
        if enter && ready {
            self.step_match(ui.input(|i| i.modifiers.shift));
            if !self.replacement.open {
                field.request_focus();
            }
        }
        if self.find.running.is_some() {
            ui.add(
                ProgressBar::new(self.find.scanned as f32 / self.count().max(1) as f32).text(
                    format!("已搜尋 {} / {} 頁", self.find.scanned, self.count()),
                ),
            );
        }
        self.replace_controls(ui, replacing);
        ui.horizontal_wrapped(|ui| {
            self.file_search_link(ui);
            self.review_search_links(ui);
        });
        let mut target = None;
        if let Some(results) = &self.results {
            ui.add_space(4.);
            let status = if self.current_hit().is_some() {
                format!("第 {} / {} 筆", self.find.ordinal, self.match_count)
            } else if results.is_empty() && self.find.running.is_none() {
                "找不到相符的文字".into()
            } else {
                format!("{} 筆結果", self.match_count)
            };
            let status = ui.strong(status);
            ui.ctx()
                .accesskit_node_builder(status.id, |node| node.set_live(accesskit::Live::Polite));
            let height = ui.text_style_height(&TextStyle::Body)
                + 2. * ui.text_style_height(&TextStyle::Small).max(17.)
                + 2. * ui.spacing().item_spacing.y
                + 12.;
            let mut scroll =
                ScrollArea::vertical().id_salt(("results", &self.query, self.search_options));
            // The outer panel scrolls the controls on short windows. Reserve
            // a usable inner viewport and still virtualize long result lists.
            let viewport = compact_height.unwrap_or_else(|| ui.available_height());
            if compact_height.is_some() {
                scroll = scroll.min_scrolled_height(viewport).max_height(viewport);
            }
            let jump = self.find.row.take();
            let jump = if let Some(FocusTarget::Result(row)) = self.keyboard.wanted {
                Some(row)
            } else {
                jump
            };
            if let Some(row) = jump {
                scroll = scroll.vertical_scroll_offset(
                    ((height + ui.spacing().item_spacing.y) * row as f32 - viewport * 0.35).max(0.),
                );
            }
            scroll.show_rows(ui, height, results.len(), |ui, rows| {
                for row in rows {
                    let result = &results[row];
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width(), height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.separator();
                            let selected = self.find.active.is_some_and(|a| a.page == result.page);
                            let response = ui.selectable_label(
                                selected,
                                format!("第 {} 頁 · {} 筆", result.page + 1, result.count),
                            );
                            self.keyboard.track(&response, FocusTarget::Result(row));
                            keyboard::named(
                                &response,
                                &format!(
                                    "搜尋結果 · 第 {} 頁 · {} 筆",
                                    result.page + 1,
                                    result.count
                                ),
                                "",
                            );
                            ui.ctx().accesskit_node_builder(response.id, |node| {
                                node.set_description(result.excerpt.as_str());
                                node.set_position_in_set(row + 1);
                                node.set_size_of_set(results.len());
                            });
                            if response.clicked() {
                                target = Some(result.page);
                            }
                            let mut preview = egui::text::LayoutJob::simple(
                                result.excerpt.clone(),
                                FontId::proportional(13.),
                                colors.muted,
                                ui.available_width(),
                            );
                            preview.wrap.max_rows = 2;
                            if ui
                                .add(Label::new(preview).wrap().sense(
                                    Sense::click().difference(Sense::focusable_noninteractive()),
                                ))
                                .on_hover_text(&result.excerpt)
                                .clicked()
                            {
                                target = Some(result.page);
                            }
                        },
                    );
                }
            });
        }
        if let Some(page) = target
            && !self.busy
        {
            self.go_to_hit(Hit { page, within: 0 });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimum_window_reaches_replace_actions_links_and_search_results() {
        let (mut reader, _requests) = crate::app::interaction_tests::reader();
        let ctx = Context::default();
        appearance::configure(&ctx);
        let mut info = reader.info.take().unwrap();
        info.pages = 2;
        reader.select_tab(Some((1, info)), None);
        reader.open_replace();
        reader.query = "Cat".into();
        reader.results = Some(
            (0..2)
                .map(|page| Match {
                    page,
                    count: 1,
                    excerpt: "Cat".into(),
                })
                .collect(),
        );
        reader.match_count = 2;
        let draw = |reader: &mut Reader, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(620., 470.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    reader.toolbar(ctx);
                    reader.footer(ctx);
                    reader.sidebar(ctx);
                },
            )
        };
        let visible = |out: &FullOutput, label: &str| {
            out.shapes.iter().find_map(|shape| {
                if let Shape::Text(text) = &shape.shape
                    && text.galley.text() == label
                    && shape.clip_rect.contains_rect(text.visual_bounding_rect())
                {
                    Some(text.visual_bounding_rect().center())
                } else {
                    None
                }
            })
        };
        draw(&mut reader, vec![]);
        let top = draw(&mut reader, vec![]);
        for button in ["預覽取代", "收起"] {
            assert!(visible(&top, button).is_some(), "clipped {button}");
        }
        let mut link = false;
        let mut destination = None;
        for _ in 0..36 {
            let out = draw(
                &mut reader,
                vec![
                    egui::Event::PointerMoved(pos2(95., 346.)),
                    egui::Event::MouseWheel {
                        unit: MouseWheelUnit::Point,
                        delta: vec2(0., -16.),
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
            link |= visible(&out, "搜尋多份 PDF").is_some();
            destination = visible(&out, "第 2 頁 · 1 筆");
            if link && destination.is_some() {
                break;
            }
        }
        assert!(link, "multi-file link is reachable");
        let pos = destination.expect("last result reachable with the wheel");
        let click = |pressed| egui::Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        draw(
            &mut reader,
            vec![egui::Event::PointerMoved(pos), click(true)],
        );
        draw(&mut reader, vec![click(false)]);
        assert_eq!(reader.page, 1);
    }

    #[test]
    fn replacing_continues_at_the_same_slot_or_wraps_across_empty_pages() {
        let row = |page, count| Match {
            page,
            count,
            excerpt: String::new(),
        };
        let h = |page, within| Hit { page, within };
        let rows = [row(0, 3), row(2, 1)];
        assert_eq!(following(&rows, h(0, 1)), Some(h(0, 1)));
        assert_eq!(following(&rows, h(0, 3)), Some(h(2, 0)));
        assert_eq!(following(&rows, h(1, 0)), Some(h(2, 0)));
        assert_eq!(following(&rows, h(2, 1)), Some(h(0, 0)));
        assert_eq!(following(&[], h(1, 0)), None);
    }

    #[test]
    fn moves_between_occurrences_wrapping_across_empty_pages() {
        let m = |page, count| Match {
            page,
            count,
            excerpt: String::new(),
        };
        let results = [m(1, 2), m(3, 1), m(8, 4)];
        let hit = |page, within| Hit { page, within };
        let first = hit(1, 0);
        let last = hit(8, 3);
        assert_eq!(destination(&results, None, 0, false), Some(first));
        assert_eq!(destination(&results, None, 2, true), Some(hit(1, 1)));
        assert_eq!(destination(&results, None, 2, false), Some(hit(3, 0)));
        assert_eq!(destination(&results, Some(first), 1, true), Some(last));
        assert_eq!(destination(&results, Some(last), 8, false), Some(first));
        assert_eq!(
            destination(&results, Some(first), 1, false),
            Some(hit(1, 1))
        );
        assert_eq!(destination(&results, Some(last), 8, true), Some(hit(8, 2)));
        assert_eq!(
            destination(&results, Some(hit(1, 1)), 1, false),
            Some(hit(3, 0))
        );
        assert_eq!(
            destination(&results, Some(hit(3, 0)), 3, true),
            Some(hit(1, 1))
        );
        assert_eq!(destination(&[], None, 0, true), None);
    }
}
