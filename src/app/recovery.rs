//! User-controlled recovery. No original is ever the default save target.
use super::*;
use crate::pdf::recovery::{Key as DraftKey, Offer, SourceState, Status};
use crate::protection::Secret;

#[derive(Default)]
pub(super) struct Recovery {
    offers: Vec<Offer>,
    pub showing: bool,
    pub opening: Option<DraftKey>,
    confirm: Option<DraftKey>,
    password: Option<Password>,
    failures: HashMap<TabId, String>,
}

struct Password {
    key: DraftKey,
    secret: Secret,
    retry: bool,
    focus: bool,
}

impl Recovery {
    pub fn list(&mut self, offers: Vec<Offer>) {
        self.dismiss();
        self.offers = offers;
        self.showing = true;
    }

    pub fn password(&mut self, key: DraftKey, retry: bool) {
        self.password = Some(Password {
            key,
            secret: Secret::default(),
            retry,
            focus: true,
        });
        self.opening = None;
        self.showing = true;
    }

    pub fn dismiss(&mut self) {
        self.showing = false;
        self.password = None;
        self.confirm = None;
        self.opening = None;
    }

    pub(super) fn sync_warning(&mut self, id: TabId, status: &Status) {
        if let Status::Failed(e) | Status::CleanupFailed(e) = status {
            self.failures.insert(id, e.clone());
        } else {
            self.failures.remove(&id);
        }
    }

    pub fn warning(&self, id: TabId) -> Option<&str> {
        self.failures.get(&id).map(String::as_str)
    }
}

impl Reader {
    pub(super) fn recovered_tab(&mut self, closed: Option<TabId>) {
        if let Some(id) = closed {
            self.recovery.failures.remove(&id);
        }
        if let Some(key) = self.recovery.opening.take() {
            self.recovery.offers.retain(|o| o.key != key);
            self.recovery.dismiss();
            self.status = "已開啟復原副本 · 請另存新檔".into();
        }
    }

    pub(super) fn checkpointed(&mut self, id: TabId, status: Status) {
        self.recovery.sync_warning(id, &status);
        if Some(id) == self.active_tab
            && let Some(info) = self.info.as_mut()
        {
            info.backup = status;
        }
    }

    pub(super) fn recovery_button(&mut self, ui: &mut Ui, menu: bool) {
        let count = self.recovery.offers.len();
        let label = if count == 0 {
            String::from("復原文件")
        } else {
            format!("復原文件 ({count})")
        };
        if ui
            .add_enabled(!self.busy, button(&label))
            .on_hover_text("查看上次意外關閉時留下的本機副本")
            .clicked()
        {
            if menu {
                ui.close();
            }
            self.request(Request::ListDrafts);
        }
    }

    pub(super) fn backup_status(&self, ui: &mut Ui, colors: Palette) {
        let Some(info) = &self.info else {
            return;
        };
        let (text, color, help) = match &info.backup {
            Status::None if !info.dirty => return,
            Status::None | Status::Pending => {
                ("未儲存 · 等待暫存", colors.accent, "修改尚未寫入復原副本")
            }
            Status::Saved => (
                "已暫存 · 未儲存",
                colors.accent,
                "已建立本機復原副本。按 Ctrl+S 儲存 PDF。",
            ),
            Status::Failed(error) => ("暫存失敗 · 請儲存", colors.error, error.as_str()),
            Status::CleanupFailed(error) => ("無法清除暫存", colors.error, error.as_str()),
        };
        ui.label(RichText::new(text).color(color))
            .on_hover_text(help);
        ui.separator();
    }

    pub(super) fn recovery_dialog(&mut self, ctx: &Context) {
        let colors = Palette::current(ctx);
        let state = &mut self.recovery;
        let mut discard = None;
        let mut recover = None;
        let mut later = false;
        let mut back = false;
        let mut password_submit = false;
        let modal = Modal::new(Id::new("recover_documents")).show(ctx, |ui| {
            ui.set_width(526.0_f32.min(ctx.content_rect().width() - 62.));
            ui.add_enabled_ui(!self.busy, |ui| {
                if let Some(prompt) = &mut state.password {
                    ui.heading("復原受保護的 PDF");
                    if let Some(item) = state.offers.iter().find(|o| o.key == prompt.key) {
                        ui.add(Label::new(&item.name).truncate());
                    }
                    ui.label("請輸入原本的 PDF 密碼。RDF 不會儲存密碼。");
                    let password = ui.add(
                        TextEdit::singleline(&mut *prompt.secret)
                            .password(true)
                            .hint_text("文件密碼")
                            .desired_width(f32::INFINITY),
                    );
                    if std::mem::take(&mut prompt.focus) {
                        password.request_focus();
                    }
                    if prompt.retry {
                        ui.colored_label(colors.error, "密碼不正確，請再試一次。");
                    }
                    ui.add_space(8.);
                    let valid = !prompt.secret.is_empty();
                    ui.horizontal(|ui| {
                        back = ui.button("返回").clicked();
                        password_submit =
                            ui.add_enabled(valid, primary("復原副本", colors)).clicked()
                                || valid
                                    && password.lost_focus()
                                    && ui.input(|input| input.key_pressed(Key::Enter));
                    });
                    return;
                }
                if let Some(key) = &state.confirm
                    && let Some(item) = state.offers.iter().find(|o| o.key == *key)
                {
                    ui.heading("捨棄這份復原副本？");
                    ui.add(Label::new(&item.name).truncate());
                    ui.label("這會永久刪除暫存的變更，原始 PDF 仍會保留。");
                    ui.add_space(10.);
                    ui.horizontal(|ui| {
                        back = ui.button("取消").clicked();
                        if ui
                            .button(RichText::new("捨棄副本").color(colors.error))
                            .clicked()
                        {
                            discard = Some(key.clone());
                        }
                    });
                    return;
                }
                ui.heading("復原未儲存的文件");
                if state.offers.is_empty() {
                    ui.add_space(8.);
                    ui.label("目前沒有等待復原的文件。");
                } else {
                    ui.label("選擇要繼續編輯的副本。復原後需要另存新檔，原檔會保留。");
                    ui.add_space(10.);
                    ScrollArea::vertical()
                        .max_height((ctx.content_rect().height() - 230.).clamp(100., 405.))
                        .show(ui, |ui| {
                            for item in &state.offers {
                                let (open, delete) = offer_row(ui, item, colors);
                                if open {
                                    recover = Some((item.key.clone(), None));
                                }
                                if delete {
                                    state.confirm = Some(item.key.clone());
                                }
                            }
                        });
                }
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    if state.offers.is_empty() {
                        later = ui.button("關閉").clicked();
                    } else {
                        later = ui.button("稍後處理").clicked();
                        ui.label(
                            RichText::new("稍後可從「檔案」選單開啟「復原文件」。")
                                .small()
                                .color(colors.muted),
                        );
                    }
                });
            });
            if self.busy {
                ui.spinner();
            } else if let Some(error) = &self.error {
                ui.add(Label::new(RichText::new(error).color(colors.error)).wrap());
            }
        });
        if self.busy {
            return;
        }
        if back || modal.should_close() && (state.password.is_some() || state.confirm.is_some()) {
            state.password = None;
            state.confirm = None;
            self.error = None;
            return;
        }
        if later || modal.should_close() {
            state.dismiss();
            self.error = None;
            return;
        }
        if password_submit && let Some(prompt) = state.password.take() {
            recover = Some((prompt.key, Some(prompt.secret)));
        }
        if let Some(key) = discard {
            state.confirm = None;
            self.request(Request::DiscardDraft(key));
        } else if let Some((key, secret)) = recover {
            state.opening = Some(key.clone());
            self.request(Request::Recover(key, secret));
        }
    }
}

fn offer_row(ui: &mut Ui, item: &Offer, colors: Palette) -> (bool, bool) {
    let mut open = false;
    let mut discard = false;
    ui.push_id(&item.key, |ui| {
        ui.separator();
        ui.add_space(5.);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - 172.).max(130.));
                let label = ui.add(Label::new(RichText::new(&item.name).strong()).truncate());
                if let Some(path) = &item.source {
                    label.on_hover_text(path.display().to_string());
                }
                let age = item.modified.elapsed().unwrap_or_default().as_secs() / 60;
                let age = match age {
                    0 => "剛剛".into(),
                    1..=59 => format!("{age} 分鐘前"),
                    60..=1439 => format!("{} 小時前", age / 60),
                    _ => format!("{} 天前", age / 1440),
                };
                let kb = item.bytes.div_ceil(1024);
                let protection = if item.protected {
                    " · 密碼保護"
                } else {
                    ""
                };
                ui.label(
                    RichText::new(format!("{age} · {kb} KB{protection}"))
                        .small()
                        .color(colors.muted),
                );
                let note = match item.state {
                    SourceState::Missing => Some("找不到原檔，仍可復原副本"),
                    SourceState::Changed => Some("原檔有變更，請核對兩個版本"),
                    SourceState::Unknown => Some("無法確認原檔狀態"),
                    _ => None,
                };
                if let Some(note) = note {
                    ui.label(RichText::new(note).color(colors.accent));
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                open = ui.add(primary("復原副本", colors)).clicked();
                discard = ui.button("捨棄").clicked();
            });
        });
        ui.add_space(6.);
    });
    (open, discard)
}
