//! Occurrence navigation and cooperative search in the document sidebar.
use super::*;
use crate::{job::Job, pdf::Query};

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
    jump: bool,
    // This state belongs to a single query. Edits, cancellations and tab
    // switches discard pending previews and continuation positions with it.
    pub review: bool,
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

impl Reader {
    pub(super) fn reset_search(&mut self) {
        if let Some(job) = self.find.running.take() {
            job.cancel();
        }
        self.find = State::default();
        self.search_refresh = false;
        self.search_marks.clear();
        self.match_count = 0;
        self.results = None;
    }

    pub(super) fn stop_search(&mut self) {
        self.reset_search();
        self.find.stopped = true;
    }

    pub(super) fn begin_search(&mut self, jump: bool) {
        if self.busy || self.query.trim().is_empty() {
            return;
        }
        self.reset_search();
        let query = Query::new(&self.query);
        let job = query.job.clone();
        if self.send(Request::Search(query)) {
            self.find.running = Some(job);
            self.find.jump = jump;
        }
    }

    pub(super) fn receive_matches(&mut self, q: Query, batch: Vec<Match>) {
        if q.job.cancelled() || q.text != self.query.trim() {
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
        let can_jump = q.next.is_none() || results.last().is_some_and(|m| m.page >= self.page);
        if current_added {
            self.update_search_marks();
        }
        if self.busy || self.panel != Panel::Search {
            self.find.review = false;
            self.find.resume = None;
            return;
        }
        if self.find.jump && can_jump {
            self.find.jump = false;
            self.step_match(false);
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
        let Some(results) = self.results.as_ref() else {
            if self.find.running.is_none() {
                self.begin_search(true);
            }
            return;
        };
        if let Some(hit) = destination(results, self.find.active, self.page, back) {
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
        self.find.jump = false;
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
        let colors = Palette::current(ui.ctx());
        ui.add_space(5.);
        let field = ui.add_sized(
            [ui.available_width(), 30.],
            TextEdit::singleline(&mut self.query)
                .id_salt("find-term")
                .hint_text("搜尋文件內容"),
        );
        if self.focus_search {
            field.request_focus();
            if let Some(mut state) = TextEdit::load_state(ui.ctx(), field.id) {
                use egui::text::{CCursor, CCursorRange};
                state.cursor.set_char_range(Some(CCursorRange::two(
                    CCursor::new(0),
                    CCursor::new(self.query.chars().count()),
                )));
                state.store(ui.ctx(), field.id);
            }
            self.focus_search = false;
        }
        if field.changed() {
            self.reset_search();
        }
        let enter = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        let ready = !self.busy && !self.query.trim().is_empty();
        let replacing = self.replacement_input(ui, enter && ready);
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
            if self.match_count > 0 {
                self.step_match(ui.input(|i| i.modifiers.shift));
            } else if self.find.running.is_none() {
                self.begin_search(true);
            }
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
            ui.strong(status);
            let height = ui.text_style_height(&TextStyle::Body)
                + 2. * ui.text_style_height(&TextStyle::Small).max(17.)
                + 2. * ui.spacing().item_spacing.y
                + 12.;
            let mut scroll = ScrollArea::vertical().id_salt(("results", &self.query));
            if let Some(row) = self.find.row.take() {
                scroll = scroll.vertical_scroll_offset(
                    ((height + ui.spacing().item_spacing.y) * row as f32
                        - ui.available_height() * 0.35)
                        .max(0.),
                );
            }
            scroll.show_rows(ui, height, results.len(), |ui, rows| {
                for result in &results[rows] {
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width(), height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.separator();
                            let selected = self.find.active.is_some_and(|a| a.page == result.page);
                            if ui
                                .selectable_label(
                                    selected,
                                    format!("第 {} 頁 · {} 筆", result.page + 1, result.count),
                                )
                                .clicked()
                            {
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
                                .add(Label::new(preview).wrap().sense(Sense::click()))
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
