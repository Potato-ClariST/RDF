use super::*;
use crate::job::Job;
use crate::redact::{Mark, Mode, selective::Summary};
#[cfg(test)]
mod tests;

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
    mode: Mode,
    exporting: bool,
    saved: Option<Saved>,
}

struct Saved {
    path: PathBuf,
    selective: Option<Summary>,
}

impl Reader {
    pub(super) fn can_redact(&self) -> bool {
        let access = self.access();
        !self.busy
            && self.info.is_some()
            && access.copy
            && access.edit
            && !access.signed
            && !access.protected
    }

    pub(super) fn start_redaction(&mut self) {
        if !self.can_redact() {
            return;
        }
        self.redactions = Some(Draft {
            editing: self.editing,
            marks: Vec::new(),
            redo: Vec::new(),
            prompt: None,
            mode: Mode::Image,
            exporting: false,
            saved: None,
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

    pub(super) fn redaction_complete(&mut self, path: PathBuf, summary: Option<Summary>) {
        self.busy = false;
        self.tools.job = None;
        self.error = None;
        if let Some(draft) = &mut self.redactions {
            draft.exporting = false;
            draft.prompt = None;
            draft.saved = Some(Saved {
                path,
                selective: summary,
            });
        } else {
            self.status = format!("已建立遮蔽副本 · {}", file_name(&path));
        }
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
            .is_some_and(|draft| draft.exporting || draft.prompt.is_some() || draft.saved.is_some())
    }

    pub(super) fn ask_discard(&mut self, ctx: &Context, quit: bool) {
        if let Some(draft) = &mut self.redactions {
            if draft.marks.is_empty() || draft.saved.is_some() {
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
            if !self.cancel_box_drag() {
                self.ask_discard(ctx, false);
            }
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

    fn redaction_result(&mut self, ctx: &Context) {
        let pages = self.count();
        let Some(draft) = &mut self.redactions else {
            return;
        };
        let Some(saved) = &draft.saved else {
            return;
        };
        let colors = Palette::current(ctx);
        let (mut open, mut done, mut back) = (false, false, false);
        let modal = Modal::new(Id::new("redaction_result")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 64.).clamp(340., 500.));
            ui.heading("已建立遮蔽副本");
            ui.add(Label::new(RichText::new(file_name(&saved.path)).strong()).truncate())
                .on_hover_text(saved.path.display().to_string());
            if let Some(folder) = saved.path.parent().filter(|p| !p.as_os_str().is_empty()) {
                ui.add(
                    Label::new(RichText::new(folder.display().to_string()).color(colors.muted))
                        .truncate(),
                )
                .on_hover_text(saved.path.display().to_string());
            }
            ui.separator();
            if let Some(summary) = &saved.selective {
                ui.label(format!(
                    "全份 {} 頁，{} 頁保留文字或圖形，{} 頁以圖片顯示。",
                    summary.pages,
                    summary.reconstructed,
                    summary.pages - summary.reconstructed
                ));
                ui.label(format!(
                    "可搜尋文字 {} 字，向量圖形 {} 個。",
                    summary.characters, summary.drawings
                ));
            } else {
                ui.label(format!(
                    "全份 {pages} 頁已轉成圖片，沒有可搜尋文字或向量圖形。"
                ));
            }
            ui.label("已核對副本。分享前請再檢查遮蔽位置及框外內容。");
            ui.label(
                RichText::new("返回預覽可保留框選、改用其他模式，再另存一份。").color(colors.muted),
            );
            ui.separator();
            ui.horizontal(|ui| {
                back = ui.button("返回預覽").clicked();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    open = ui.add(primary("開啟副本", colors)).clicked();
                    done = ui.button("完成").clicked();
                });
            });
        });
        if done || open {
            self.status = format!("已建立遮蔽副本 · {}", file_name(&saved.path));
            if open {
                self.pending_open.push_front(saved.path.clone());
            }
            self.end_redaction();
        } else if back || modal.should_close() {
            draft.saved = None;
            self.status = "已保留框選。再次匯出時，請使用新的檔名。".into();
        }
    }

    // Keep the same prompt and marks on file-picker cancellation, invalid
    // names and worker dispatch errors. No pending output path is reused.
    fn submit_redaction(&mut self, path: Option<PathBuf>) {
        let Some(path) = path else {
            return;
        };
        let Some(draft) = self.redactions.as_ref() else {
            return;
        };
        if draft.prompt != Some(Prompt::Export) || draft.marks.is_empty() || !self.can_redact() {
            return;
        }
        let mode = draft.mode;
        let marks = draft.marks.clone();
        let job = Job::default();
        if self.request(Request::Redact {
            path,
            mode,
            marks,
            job: job.clone(),
        }) {
            if let Some(draft) = &mut self.redactions {
                draft.prompt = None;
                draft.exporting = true;
            }
            self.tools.job = Some((job, "建立及核對遮蔽副本", 1, self.count()));
        }
    }

    pub(super) fn redaction_dialog(&mut self, ctx: &Context) {
        let Some(draft) = &mut self.redactions else {
            return;
        };
        if draft.saved.is_some() {
            self.redaction_result(ctx);
            return;
        }
        if draft.exporting && !self.busy {
            draft.exporting = false;
            if self.error.is_some() {
                draft.prompt = Some(Prompt::Export);
            }
        }
        let Some(prompt) = draft.prompt else {
            return;
        };
        let colors = Palette::current(ctx);
        let (mut confirm, mut cancel) = (false, false);
        let exporting = prompt == Prompt::Export;
        let modal = Modal::new(Id::new(("redaction_prompt", exporting))).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 64.).clamp(340., 520.));
            ui.spacing_mut().item_spacing.y = 5.;
            let count = draft.marks.len();
            if exporting {
                ui.heading(format!("永久遮蔽 {count} 處內容？"));
                ui.label("請完全框住敏感內容，包括其他頁的重複資料。原檔不變。");
                ui.add_space(4.);
                let previous = draft.mode;
                ui.scope(|ui| {
                    ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1_f32, colors.muted);
                    ui.radio_value(&mut draft.mode, Mode::Image, "整份文件轉成圖片");
                    ui.label(
                        RichText::new("保留遮蔽後的畫面，移除所有可搜尋文字及向量物件。")
                            .color(colors.muted),
                    );
                    ui.radio_value(&mut draft.mode, Mode::Selective, "保留可驗證的文字與圖形");
                    ui.label(
                        RichText::new(concat!(
                            "重建框外可核對的文字、直線及矩形。其他部分只保留已遮蔽的畫面。",
                            "最多 256 頁、2048 處標記。"
                        ))
                        .color(colors.muted),
                    );
                });
                if draft.mode != previous {
                    self.error = None;
                }
                ui.add_space(4.);
                ui.label(concat!(
                    "兩者均移除中繼資料、附件、連結、書籤、互動表單及歷史版本。",
                    "框外可見的批註及表單內容仍會顯示。"
                ));
                if let Some(error) = &self.error {
                    ScrollArea::vertical()
                        .id_salt("redaction_error")
                        .max_height((ctx.content_rect().height() - 355.).clamp(50., 140.))
                        .show(ui, |ui| {
                            ui.label(RichText::new(error).color(colors.error));
                        });
                }
            } else {
                ui.heading("放棄遮蔽預覽？");
                ui.label(format!("將清除 {count} 處標記。原始文件不會變更。"));
            }
            ui.separator();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if exporting {
                    "另存遮蔽副本"
                } else {
                    "放棄標記"
                };
                confirm = ui.add(primary(label, colors)).clicked();
                cancel = ui.button("返回預覽").clicked();
            });
        });
        if cancel || modal.should_close() {
            draft.prompt = None;
            self.error = None;
        } else if confirm {
            if exporting {
                self.error = None;
                let path = self.copy_path("redacted");
                self.submit_redaction(path);
            } else {
                self.end_redaction();
                if prompt == Prompt::Quit {
                    self.quit(ctx);
                }
            }
        }
    }
}
