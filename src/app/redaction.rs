use super::*;
use crate::job::Job;
use crate::redact::Mark;

#[derive(PartialEq, Clone, Copy)]
enum Prompt {
    Export,
    Discard,
    Quit,
}

pub(super) struct Draft {
    editing: bool,
    marks: Vec<Mark>,
    redo: Vec<Mark>,
    prompt: Option<Prompt>,
}

impl Reader {
    pub(super) fn start_redaction(&mut self) {
        if self.busy || self.access().signed || self.access().protected {
            return;
        }
        self.redactions = Some(Draft {
            editing: self.editing,
            marks: Vec::new(),
            redo: Vec::new(),
            prompt: None,
        });
        self.editing = false;
        self.selection = None;
        self.error = None;
        self.status.clear();
        self.panel = Panel::Pages;
        self.set_tool(PageTool::Redact);
    }

    pub(super) fn end_redaction(&mut self) {
        if let Some(draft) = self.redactions.take() {
            self.editing = draft.editing;
        }
        self.set_tool(PageTool::Select);
    }

    pub(super) fn mark_area(&mut self, area: Rect) {
        if let Some(draft) = &mut self.redactions {
            draft.marks.push(Mark {
                page: self.page,
                bounds: area,
            });
            draft.redo.clear();
        }
    }

    fn redaction_history(&mut self, undo: bool) {
        if let Some(draft) = &mut self.redactions {
            let (from, to) = if undo {
                (&mut draft.marks, &mut draft.redo)
            } else {
                (&mut draft.redo, &mut draft.marks)
            };
            if let Some(mark) = from.pop() {
                to.push(mark);
                self.navigate(mark.page);
            }
        }
    }

    pub(super) fn paint_redactions(&self, painter: &Painter, page: i32, rect: Rect) {
        if let Some(draft) = &self.redactions {
            for mark in draft.marks.iter().filter(|mark| mark.page == page) {
                painter.rect_filled(annotation_pixels(rect, mark.bounds), 0.0, Color32::BLACK);
            }
        }
    }

    pub(super) fn redaction_modal(&self) -> bool {
        self.redactions
            .as_ref()
            .is_some_and(|draft| draft.prompt.is_some())
    }

    pub(super) fn ask_discard(&mut self, ctx: &Context, quit: bool) {
        if let Some(draft) = &mut self.redactions {
            if draft.marks.is_empty() {
                self.end_redaction();
                if quit {
                    self.quit(ctx);
                }
            } else {
                draft.prompt = Some(if quit { Prompt::Quit } else { Prompt::Discard });
            }
        }
    }

    pub(super) fn redaction_keys(&mut self, ctx: &Context) {
        if self.busy || ctx.wants_keyboard_input() {
            return;
        }
        let key = |m, k| ctx.input_mut(|i| i.consume_key(m, k));
        if key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || key(Modifiers::COMMAND, Key::Y) {
            self.redaction_history(false);
        } else if key(Modifiers::COMMAND, Key::Z) {
            self.redaction_history(true);
        } else if key(Modifiers::NONE, Key::Escape) {
            self.ask_discard(ctx, false);
        } else if key(Modifiers::COMMAND, Key::S) {
            if let Some(draft) = &mut self.redactions
                && !draft.marks.is_empty()
            {
                draft.prompt = Some(Prompt::Export);
            }
        } else if key(Modifiers::NONE, Key::PageDown) {
            self.navigate(self.page + 1);
        } else if key(Modifiers::NONE, Key::PageUp) {
            self.navigate(self.page - 1);
        }
    }

    pub(super) fn redaction_bar(&mut self, ui: &mut Ui, colors: Palette) {
        let Some(draft) = &mut self.redactions else {
            return;
        };
        let count = draft.marks.len();
        ui.label(RichText::new("遮蔽預覽").strong().color(colors.accent));
        ui.label(format!("{count} 處"));
        ui.separator();
        let undo = ui
            .add_enabled(count > 0 && !self.busy, button("復原"))
            .on_hover_text("Ctrl+Z")
            .clicked();
        let redo = ui
            .add_enabled(!draft.redo.is_empty() && !self.busy, button("重做"))
            .on_hover_text("Ctrl+Shift+Z")
            .clicked();
        if ui.available_width() > 510.0 {
            ui.label(RichText::new("拖曳框選敏感內容，可跨頁標記。").color(colors.muted));
        }
        let mut cancel = false;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add_enabled(count > 0 && !self.busy, primary("匯出遮蔽副本", colors))
                .clicked()
            {
                draft.prompt = Some(Prompt::Export);
            }
            cancel = ui.add_enabled(!self.busy, button("取消")).clicked();
        });
        if undo || redo {
            self.redaction_history(undo);
        } else if cancel {
            self.ask_discard(ui.ctx(), false);
        }
    }

    pub(super) fn redaction_dialog(&mut self, ctx: &Context) {
        let Some(draft) = &mut self.redactions else {
            return;
        };
        let Some(prompt) = draft.prompt else { return };
        let colors = Palette::current(ctx);
        let mut confirm = false;
        let mut cancel = false;
        let exporting = prompt == Prompt::Export;
        let modal = Modal::new(Id::new("redaction_prompt")).show(ctx, |ui| {
            ui.set_width(410.0);
            let count = draft.marks.len();
            if exporting {
                ui.heading(format!("永久遮蔽 {count} 處內容？"));
                ui.label("請確認所有敏感內容都已完全遮住。副本會將整份文件轉成圖片，黑色區域下的原始內容將無法復原。");
                ui.label(RichText::new("副本不保留可搜尋文字、連結、書籤、可填寫表單或編輯記錄。原檔不會變更。").color(colors.muted));
            } else {
                ui.heading("放棄遮蔽預覽？");
                ui.label(format!("將清除 {count} 處標記。原始文件不會變更。"));
            }
            ui.separator();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                confirm = ui.add(primary(if exporting {"另存遮蔽副本"} else {"放棄標記"}, colors)).clicked();
                cancel = ui.button("返回預覽").clicked();
            });
        });
        if cancel || modal.should_close() {
            draft.prompt = None;
        } else if confirm {
            draft.prompt = None;
            if exporting {
                let marks = draft.marks.clone();
                if let Some(path) = self.copy_path("redacted") {
                    let job = Job::default();
                    if self.request(Request::Redact {
                        path,
                        marks,
                        job: job.clone(),
                    }) {
                        self.tools.job = Some((job, "建立遮蔽副本", 1, self.count()));
                    }
                }
            } else {
                self.end_redaction();
                if prompt == Prompt::Quit {
                    self.quit(ctx);
                }
            }
        }
    }
}
