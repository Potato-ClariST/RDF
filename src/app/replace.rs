//! Ctrl+H shares the document search and the current highlighted occurrence.
use super::*;
use crate::{
    job::Job,
    pdf::replace::{Change, Options, Plan},
};

#[derive(Clone, Copy, PartialEq, Default)]
enum Scope {
    #[default]
    Current,
    Page,
    All,
}

#[derive(Default)]
pub(super) struct Replace {
    pub open: bool,
    pub preview: Option<Box<Plan>>,
    pub applying: Option<usize>,
    scope: Scope,
    value: String,
    focus: bool,
}

impl Reader {
    fn can_replace(&self) -> bool {
        let access = self.access();
        access.copy && access.edit && self.redactions.is_none()
    }

    pub(super) fn open_replace(&mut self) {
        self.panel = Panel::Search;
        if !self.can_replace() {
            self.status = "此文件不允許取代文字".into();
            self.focus_search = true;
            return;
        }
        self.replacement.open = true;
        self.replacement.focus = self.match_count > 0;
        self.focus_search = !self.replacement.focus;
    }

    fn replace_input_id(&self) -> Id {
        Id::new(("replace-with", self.active_tab))
    }

    pub(super) fn prepare_replacement_focus(&mut self, ctx: &Context) {
        if std::mem::take(&mut self.replacement.focus)
            && self.replacement.open
            && self.can_replace()
        {
            find::focus_input(ctx, self.replace_input_id(), &self.replacement.value);
        }
    }

    pub(super) fn replacement_input(&mut self, ui: &mut Ui, focus: bool) -> bool {
        if !self.replacement.open || !self.can_replace() {
            return false;
        }
        let id = self.replace_input_id();
        let response = ui.add_sized(
            [ui.available_width(), 30.],
            TextEdit::singleline(&mut self.replacement.value)
                .id(id)
                .hint_text("取代為"),
        );
        if response.changed() {
            self.find.review = false;
            self.find.pending_preview = false;
        }
        keyboard::named(&response, "取代為", "Ctrl+H");
        if focus {
            // Enter in the search box was already handled in this frame.
            find::focus_input(ui.ctx(), id, &self.replacement.value);
        }
        !focus && response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
    }

    pub(super) fn replacement_continuation(&self) -> Option<find::Hit> {
        if self.replacement.applying != Some(1) || self.replacement.scope != Scope::Current {
            return None;
        }
        let within = self.current_hit()?;
        let added = self
            .search_options
            .term(&self.query)
            .matches_in(self.replacement.value.chars())
            .len();
        Some(find::Hit {
            page: self.page,
            within: within + added,
        })
    }

    pub(super) fn replace_controls(&mut self, ui: &mut Ui, enter: bool) {
        if !self.can_replace() {
            return;
        }
        if !self.replacement.open {
            if ui.link("取代文字  ·  Ctrl+H").clicked() {
                self.open_replace();
            }
            return;
        }
        let previous = self.replacement.scope;
        ui.horizontal(|ui| {
            for (scope, label) in [
                (Scope::Current, "這筆"),
                (Scope::Page, "本頁"),
                (Scope::All, "全部"),
            ] {
                ui.selectable_value(&mut self.replacement.scope, scope, label);
            }
        });
        if previous != self.replacement.scope {
            self.find.review = false;
            self.find.pending_preview = false;
        }
        let ready = !self.busy
            && !self.query.trim().is_empty()
            && !self.find.review
            && (self.results.is_none()
                || self.find.running.is_some()
                || (self.match_count > 0
                    && (self.replacement.scope != Scope::Page
                        || self
                            .results
                            .as_ref()
                            .is_some_and(|r| r.iter().any(|m| m.page == self.page)))));
        ui.horizontal(|ui| {
            let label = if self.find.review {
                "搜尋中…"
            } else {
                "預覽取代"
            };
            if ui
                .add_enabled(ready, button(label))
                .on_hover_text("Enter")
                .clicked()
                || (enter && ready)
            {
                self.start_review();
            }
            if ui.button("收起").clicked() {
                self.find.review = false;
                self.find.pending_preview = false;
                self.replacement.open = false;
            }
        });
        if self.match_count > 0 && !ready && self.find.running.is_none() && !self.busy {
            ui.small("本頁沒有相符文字，請切換頁面或範圍。");
        }
        ui.separator();
    }

    pub(super) fn start_review(&mut self) {
        if self.results.is_none() && self.find.running.is_none() {
            self.begin_search(self.replacement.scope != Scope::Page);
        }
        if self.find.running.is_some() {
            self.find.review = true;
        } else {
            self.review_current_results();
        }
    }

    pub(super) fn review_current_results(&mut self) {
        if !self.replacement.open || self.panel != Panel::Search || !self.can_replace() || self.busy
        {
            return;
        }
        if self.replacement.scope == Scope::Current
            && self.current_hit().is_none()
            && self.match_count > 0
        {
            self.step_match(false);
        }
        let Some(results) = &self.results else { return };
        let pages: Vec<_> = results
            .iter()
            .filter(|m| self.replacement.scope == Scope::All || m.page == self.page)
            .map(|m| (m.page, m.count))
            .collect();
        let within = if self.replacement.scope == Scope::Current {
            self.current_hit()
        } else {
            None
        };
        if pages.is_empty() || (self.replacement.scope == Scope::Current && within.is_none()) {
            return;
        }
        let first = pages[0].0 + 1;
        let last = pages[pages.len() - 1].0 + 1;
        let job = Job::default();
        let options = Options {
            pages,
            within,
            query: self.query.trim().into(),
            filters: self.search_options,
            replacement: self.replacement.value.clone(),
        };
        if self.request(Request::ReviewReplacements(options, job.clone())) {
            self.find.pending_preview = true;
            self.tools.job = Some((job, "準備取代預覽", first, last));
        }
    }

    pub(super) fn replace_dialog(&mut self, ctx: &Context) {
        let Some(plan) = &mut self.replacement.preview else {
            return;
        };
        let mut apply = false;
        let mut cancel = false;
        let colors = Palette::current(ctx);
        let deleting = self.replacement.value.trim().is_empty();
        let modal = Modal::new(Id::new("replace-preview")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 72.).clamp(310., 550.));
            ui.heading(if deleting {
                "預覽刪除"
            } else {
                "預覽取代"
            });
            ui.add_space(4.);
            if plan.changes.is_empty() {
                ui.strong("沒有可安全取代的文字");
            } else {
                summary(ui, plan);
            }
            if plan.skipped > 0 {
                ui.label(format!(
                    "已略過 {} 筆。文字相同、掃描文字、跨物件或整行刪除均不會更改。",
                    plan.skipped
                ));
            }
            if !plan.changes.is_empty() {
                let reserved = if plan.skipped > 0 { 42. } else { 0. }
                    + if self.error.is_some() { 60. } else { 0. };
                let height = (ctx.content_rect().height() - 268. - reserved).clamp(100., 398.);
                change_list(ui, plan, colors, height);
                ui.separator();
                ui.label(
                    RichText::new("整批可一次復原。如遇字型或排版問題，原文會保留。")
                        .color(colors.muted)
                        .size(14.),
                );
            }
            if let Some(error) = &self.error {
                ScrollArea::vertical()
                    .id_salt("review-error")
                    .max_height(54.)
                    .show(ui, |ui| {
                        ui.colored_label(colors.error, error);
                    });
            }
            ui.add_space(6.);
            ui.horizontal(|ui| {
                if !plan.changes.is_empty() {
                    let enabled = plan.count() > 0 && !self.busy;
                    let action = if deleting {
                        "確認刪除"
                    } else {
                        "套用取代"
                    };
                    apply = ui
                        .add_enabled(enabled, primary(action, colors))
                        .on_hover_text("Ctrl+Enter")
                        .clicked()
                        || (enabled
                            && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)));
                }
                cancel = ui.button("返回").clicked();
            });
        });
        if apply {
            let count = plan.count();
            let first = plan.changes[0].page + 1;
            let last = plan.changes[plan.changes.len() - 1].page + 1;
            let task = plan.clone();
            let job = Job::default();
            if self.request(Request::Edit(
                self.page,
                Edit::ReplaceMatches(task, job.clone()),
            )) {
                self.tools.job = Some((job, "取代並核對文字", first, last));
                self.replacement.applying = Some(count);
            }
        } else if cancel || modal.should_close() {
            self.replacement.preview = None;
            self.error = None;
            self.replacement.focus = true;
        }
    }
}

fn summary(ui: &mut Ui, plan: &mut Plan) {
    let count = plan.count();
    ui.horizontal(|ui| {
        ui.strong(format!("已選 {count} 筆 · 共 {} 行", plan.changes.len()));
        if plan.changes.len() > 1 {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let select = if ui.button("取消全選").clicked() {
                    Some(false)
                } else if ui.button("全選").clicked() {
                    Some(true)
                } else {
                    None
                };
                if let Some(selected) = select {
                    for change in &mut plan.changes {
                        change.selected = selected;
                    }
                }
            });
        }
    });
}

#[cfg(test)]
#[test]
fn typing_in_the_same_frame_as_find_or_replace_keeps_the_entire_input() {
    for height in [470., 850.] {
        let (mut reader, _requests) = crate::app::interaction_tests::reader();
        let ctx = Context::default();
        appearance::configure(&ctx);
        let frame = |reader: &mut Reader, shortcut: Option<Key>, value: &str| {
            let mut events = Vec::new();
            if let Some(key) = shortcut {
                events.push(Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::COMMAND,
                });
            }
            events.push(Event::Text(value.into()));
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(620., height))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    reader.shortcuts(ctx);
                    reader.toolbar(ctx);
                    reader.sidebar(ctx);
                },
            );
        };
        frame(&mut reader, Some(Key::F), "M");
        frame(&mut reader, None, "onday");
        assert_eq!(reader.query, "Monday");
        reader.match_count = 7;
        frame(&mut reader, Some(Key::H), "F");
        frame(&mut reader, None, "riday");
        assert_eq!(reader.query, "Monday");
        assert_eq!(reader.replacement.value, "Friday");
        frame(&mut reader, Some(Key::F), "合");
        frame(&mut reader, None, "約");
        assert_eq!(reader.query, "合約");
        assert_eq!(reader.replacement.value, "Friday");
    }
}

#[cfg(test)]
#[test]
fn tab_moves_between_find_and_replace_before_search_filters() {
    let (tx, _requests) = std::sync::mpsc::channel();
    let (_events, rx) = std::sync::mpsc::channel();
    let mut reader = Reader::with_worker(Launch::default(), ThemePreference::Light, tx, rx);
    let ctx = Context::default();
    appearance::configure(&ctx);
    reader.open_replace();
    let frame = |reader: &mut Reader, events| {
        ctx.run(
            RawInput {
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| reader.search_panel(ui));
            },
        )
    };
    let tab = |modifiers| egui::Event::Key {
        key: Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let first = frame(&mut reader, vec![]);
    let term = ctx.memory(|m| m.focused()).unwrap();
    frame(&mut reader, vec![egui::Event::Text("Cat".into())]);
    frame(&mut reader, vec![tab(Modifiers::NONE)]);
    frame(&mut reader, vec![egui::Event::Text("Dog".into())]);
    assert_eq!(reader.query, "Cat");
    assert_eq!(reader.replacement.value, "Dog");
    frame(&mut reader, vec![tab(Modifiers::SHIFT)]);
    frame(&mut reader, vec![]);
    assert_eq!(ctx.memory(|m| m.focused()), Some(term));
    let muted = Palette::current(&ctx).muted;
    assert_eq!(
        first
            .shapes
            .iter()
            .filter(|s| matches!(
                &s.shape, Shape::Rect(rect) if rect.stroke.color == muted && rect.stroke.width >= 1.
            ))
            .count(),
        2
    );
}

fn change_list(ui: &mut Ui, plan: &mut Plan, colors: Palette, height: f32) {
    ui.add_space(4.);
    let row = ui.spacing().interact_size.y.max(24.)
        + 2. * ui.text_style_height(&TextStyle::Body).max(19.)
        + 24.;
    ScrollArea::vertical()
        .id_salt("change-list")
        .max_height(height)
        .show_rows(ui, row, plan.changes.len(), |ui, range| {
            for i in range {
                let change = &mut plan.changes[i];
                ui.push_id(i, |ui| {
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width(), row),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 3.;
                            ui.separator();
                            let label =
                                format!("第 {} 頁  ·  {} 筆", change.page + 1, change.spans.len());
                            ui.checkbox(&mut change.selected, label);
                            ui.add_enabled_ui(change.selected, |ui| {
                                review_line(ui, change, false, colors);
                                review_line(ui, change, true, colors);
                            });
                        },
                    );
                });
            }
        });
}

fn review_line(ui: &mut Ui, change: &Change, after: bool, colors: Palette) {
    use egui::text::{LayoutJob, TextFormat};
    use unicode_segmentation::UnicodeSegmentation;
    let (label, value, ink, background) = if after {
        ("改為", &change.after, colors.accent, colors.selection)
    } else {
        (
            "原文",
            &change.before,
            colors.error,
            colors.error.gamma_multiply(0.12),
        )
    };
    let mut ranges = change
        .spans
        .iter()
        .map(|s| {
            if after {
                s.after.clone()
            } else {
                s.before.clone()
            }
        })
        .peekable();
    let first = ranges.peek().map_or(0, |r| r.start);
    // Show the changed word even at the end of a very long line. Keep the
    // full text for the tooltip and bound layout work on the main thread.
    let fits = value.chars().take(92).count() < 92
        && ui
            .painter()
            .layout_no_wrap(value.clone(), FontId::proportional(15.), colors.text)
            .size()
            .x
            <= ui.available_width() - 52.;
    let mut at = if fits {
        0
    } else {
        value[..first]
            .grapheme_indices(true)
            .rev()
            .nth(9)
            .map_or(0, |(i, _)| i)
    };
    let end = value[first..]
        .char_indices()
        .nth(128)
        .map_or(value.len(), |(i, _)| first + i);
    let normal = TextFormat {
        font_id: FontId::proportional(15.),
        color: colors.text,
        ..Default::default()
    };
    let highlight = TextFormat {
        color: ink,
        background,
        ..normal.clone()
    };
    let mut job = LayoutJob::default();
    if at > 0 {
        job.append("…", 0., normal.clone());
    }
    for range in ranges.take_while(|r| r.start < end) {
        job.append(&value[at..range.start], 0., normal.clone());
        at = range.end.min(end);
        job.append(&value[range.start..at], 0., highlight.clone());
    }
    job.append(&value[at..end], 0., normal.clone());
    if end < value.len() {
        job.append("…", 0., normal);
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().interact_size.y = 18.;
        ui.label(RichText::new(label).size(13.).color(colors.muted));
        ui.add(Label::new(job).truncate()).on_hover_text(value);
    });
}
