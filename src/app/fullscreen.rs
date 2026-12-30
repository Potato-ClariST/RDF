//! Full-screen reading keeps the original tab and reading geometry. Leave the
//! page selection tool active so a stray click cannot place a drawing.
use super::*;

pub(super) struct Session {
    pub(super) tab: Option<TabId>,
    was_editing: bool,
    show_until: f64,
    last_status: String,
    last_error: Option<String>,
    message_until: f64,
}

const VISIBLE: f64 = 2.8;

impl Reader {
    fn clear_focus(&mut self, ctx: &Context) {
        if let Some(id) = ctx.memory(|m| m.focused()) {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
        self.zoom_controls = Default::default();
    }

    pub(super) fn enter_fullscreen(&mut self, ctx: &Context) {
        if self.count() == 0
            || self.fullscreen.is_some()
            || self.busy
            || self.redactions.is_some()
            || self.organizer.is_some()
            || self.intent.is_some()
            || self.print_preview_open()
            || self.marks.showing()
            || self.file_search.showing
            || self.draft.is_some()
            || self.choice_draft.is_some()
            || self.replacement.preview.is_some()
        {
            return;
        }
        self.fullscreen = Some(Session {
            tab: self.active_tab,
            was_editing: self.editing,
            last_status: self.status.clone(),
            last_error: self.error.clone(),
            message_until: 0.,
            show_until: ctx.input(|i| i.time) + VISIBLE,
        });
        self.clear_focus(ctx);
        self.editing = false;
        self.set_tool(PageTool::Select);
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
        ctx.request_repaint();
    }

    pub(super) fn exit_fullscreen(&mut self, ctx: &Context) {
        if let Some(mode) = self.fullscreen.take() {
            if self.active_tab == mode.tab && self.info.is_some() {
                self.editing = mode.was_editing && self.access().edit;
            }
            self.clear_focus(ctx);
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
            ctx.request_repaint();
        }
    }

    pub(super) fn fullscreen_keys(&mut self, ctx: &Context) -> bool {
        if Popup::is_any_open(ctx) {
            return false;
        }
        let key = |mods, k| ctx.input_mut(|i| i.consume_key(mods, k));
        if key(Modifiers::NONE, Key::F11) || key(Modifiers::COMMAND, Key::L) {
            if self.fullscreen.is_some() {
                self.exit_fullscreen(ctx);
            } else {
                self.enter_fullscreen(ctx);
            }
            return true;
        }
        if self.fullscreen.is_none() {
            return false;
        }
        if self.tool != PageTool::Snapshot && key(Modifiers::NONE, Key::Escape) {
            self.exit_fullscreen(ctx);
            return true;
        }
        // Return to the normal workspace for commands with their own panels.
        if ctx.input(|i| {
            i.key_pressed(Key::F3)
                || i.key_pressed(Key::F6)
                || (i.modifiers.command
                    && [
                        Key::O,
                        Key::N,
                        Key::W,
                        Key::Tab,
                        Key::F,
                        Key::H,
                        Key::P,
                        Key::S,
                        Key::Z,
                        Key::Y,
                    ]
                    .iter()
                    .any(|&k| i.key_pressed(k)))
                || !i.raw.dropped_files.is_empty()
        }) {
            self.exit_fullscreen(ctx);
            return false;
        }
        if self.busy
            || ctx
                .memory(|m| m.focused())
                .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some())
        {
            return false;
        }
        if key(Modifiers::NONE, Key::Home) {
            self.navigate(0);
        } else if key(Modifiers::NONE, Key::End) {
            self.navigate(self.count() - 1);
        } else if key(Modifiers::NONE, Key::ArrowLeft) || key(Modifiers::SHIFT, Key::Space) {
            self.turn_row(false);
        } else if key(Modifiers::NONE, Key::ArrowRight) || key(Modifiers::NONE, Key::Space) {
            self.turn_row(true);
        } else {
            return false;
        }
        true
    }

    pub(super) fn reader_controls(&mut self, ctx: &Context) {
        if self.canvas_blocked(ctx) {
            return;
        }
        let Some(mode) = &mut self.fullscreen else {
            return;
        };
        let (time, wake) = ctx.input(|input| {
            (
                input.time,
                input.pointer.delta() != Vec2::ZERO
                    || input.pointer.any_pressed()
                    || input.events.iter().any(|event| {
                        matches!(
                            event,
                            egui::Event::Key { pressed: true, .. } | egui::Event::PointerMoved(_)
                        )
                    }),
            )
        });
        if self.status != mode.last_status || self.error != mode.last_error {
            mode.last_status.clone_from(&self.status);
            mode.last_error.clone_from(&self.error);
            mode.message_until = time + VISIBLE;
            mode.show_until = mode.message_until;
        }
        if wake {
            mode.show_until = time + VISIBLE;
        }
        if mode.show_until <= time {
            return;
        }
        let notice = if self.tool == PageTool::Snapshot {
            Some("拖曳框選快照，放開即複製 · Esc 取消")
        } else if mode.message_until > time {
            self.error
                .as_deref()
                .or(Some(&self.status))
                .filter(|text| !text.is_empty())
        } else {
            None
        };
        if let Some(notice) = notice {
            Area::new(Id::new("reading-notice"))
                .anchor(Align2::CENTER_TOP, vec2(0., 20.))
                .order(Order::Foreground)
                .interactable(false)
                .show(ctx, |ui| {
                    Frame::popup(ui.style()).inner_margin(10).show(ui, |ui| {
                        ui.set_max_width((ctx.content_rect().width() - 90.).clamp(200., 600.));
                        ui.add(Label::new(notice).wrap());
                    });
                });
        }
        let colors = Palette::current(ctx);
        let mut exit = false;
        let area = Area::new(Id::new("reading-controls"))
            .anchor(Align2::CENTER_BOTTOM, vec2(0., -20.))
            .order(Order::Foreground)
            .default_width(440.)
            .movable(false)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(colors.surface)
                    .inner_margin(9)
                    .corner_radius(12)
                    .stroke(Stroke::new(1.0_f32, colors.border))
                    .shadow(ui.visuals().popup_shadow)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.;
                            ui.spacing_mut().button_padding.x = 8.;
                            let total = self.count() as usize;
                            let row = self.visible_layout().row(self.page as usize, total);
                            if ui
                                .add_enabled(row.start > 0, button("上一頁"))
                                .on_hover_text("上一組 · ← 或 Page Up")
                                .clicked()
                            {
                                self.turn_row(false);
                            }
                            let label = if row.len() > 1 {
                                format!("{}–{} / {}", row.start + 1, row.end, total)
                            } else {
                                format!("{} / {}", row.start + 1, total)
                            };
                            ui.label(RichText::new(label).strong());
                            if ui
                                .add_enabled(row.end < total, button("下一頁"))
                                .on_hover_text("下一組 · → 或空白鍵")
                                .clicked()
                            {
                                self.turn_row(true);
                            }
                            ui.separator();
                            if self.reading.single_column() {
                                self.column_size_controls(ui);
                            } else {
                                if ui.button("−").on_hover_text("縮小 · Ctrl+−").clicked() {
                                    self.zoom_by(0.8);
                                }
                                let ratio = self.magnification().map_or_else(
                                    || "全頁".to_owned(),
                                    |v| format!("{:.0}%", v * 100.),
                                );
                                if ui
                                    .button(ratio)
                                    .on_hover_text("顯示全頁 · Ctrl+0")
                                    .clicked()
                                {
                                    self.fit_page();
                                }
                                if ui.button("+").on_hover_text("放大 · Ctrl++").clicked() {
                                    self.zoom_by(1.25);
                                }
                            }
                            ui.separator();
                            exit = ui
                                .add(primary("退出全螢幕", colors))
                                .on_hover_text("Esc 或 F11")
                                .clicked();
                        });
                    });
            });
        if exit {
            self.exit_fullscreen(ctx);
        } else if let Some(mode) = &mut self.fullscreen {
            if area.response.contains_pointer() {
                mode.show_until = time + VISIBLE;
            }
            ctx.request_repaint_after(Duration::from_secs_f64((mode.show_until - time).max(0.05)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::interaction_tests::reader;

    fn key(ctx: &Context, doc: &mut Reader, k: Key, mods: Modifiers) -> Vec<ViewportCommand> {
        let output = ctx.run(
            RawInput {
                events: vec![egui::Event::Key {
                    key: k,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: mods,
                }],
                modifiers: mods,
                ..Default::default()
            },
            |ctx| doc.shortcuts(ctx),
        );
        output.viewport_output[&ViewportId::ROOT].commands.clone()
    }

    #[test]
    fn entering_and_leaving_preserves_the_workspace_and_skips_empty_documents() {
        let (mut doc, _) = reader();
        let ctx = Context::default();
        doc.editing = true;
        doc.panel = Panel::Outline;
        let cmds = key(&ctx, &mut doc, Key::F11, Modifiers::NONE);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, ViewportCommand::Fullscreen(true)))
        );
        assert!(!doc.editing && doc.fullscreen.is_some());
        let cmds = key(&ctx, &mut doc, Key::Escape, Modifiers::NONE);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, ViewportCommand::Fullscreen(false)))
        );
        assert!(doc.editing && doc.fullscreen.is_none() && doc.panel == Panel::Outline);
        doc.info = None;
        key(&ctx, &mut doc, Key::F11, Modifiers::NONE);
        assert!(doc.fullscreen.is_none());
    }

    #[test]
    fn fullscreen_column_visits_every_page_and_keeps_the_spread_preference() {
        let (mut doc, _) = reader();
        let ctx = Context::default();
        doc.info.as_mut().unwrap().pages = 7;
        doc.facing = Facing {
            enabled: true,
            cover: true,
        };
        doc.enter_column();
        key(&ctx, &mut doc, Key::F11, Modifiers::NONE);
        assert!(doc.fullscreen.is_some());
        for expected in 1..7 {
            key(&ctx, &mut doc, Key::ArrowRight, Modifiers::NONE);
            assert_eq!(doc.page, expected);
        }
        key(&ctx, &mut doc, Key::Space, Modifiers::SHIFT);
        assert_eq!(doc.page, 5);
        key(&ctx, &mut doc, Key::Escape, Modifiers::NONE);
        assert!(doc.reading.single_column());
        assert!(!doc.visible_layout().enabled);
        doc.reading.leave_column();
        assert!(doc.visible_layout().enabled && doc.visible_layout().cover);
    }

    #[test]
    fn facing_shortcuts_and_search_use_the_same_tab() {
        let (mut doc, _) = reader();
        let ctx = Context::default();
        doc.info.as_mut().unwrap().pages = 7;
        doc.facing = Facing {
            enabled: true,
            cover: true,
        };
        key(&ctx, &mut doc, Key::L, Modifiers::COMMAND);
        assert!(doc.fullscreen.is_some());
        for (k, mods, page) in [
            (Key::ArrowRight, Modifiers::NONE, 1),
            (Key::Space, Modifiers::NONE, 3),
            (Key::Space, Modifiers::SHIFT, 1),
            (Key::ArrowLeft, Modifiers::NONE, 0),
            (Key::End, Modifiers::NONE, 6),
            (Key::Home, Modifiers::NONE, 0),
        ] {
            key(&ctx, &mut doc, k, mods);
            assert_eq!(doc.page, page);
        }
        key(&ctx, &mut doc, Key::F, Modifiers::COMMAND);
        assert!(doc.fullscreen.is_none() && doc.panel == Panel::Search && doc.focus_search);
    }

    #[test]
    fn first_pointer_movement_wakes_the_controls_after_pointer_leave() {
        let (mut doc, _) = reader();
        let ctx = Context::default();
        key(&ctx, &mut doc, Key::F11, Modifiers::NONE);
        for (time, event) in [
            (5., egui::Event::PointerGone),
            (6., egui::Event::PointerMoved(pos2(120., 60.))),
        ] {
            let _ = ctx.run(
                RawInput {
                    time: Some(time),
                    events: vec![event],
                    ..Default::default()
                },
                |ctx| doc.reader_controls(ctx),
            );
            assert_eq!(
                doc.fullscreen.as_ref().unwrap().show_until > time,
                time == 6.
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn printing_shields_the_page_and_blocks_fullscreen() {
        let (mut doc, _) = reader();
        let ctx = Context::default();
        doc.print();
        assert!(doc.canvas_blocked(&ctx));
        key(&ctx, &mut doc, Key::F11, Modifiers::NONE);
        assert!(doc.fullscreen.is_none());
        doc.printing = None;
        assert!(!doc.canvas_blocked(&ctx));
    }
}
