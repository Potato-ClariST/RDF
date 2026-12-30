//! Preview references the exact bytes the worker will save. Changing the
//! selection invalidates the preview immediately.
use super::*;
use crate::job::{Cancelled, Job};
use crate::pdf::office_export::{
    self as operation, Content, Format, Kind, Options, Page, Preview, Reply, Task,
};

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Dialog {
    format: Format,
    ranges: String,
    preview: Option<Box<Preview>>,
    selected: usize,
    thumbnail: Option<(usize, TextureHandle)>,
    message: Option<String>,
    saved: Option<(PathBuf, usize, usize)>,
    running: Option<(Job, usize)>,
}

enum Action {
    Idle,
    Preview(Options),
    Save,
    NewFormat(Format),
    Close,
}

impl Reader {
    pub(super) fn office_export_tool(&mut self, ui: &mut Ui) {
        let enabled = self.info.is_some()
            && !self.busy
            && self.redactions.is_none()
            && operation::permitted(self.access());
        if ui
            .add_enabled(enabled, button("匯出至 Office…"))
            .on_hover_text("匯出 Word、Excel 或 PowerPoint 副本")
            .on_disabled_hover_text("請開啟未簽署、未受保護且允許複製的 PDF")
            .clicked()
        {
            self.tools.office_export = Some(Box::default());
            ui.close();
        }
    }

    fn office_path(&self, format: Format) -> Option<PathBuf> {
        let name = self
            .info
            .as_ref()?
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .unwrap_or("RDF");
        let extension = format.extension();
        let mut path = Self::copy_dialog(self.info.as_ref()?.path.as_deref())
            .add_filter(format.name(), &[extension])
            .set_file_name(format!("{name}.{extension}"))
            .save_file()?;
        if path.extension().is_none() {
            path.set_extension(extension);
        }
        Some(path)
    }

    pub(super) fn office_export_dialog(&mut self, ctx: &Context) {
        let Some(mut dialog) = self.tools.office_export.take() else {
            return;
        };
        let modal = Modal::new(Id::new("office-export")).show(ctx, |ui| {
            let colors = Palette::current(ctx);
            ui.set_width((ctx.content_rect().width() - 64.).clamp(340., 660.));
            ui.spacing_mut().item_spacing.y = 6.;
            if let Some((path, pages, bytes)) = &dialog.saved {
                ui.set_width((ctx.content_rect().width() - 64.).clamp(340., 454.));
                ui.heading(format!("已匯出 {} 副本", dialog.format.name()));
                ui.add(Label::new(file_name(path)).truncate())
                    .on_hover_text(path.display().to_string());
                ui.label(format!(
                    "{pages} 頁 · {:.1} KiB · 原始 PDF 保持不變",
                    *bytes as f64 / 1024.
                ));
                ui.separator();
                let mut next = Action::Idle;
                ui.horizontal_wrapped(|ui| {
                    ui.label("使用相同頁碼匯出");
                    for format in [Format::Word, Format::Excel, Format::PowerPoint] {
                        if format != dialog.format && ui.button(format.name()).clicked() {
                            next = Action::NewFormat(format);
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(primary("完成", colors)).clicked() {
                            next = Action::Close;
                        }
                    });
                });
                return next;
            }
            ui.horizontal(|ui| {
                ui.heading("匯出至 Office");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.colored_label(colors.muted, "本機轉換 · 保留原始 PDF");
                });
            });
            if let Some((job, total)) = &dialog.running {
                return progress(ui, job, *total);
            }
            dialog.controls(ui, colors, self.count(), self.page)
        });
        let job = Job::default();
        let action = if modal.should_close() {
            Action::Close
        } else {
            modal.inner
        };
        let task = match action {
            Action::Idle => None,
            Action::NewFormat(format) => {
                dialog.reset();
                dialog.format = format;
                None
            }
            Action::Close => {
                if let Some((running, _)) = &dialog.running {
                    running.cancel();
                } else {
                    return;
                }
                None
            }
            Action::Preview(options) => {
                dialog.reset();
                let count = options.pages.len();
                Some((
                    Task::Preview {
                        options,
                        job: job.clone(),
                    },
                    count,
                ))
            }
            Action::Save => {
                if let Some(preview) = dialog.preview.as_ref()
                    && Some(&preview.options) == dialog.options(self.count()).as_ref().ok()
                    && let Some(path) = self.office_path(preview.options.format)
                {
                    Some((
                        Task::Save {
                            candidate: preview.candidate.clone(),
                            path,
                            job: job.clone(),
                        },
                        0,
                    ))
                } else {
                    None
                }
            }
        };
        if let Some((task, total)) = task {
            dialog.message = None;
            if self.request(Request::OfficeExport(task)) {
                dialog.running = Some((job, total));
            } else {
                dialog.message = self.error.take();
            }
        }
        self.tools.office_export = Some(dialog);
    }

    pub(super) fn office_export_reply(&mut self, result: anyhow::Result<Reply>) {
        self.busy = false;
        let Some(dialog) = self.tools.office_export.as_mut() else {
            return;
        };
        let cancelled = dialog
            .running
            .take()
            .is_some_and(|(job, _)| job.cancelled());
        match result {
            Ok(Reply::Saved(path)) => {
                self.status = format!("已另存 Office 副本 · {}", file_name(&path));
                if let Some(preview) = dialog.preview.take() {
                    dialog.saved = Some((path, preview.pages.len(), preview.bytes()));
                    dialog.thumbnail = None;
                } else {
                    self.tools.office_export = None;
                }
            }
            Ok(Reply::Preview(preview)) if !cancelled => dialog.preview = Some(preview),
            Err(error) if !error.is::<Cancelled>() => dialog.message = Some(format!("{error:#}")),
            _ => {
                self.tools.office_export = None;
                self.status = "已取消 Office 匯出，文件未變更".into();
            }
        }
    }
}

fn progress(ui: &mut Ui, job: &Job, total: usize) -> Action {
    ui.ctx().request_repaint_after(Duration::from_millis(120));
    let step = job.page().max(1) as usize;
    let label = if job.cancelled() {
        "正在取消…".into()
    } else if total == 0 {
        "正在另存副本…".into()
    } else if step <= total {
        format!("讀取頁面 · {step} / {total}")
    } else {
        format!("建立 Office 檔案 · {} / {total}", step - total)
    };
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(label);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add_enabled(!job.cancelled(), button("取消匯出"))
                .clicked()
            {
                Action::Close
            } else {
                Action::Idle
            }
        })
        .inner
    })
    .inner
}

impl Dialog {
    fn reset(&mut self) {
        self.saved = None;
        self.preview = None;
        self.message = None;
        self.selected = 0;
        self.thumbnail = None;
    }

    fn options(&self, count: i32) -> Result<Options, String> {
        let ranges = organize_sources::parse_ranges(&self.ranges, count.max(0) as usize)?;
        let pages = ranges
            .into_iter()
            .flatten()
            .take(operation::MAX_PAGES + 1)
            .map(|p| p as i32)
            .collect::<Vec<_>>();
        if !(1..=operation::MAX_PAGES).contains(&pages.len()) {
            return Err(format!(
                "每次可匯出 1 至 {} 頁，請縮小頁碼範圍。",
                operation::MAX_PAGES
            ));
        }
        Ok(Options {
            format: self.format,
            pages,
        })
    }

    fn controls(&mut self, ui: &mut Ui, colors: Palette, count: i32, page: i32) -> Action {
        ui.horizontal(|ui| {
            ui.label("格式");
            for format in [Format::Word, Format::Excel, Format::PowerPoint] {
                if ui
                    .selectable_value(&mut self.format, format, format.name())
                    .changed()
                {
                    self.reset();
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.colored_label(colors.accent, format!(".{}", self.format.extension()));
            });
        });
        ui.colored_label(colors.muted, self.format.explanation());
        ui.horizontal(|ui| {
            let label = ui.label("頁碼");
            let entry = TextEdit::singleline(&mut self.ranges)
                .desired_width((ui.available_width() - 190.).clamp(100., 290.))
                .char_limit(1024)
                .hint_text(format!("全部 {count} 頁，例 1-3, 5"));
            let entry = ui.add(entry).labelled_by(label.id);
            if entry.changed() {
                self.reset();
            } else if !entry.has_focus()
                && let Some(p) = &self.preview
            {
                if ui.input(|i| i.key_pressed(Key::ArrowLeft)) {
                    self.selected = self.selected.saturating_sub(1);
                }
                if ui.input(|i| i.key_pressed(Key::ArrowRight)) {
                    self.selected = (self.selected + 1).min(p.pages.len().saturating_sub(1));
                }
            }
            if ui.button("目前頁面").clicked() {
                self.ranges = (page + 1).to_string();
                self.reset();
            }
            if ui.button("全部").clicked() {
                self.ranges.clear();
                self.reset();
            }
        });
        let options = self.options(count);
        let ready = self
            .preview
            .as_ref()
            .is_some_and(|p| options.as_ref().ok() == Some(&p.options));
        if ready {
            self.details(ui, colors);
        } else if let Err(message) = &options {
            ui.colored_label(colors.error, message);
        } else {
            ui.separator();
            ui.label("先預覽可編輯內容，再另存副本。");
            ui.colored_label(
                colors.muted,
                "掃描頁、批註與複雜圖層會保留為影像。轉換不會執行 OCR。",
            );
        }
        if let Some(text) = &self.message {
            ui.add(Label::new(RichText::new(text).color(colors.error)).truncate())
                .on_hover_text(text);
        }
        ui.separator();
        ui.horizontal(|ui| {
            let close = ui.button("取消").clicked();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if close {
                    return Action::Close;
                }
                if ready {
                    if ui.add(primary("另存副本…", colors)).clicked() {
                        return Action::Save;
                    }
                } else if ui
                    .add_enabled(options.is_ok(), primary("建立預覽", colors))
                    .clicked()
                    && let Ok(options) = options
                {
                    return Action::Preview(options);
                }
                Action::Idle
            })
            .inner
        })
        .inner
    }

    fn details(&mut self, ui: &mut Ui, colors: Palette) {
        let Some(preview) = &self.preview else {
            return;
        };
        let count = preview.pages.len();
        let images = preview
            .pages
            .iter()
            .filter(|p| matches!(p.kind, Kind::Scan | Kind::Flattened))
            .count();
        ui.horizontal(|ui| {
            ui.strong(format!(
                "預覽 · {count} 頁 · {:.1} KiB",
                preview.bytes() as f64 / 1024.
            ));
            if images > 0 {
                ui.colored_label(colors.muted, format!("其中 {images} 頁為整頁影像"));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(self.selected + 1 < count, button("下一頁"))
                    .clicked()
                {
                    self.selected += 1;
                }
                if ui
                    .add_enabled(self.selected > 0, button("上一頁"))
                    .clicked()
                {
                    self.selected -= 1;
                }
            });
        });
        let page = &preview.pages[self.selected];
        let [paragraphs, cells, photos] = page.counts();
        let caption = format!(
            "原第 {} 頁 · {paragraphs} 個文字段落 · {cells} 個表格儲存格 · {photos} 張圖片",
            page.source + 1
        );
        let height = (ui.ctx().content_rect().height() - 344.).clamp(72., 195.);
        Frame::new()
            .fill(colors.sidebar)
            .inner_margin(10.)
            .corner_radius(6.)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.strong(caption);
                ui.horizontal_top(|ui| {
                    // Keep page navigation and Save at the same coordinates
                    // when moving between text, images and empty pages.
                    ui.set_min_height(height);
                    if let Some(image) = page.pictures().next().map(|p| &p.thumbnail) {
                        if self
                            .thumbnail
                            .as_ref()
                            .is_none_or(|(i, _)| *i != self.selected)
                        {
                            self.thumbnail = Some((
                                self.selected,
                                ui.ctx().load_texture(
                                    "office-preview",
                                    image.clone(),
                                    TextureOptions::LINEAR,
                                ),
                            ));
                        }
                        let texture = &self.thumbnail.as_ref().unwrap().1;
                        let scale = (vec2(166., height) / texture.size_vec2()).min_elem();
                        ui.image((texture.id(), texture.size_vec2() * scale))
                            .on_hover_text("首張圖片預覽");
                    }
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        let note =
                            if matches!(page.kind, Kind::Empty) && self.format == Format::Excel {
                                "空白工作表，Excel 列印時可能略過。".into()
                            } else {
                                description(page)
                            };
                        ui.colored_label(colors.muted, note);
                        ScrollArea::vertical()
                            .id_salt(("office-content", self.selected))
                            .max_height((height - 32.).max(28.))
                            .show(ui, |ui| excerpt(ui, page));
                    });
                });
            });
    }
}

fn description(page: &Page) -> String {
    match page.kind {
        Kind::Empty => "空白頁".into(),
        Kind::Scan => "掃描或純圖片頁，已保留影像，未執行 OCR。".into(),
        Kind::Flattened if page.annotated => {
            "包含批註或表單，保留整頁影像，互動功能不會轉移。".into()
        }
        Kind::Flattened => "複雜圖層或裁切已保留為整頁影像。".into(),
        Kind::Editable => {
            let mut message = String::from("內容摘要");
            if page.upright {
                message.push_str(" · 已校正方向");
            }
            if page.simplified {
                message.push_str(" · 已簡化圖形");
            }
            message
        }
    }
}

fn excerpt(ui: &mut Ui, page: &Page) {
    let mut shown = 0;
    for block in &page.blocks {
        if shown >= 15 {
            ui.weak("…");
            break;
        }
        match &block.content {
            Content::Paragraph(t) => {
                let value = t.value.chars().take(180).collect::<String>();
                ui.add(Label::new(value).truncate());
                shown += 1;
            }
            Content::Table(t) => {
                for row in t.rows.iter().take(15 - shown) {
                    let content = row
                        .iter()
                        .take(8)
                        .map(|cell| cell.value.chars().take(36).collect::<String>())
                        .collect::<Vec<_>>()
                        .join("    ");
                    ui.add(Label::new(content).truncate());
                    shown += 1;
                }
            }
            Content::Picture(_) => {}
        }
    }
}
