use super::*;
use crate::job::Job;
use crate::pdf::privacy::{
    Choices, History as FileHistory, Reply, Review as Inspection, Stats, Task,
};

pub(super) enum Dialog {
    Review {
        inspection: Box<Inspection>,
        choices: Choices,
    },
    Saved {
        path: PathBuf,
        before: Box<Stats>,
        after: Box<Stats>,
    },
}

impl Reader {
    pub(super) fn privacy_button(&mut self, ui: &mut Ui) {
        let enabled = self.info.is_some()
            && !self.busy
            && self.redactions.is_none()
            && pdf::organizer_io::permitted(self.access());
        if ui
            .add_enabled(enabled, button("檢查隱私…"))
            .on_disabled_hover_text("需要可編輯及複製、沒有保護或簽署的 PDF")
            .on_hover_text("檢查中繼資料、附件、圖層與舊版本，另存清理副本")
            .clicked()
        {
            ui.close();
            let job = Job::default();
            if self.request(Request::Privacy(Task::Inspect(job.clone()))) {
                self.tools.job = Some((job, "檢查文件隱私", 1, self.info.as_ref().unwrap().pages));
            }
        }
    }

    pub(super) fn privacy_reply(&mut self, reply: Reply) {
        self.busy = false;
        self.tools.job = None;
        self.tools.privacy = Some(match reply {
            Reply::Inspected(inspection) => Dialog::Review {
                inspection,
                choices: Choices::default(),
            },
            Reply::Saved {
                path,
                before,
                after,
            } => {
                self.status = format!("已建立清理副本 · {}", file_name(&path));
                Dialog::Saved {
                    path,
                    before,
                    after,
                }
            }
        });
    }

    pub(super) fn privacy_dialog(&mut self, ctx: &Context) {
        let Some(mut dialog) = self.tools.privacy.take() else {
            return;
        };
        let mut dismiss = false;
        let mut open = false;
        let mut save = false;
        let dirty = self.info.as_ref().is_some_and(|i| i.dirty);
        let reviewing = matches!(dialog, Dialog::Review { .. });
        let modal = Modal::new(Id::new(("privacy_review", reviewing))).show(ctx, |ui| {
            let screen = ctx.content_rect();
            ui.set_width((screen.width() - 68.).clamp(270., 504.));
            if let Dialog::Review {
                inspection,
                choices,
            } = &mut dialog
            {
                ui.horizontal(|ui| {
                    ui.heading("檢查隱私");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let all = inspection.stats.available();
                        if all != Choices::default() {
                            let checked = *choices == all;
                            if ui
                                .button(if checked {
                                    "取消全選"
                                } else {
                                    "全選可移除項目"
                                })
                                .clicked()
                            {
                                *choices = if checked { Choices::default() } else { all };
                            }
                        } else if !inspection.stats.can_save(*choices) {
                            ui.weak("沒有可移除項目");
                        }
                    });
                });
                ui.label(if dirty {
                    "選擇從副本移除的項目。副本包含未儲存的編輯，原檔不會改變。"
                } else {
                    "選擇從副本移除的項目。原檔及目前分頁不會改變。"
                });
            } else if let Dialog::Saved { path, .. } = &dialog {
                ui.heading("已建立清理副本");
                ui.add(Label::new(file_name(path)).truncate())
                    .on_hover_text(path.display().to_string());
            }
            ui.separator();
            ScrollArea::vertical()
                .id_salt(("privacy_body", reviewing))
                .scroll_bar_visibility(if screen.height() < 590. {
                    scroll_area::ScrollBarVisibility::AlwaysVisible
                } else {
                    scroll_area::ScrollBarVisibility::VisibleWhenNeeded
                })
                .max_height((screen.height() - 236.).clamp(90., 470.))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 8.;
                    match &mut dialog {
                        Dialog::Review {
                            inspection,
                            choices,
                        } => review_options(ui, inspection.stats, choices),
                        Dialog::Saved { before, after, .. } => report(ui, **before, **after),
                    }
                });
            ui.separator();
            ui.label(
                "清理範圍不包括正文、一般批註、表單值、圖片內嵌資料和 OCR 文字。分享前請另行檢查。",
            );
            if let Some(error) = &self.error {
                let alert = RichText::new(error).color(ui.visuals().error_fg_color);
                ui.add(Label::new(alert).truncate()).on_hover_text(error);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Dialog::Review {
                    inspection,
                    choices,
                } = &dialog
                {
                    save = ui
                        .add_enabled(
                            inspection.stats.can_save(*choices),
                            primary("另存清理副本…", Palette::current(ctx)),
                        )
                        .clicked();
                } else {
                    open = ui.add(primary("開啟副本", Palette::current(ctx))).clicked();
                }
                dismiss = ui.button(if reviewing { "取消" } else { "完成" }).clicked();
            });
        });
        if open && let Dialog::Saved { path, .. } = dialog {
            self.pending_open.push_front(path);
            ctx.request_repaint();
            return;
        }
        if dismiss || modal.should_close() {
            self.error = None;
            return;
        }
        if save {
            self.error = None;
            if let Some(path) = self.copy_path("清理副本")
                && let Dialog::Review {
                    inspection,
                    choices,
                } = dialog
            {
                let job = Job::default();
                let task = Task::Save {
                    review: inspection,
                    choices,
                    path,
                    job: job.clone(),
                };
                if self.request(Request::Privacy(task)) {
                    self.tools.job = Some((
                        job,
                        "清理並核對副本",
                        1,
                        self.info.as_ref().map_or(1, |i| i.pages),
                    ));
                }
                return;
            }
        }
        self.tools.privacy = Some(dialog);
    }
}

fn review_options(ui: &mut Ui, s: Stats, choices: &mut Choices) {
    let colors = Palette::current(ui.ctx());
    let idle = &mut ui.visuals_mut().widgets.inactive;
    idle.bg_stroke = Stroke::new(1_f32, colors.muted);
    idle.fg_stroke = Stroke::new(2_f32, colors.accent);
    let available = s.available();
    let presence = if s.properties { "有" } else { "無" };
    ui.add_enabled(
        available.properties,
        Checkbox::new(
            &mut choices.properties,
            format!("文件屬性及檔案識別碼 · {presence}"),
        ),
    );
    ui.add_enabled(
        available.metadata,
        Checkbox::new(
            &mut choices.metadata,
            format!("XMP 中繼資料 · {} 處", s.metadata),
        ),
    );
    if let Some(issue) = s.metadata_issue {
        ui.label(issue);
    }
    ui.add_enabled(
        available.attachments,
        Checkbox::new(
            &mut choices.attachments,
            format!(
                "附件 · {} 個，{} 個附件圖示",
                s.attachments, s.attachment_icons
            ),
        ),
    );
    if let Some(issue) = s.attachment_issue {
        ui.label(issue);
    } else if s.attachment_icons != 0 {
        ui.weak("同時移除附件圖示的彈出視窗及回覆。");
    }
    let layers = s.layers;
    let layer_label = if layers.unsupported.is_some() {
        format!("隱藏圖層 · 共 {} 層，無法完整判定", layers.total)
    } else {
        format!("隱藏圖層 · {} / {} 層", layers.hidden, layers.total)
    };
    ui.add_enabled(
        available.layers,
        Checkbox::new(&mut choices.layers, layer_label),
    );
    if let Some(issue) = layers.unsupported {
        ui.label(issue);
    } else if layers.hidden != 0 {
        ui.weak("移除預設隱藏的內容，並將可見圖層固定在頁面上。");
    }
    ui.separator();
    ui.strong("另存時一併清理");
    ui.label(match s.history {
        FileHistory::Previous => "原檔含有舊版本。副本只保留目前版本。",
        FileHistory::Single => "原檔未發現舊版本。",
        FileHistory::Unknown => "無法確認原檔版本歷史。副本將完整重寫。",
    });
    ui.label(format!(
        "未使用物件 · {} 個，其中 {} 個為資料串流",
        s.unreachable, s.streams
    ));
}

fn report(ui: &mut Ui, before: Stats, after: Stats) {
    ui.strong("已核對副本");
    ui.label(format!(
        "檔案已完整重寫，只有一個版本。已移除 {} 個未使用物件。",
        before.unreachable
    ));
    let mut removed = Vec::new();
    let mut remaining = Vec::new();
    for (label, had, has) in [
        ("文件屬性及識別碼", before.properties, after.properties),
        ("XMP 中繼資料", before.metadata != 0, after.metadata != 0),
        (
            "附件及相關圖示",
            before.has_attachments(),
            after.has_attachments(),
        ),
        (
            "隱藏圖層",
            before.layers.hidden != 0,
            after.layers.hidden != 0 || after.layers.unsupported.is_some(),
        ),
    ] {
        if has {
            remaining.push(label);
        } else if had {
            removed.push(label);
        }
    }
    if !removed.is_empty() {
        ui.label(format!("已移除 · {}", removed.join("、")));
    }
    ui.separator();
    ui.strong("尚留項目");
    if remaining.is_empty() {
        ui.label("在檢查範圍內未再發現上述項目。");
    } else {
        ui.label(remaining.join("、"));
    }
    if after.layers.total != 0 && after.layers.unsupported.is_none() {
        ui.label(format!(
            "保留 {} 個圖層，其中 {} 個預設隱藏。",
            after.layers.total, after.layers.hidden
        ));
    }
    if let Some(reason) = after.layers.unsupported {
        ui.label(reason);
    }
    if let Some(issue) = after.metadata_issue {
        ui.label(issue);
    }
    if let Some(reason) = after.attachment_issue {
        ui.label(reason);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::privacy::Layers;

    #[test]
    fn selecting_every_category_skips_unsupported_findings() {
        let mut s = Stats {
            properties: true,
            metadata: 2,
            attachments: 1,
            layers: Layers {
                total: 3,
                hidden: 1,
                unsupported: Some("complex"),
            },
            metadata_issue: Some("ambiguous"),
            ..Stats::default()
        };
        let available = s.available();
        assert_eq!(
            available,
            Choices {
                properties: true,
                attachments: true,
                ..Choices::default()
            }
        );
        assert!(s.can_save(available));
        s.metadata_issue = None;
        s.layers.unsupported = None;
        s.attachment_issue = Some("unknown");
        assert_eq!(
            s.available(),
            Choices {
                properties: true,
                metadata: true,
                layers: true,
                attachments: false
            }
        );
    }

    #[test]
    fn compact_review_and_report_keep_their_actions_in_view() {
        for theme in [Theme::Light, Theme::Dark] {
            let (mut reader, _requests) = crate::app::interaction_tests::reader();
            let ctx = Context::default();
            appearance::configure(&ctx);
            ctx.set_theme(theme);
            let stats = Stats {
                properties: true,
                metadata: 1,
                metadata_issue: None,
                attachments: 2,
                attachment_icons: 1,
                attachment_issue: None,
                layers: Layers {
                    total: 2,
                    hidden: 1,
                    unsupported: Some("含有條件式圖層。此項會保留。"),
                },
                history: FileHistory::Previous,
                unreachable: 3,
                streams: 2,
            };
            reader.privacy_reply(Reply::Inspected(Box::new(Inspection::synthetic(stats))));
            assert!(reader.tools.modal());
            let draw = |reader: &mut Reader, events| {
                ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(620., 470.))),
                        events,
                        ..Default::default()
                    },
                    |ctx| reader.tools_dialogs(ctx),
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
            for button in [
                "另存清理副本…",
                "取消",
                "檢查隱私",
                "全選可移除項目",
                "清理範圍不包括正文、一般批註、表單值、圖片內嵌資料和 OCR 文字。分享前請另行檢查。",
            ] {
                assert!(visible(&top, button).is_some(), "clipped {button}");
            }
            let pos = visible(&top, "文件屬性及檔案識別碼 · 有").unwrap();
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
            assert!(
                matches!(&reader.tools.privacy,Some(Dialog::Review{choices,..}) if choices.properties && !choices.layers)
            );
            let mut bottom = false;
            for _ in 0..30 {
                let frame = draw(
                    &mut reader,
                    vec![
                        egui::Event::PointerMoved(pos2(310., 235.)),
                        egui::Event::MouseWheel {
                            unit: MouseWheelUnit::Point,
                            delta: vec2(0., -24.),
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
                if visible(&frame, "未使用物件 · 3 個，其中 2 個為資料串流").is_some()
                {
                    bottom = true;
                    break;
                }
            }
            assert!(bottom);
            reader.privacy_reply(Reply::Saved {
                path: PathBuf::from("Synthetic-清理副本.pdf"),
                before: Box::new(stats),
                after: Box::new(Stats {
                    properties: false,
                    ..stats
                }),
            });
            draw(&mut reader, vec![]);
            let result = draw(&mut reader, vec![]);
            for label in ["已建立清理副本", "尚留項目", "完成", "開啟副本"] {
                assert!(visible(&result, label).is_some(), "clipped {label}");
            }
            draw(
                &mut reader,
                vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
            );
            assert!(!reader.tools.modal());
        }
    }
}
