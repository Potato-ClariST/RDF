//! Downsample only eligible images. The worker owns PDF access and hands
//! back one immutable candidate that the user can either save or discard.
use super::*;
use crate::job::{Cancelled, Job};
use crate::pdf::optimize::{self as operation, Options, Preview, Reply, Task};

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Dialog {
    options: Options,
    running: Option<(Job, bool)>,
    preview: Option<Box<Preview>>,
    selected: usize,
    textures: Option<(usize, TextureHandle, TextureHandle)>,
    message: Option<String>,
    saved: Option<(PathBuf, usize, usize)>,
}

enum Action {
    Idle,
    Update,
    Save,
    Close,
}

impl Reader {
    pub(super) fn optimization_tool(&mut self, ui: &mut Ui) {
        let enabled = self.info.is_some()
            && !self.busy
            && self.redactions.is_none()
            && operation::permitted(self.access());
        if ui
            .add_enabled(enabled, button("最佳化圖片…"))
            .on_hover_text("預覽降低圖片解析度後的大小與畫質，另存為新 PDF")
            .on_disabled_hover_text("僅支援未簽署、未加密且允許複製及編輯的 PDF")
            .clicked()
        {
            let mut dialog = Box::<Dialog>::default();
            self.start_optimization(&mut dialog, false);
            self.tools.optimize = Some(dialog);
            ui.close();
        }
    }

    fn start_optimization(&mut self, dialog: &mut Dialog, save: bool) {
        if dialog.running.is_some() {
            return;
        }
        let job = Job::default();
        dialog.message = None;
        let task = if save {
            let Some(candidate) = dialog.current().and_then(|p| p.candidate.clone()) else {
                return;
            };
            let Some(path) = self.copy_path("最佳化") else {
                dialog.message = self.error.take();
                return;
            };
            Task::Save {
                candidate,
                path,
                job: job.clone(),
            }
        } else {
            dialog.preview = None;
            dialog.textures = None;
            dialog.selected = 0;
            Task::Preview {
                options: dialog.options,
                page: self.page,
                job: job.clone(),
            }
        };
        if self.request(Request::Optimize(task)) {
            dialog.running = Some((job, save));
        } else {
            dialog.message = self.error.take();
        }
    }

    pub(super) fn optimization_reply(&mut self, result: anyhow::Result<Reply>) {
        self.busy = false;
        let Some(dialog) = self.tools.optimize.as_mut() else {
            return;
        };
        let cancelled = dialog
            .running
            .take()
            .is_some_and(|(job, _)| job.cancelled());
        match result {
            Ok(Reply::Saved(path)) => {
                self.status = format!("已另存最佳化副本 · {}", file_name(&path));
                let (before, after) = dialog
                    .preview
                    .as_deref()
                    .map_or((0, 0), |p| (p.before, p.after));
                **dialog = Dialog {
                    saved: Some((path, before, after)),
                    ..Default::default()
                };
            }
            Ok(Reply::Preview(preview)) if !cancelled => dialog.preview = Some(preview),
            Err(e) if !e.is::<Cancelled>() => dialog.message = Some(format!("{e:#}")),
            _ => {
                self.tools.optimize = None;
                self.status = "已取消最佳化，文件維持不變".into();
            }
        }
    }

    pub(super) fn optimization_dialog(&mut self, ctx: &Context) {
        let Some(mut dialog) = self.tools.optimize.take() else {
            return;
        };
        if let Some((path, before, after)) = &dialog.saved {
            let mut open = false;
            let mut done = false;
            let modal = Modal::new(Id::new("optimization_saved")).show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 68.).clamp(300., 410.));
                ui.heading("已建立最佳化副本");
                ui.add(Label::new(file_name(path)).truncate())
                    .on_hover_text(path.display().to_string());
                if *before > *after {
                    ui.label(format!(
                        "{}  →  {}    ·    減少 {:.1}%",
                        size(*before),
                        size(*after),
                        100. * (*before - *after) as f64 / *before as f64
                    ));
                }
                ui.weak("原檔及目前分頁保持不變。可開啟副本檢查圖片細節。");
                ui.separator();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    open = ui.add(primary("開啟副本", Palette::current(ctx))).clicked();
                    done = ui.button("完成").clicked();
                });
            });
            if open {
                self.pending_open.push_front(path.to_owned());
                ctx.request_repaint();
            } else if !done && !modal.should_close() {
                self.tools.optimize = Some(dialog);
            }
            return;
        }
        let modal = Modal::new(Id::new("optimize-images")).show(ctx, |ui| {
            let colors = Palette::current(ctx);
            ui.set_width(if dialog.running.is_some() {
                360.
            } else {
                (ctx.content_rect().width() - 62.).clamp(340., 690.)
            });
            ui.spacing_mut().item_spacing.y = 6.;
            ui.horizontal(|ui| {
                ui.heading("最佳化圖片");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.colored_label(
                        colors.muted,
                        if self.info.as_ref().is_some_and(|info| info.dirty) {
                            "副本包含未儲存的編輯 · 原檔不變"
                        } else {
                            "另存新檔 · 保留原始文件"
                        },
                    );
                });
            });
            if let Some((job, saving)) = &dialog.running {
                return progress(ui, job, *saving, self.count());
            }
            dialog.controls(ui, colors);
            dialog.details(ui, colors);
            dialog.footer(ui, colors)
        });
        match if modal.should_close() {
            Action::Close
        } else {
            modal.inner
        } {
            Action::Close => {
                if let Some((job, _)) = &dialog.running {
                    job.cancel();
                } else {
                    return;
                }
            }
            Action::Update => self.start_optimization(&mut dialog, false),
            Action::Save => self.start_optimization(&mut dialog, true),
            Action::Idle => {}
        }
        self.tools.optimize = Some(dialog);
    }
}

fn progress(ui: &mut Ui, job: &Job, saving: bool, pages: i32) -> Action {
    ui.ctx().request_repaint_after(Duration::from_millis(120));
    let count = pages.max(1);
    let n = (job.page() - 1).clamp(0, count * 3 - 1);
    let status = if saving {
        "正在另存副本".to_owned()
    } else {
        let phase = ["分析圖片", "調整解析度", "驗證副本"][(n / count) as usize];
        format!("{phase} · 第 {} / {count} 頁", n % count + 1)
    };
    if !saving {
        ui.add(ProgressBar::new(n as f32 / (3 * count) as f32).animate(true));
    }
    let mut action = Action::Idle;
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(status);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if job.cancelled() {
                ui.label("正在取消…");
            } else if ui.button("取消").clicked() {
                action = Action::Close;
            }
        });
    });
    action
}

impl Dialog {
    fn current(&self) -> Option<&Preview> {
        self.preview
            .as_deref()
            .filter(|p| p.options == self.options)
    }

    fn controls(&mut self, ui: &mut Ui, colors: Palette) {
        ui.horizontal_wrapped(|ui| {
            ui.label("目標解析度");
            let dpi = ComboBox::from_id_salt("target-dpi")
                .width(102.)
                .selected_text(format!("{} DPI", self.options.dpi))
                .height(272.)
                .show_ui(ui, |ui| {
                    for dpi in [72u16, 96, 120, 150, 200, 300, 600] {
                        ui.selectable_value(&mut self.options.dpi, dpi, format!("{dpi} DPI"));
                    }
                })
                .response
                .on_hover_text(
                    "只降低解析度高於目標的圖片。螢幕閱讀可選 96 或 150 DPI，列印可選 300 DPI。",
                );
            ui.ctx().accesskit_node_builder(dpi.id, |node| {
                node.set_label(format!("目標解析度 · {} DPI", self.options.dpi))
            });
            ui.separator();
            let label = ui.label("JPEG 品質");
            ui.add(Slider::new(
                &mut self.options.quality,
                operation::MIN_QUALITY..=operation::MAX_QUALITY,
            ))
            .labelled_by(label.id)
            .on_hover_text("較低品質通常可減少檔案大小，細節亦會流失。");
            ui.colored_label(colors.muted, "／ 95");
        });
    }

    fn details(&mut self, ui: &mut Ui, colors: Palette) {
        let Some(p) = self.preview.as_deref() else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("目前文件  {}", size(p.before)))
                .on_hover_text(format!("{} 位元組", p.before));
            ui.colored_label(colors.muted, "→");
            ui.strong(format!("預計副本  {}", size(p.after)))
                .on_hover_text(format!("{} 位元組", p.after));
            if p.after < p.before {
                let percent = (p.before - p.after) as f64 * 100. / p.before as f64;
                let label = if percent < 0.1 {
                    "減少不足 0.1%".into()
                } else {
                    format!("減少 {percent:.1}%")
                };
                ui.colored_label(colors.accent, label);
            }
        });
        if p.candidate.is_none() {
            ui.colored_label(
                colors.muted,
                if p.changed == 0 && p.skipped.total() == 0 {
                    "找不到可供最佳化的獨立圖片，文字和向量圖形會保留原樣。"
                } else if p.changed == 0 && p.skipped.small + p.skipped.larger == 0 {
                    "所有圖片均須保留原樣，請查看下方略過原因。"
                } else if p.changed == 0 {
                    "沒有可縮小的圖片，請嘗試較低的解析度或品質。"
                } else {
                    "副本沒有變小，已保留原檔，不會建立副本。"
                },
            );
        }
        if let Some(sample) = &p.sample {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("第 {} 頁 · 局部比較", sample.page + 1));
                // The worker ranks areas by visible difference. Keep the buttons
                // in a stable order as resolution and quality change.
                for label in ["中央", "左上", "右上", "左下", "右下"] {
                    if let Some(i) = sample.parts.iter().position(|part| part.name == label) {
                        ui.selectable_value(&mut self.selected, i, label);
                    }
                }
            });
            let part = &sample.parts[self.selected];
            if self
                .textures
                .as_ref()
                .is_none_or(|(i, _, _)| *i != self.selected)
            {
                let texture = |name: &str, image: &ColorImage| {
                    ui.ctx()
                        .load_texture(name, image.clone(), TextureOptions::LINEAR)
                };
                self.textures = Some((
                    self.selected,
                    texture("optimize-original", &part.before),
                    texture("optimize-preview", &part.after),
                ));
            }
            if let Some((_, a, b)) = &self.textures {
                let height = (ui.ctx().content_rect().height() - 316.).clamp(76., 190.);
                ui.columns(2, |cols| {
                    for (column, (title, tex, [w, h])) in cols
                        .iter_mut()
                        .zip([("原圖", a, sample.original), ("最佳化", b, sample.reduced)])
                    {
                        column.vertical_centered(|ui| {
                            let size = tex.size_vec2();
                            let scale = (ui.available_width() / size.x).min(height / size.y);
                            ui.image((tex.id(), size * scale));
                            ui.label(format!("{title} · {w} × {h} px"));
                        });
                    }
                });
            }
        }
        let s = &p.skipped;
        let mut reasons = vec![];
        for (label, count) in [
            ("共用", s.shared),
            ("遮罩", s.masks),
            ("已達目標", s.small),
            ("未變小", s.larger),
            ("不支援", s.unsupported),
        ] {
            if count > 0 {
                reasons.push(format!("{label} {count}"));
            }
        }
        let mut text = format!("縮小 {} 張  ·  略過 {} 張", p.changed, s.total());
        if !reasons.is_empty() {
            text.push_str(&format!("（{}）", reasons.join("、")));
        }
        ui.add(Label::new(RichText::new(&text).color(colors.muted)).truncate())
            .on_hover_text(text);
    }

    fn footer(&self, ui: &mut Ui, colors: Palette) -> Action {
        if let Some(error) = &self.message {
            ui.add(Label::new(RichText::new(error).color(colors.error)).truncate())
                .on_hover_text(error);
        }
        ui.separator();
        let mut action = Action::Idle;
        ui.horizontal(|ui| {
            if ui.button("關閉").clicked() {
                action = Action::Close;
            }
            let fresh = self.current();
            if self.preview.is_some() && fresh.is_none() {
                ui.colored_label(colors.accent, "設定已變更，請更新預覽");
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        fresh.is_some_and(|p| p.candidate.is_some()),
                        primary("另存副本…", colors),
                    )
                    .clicked()
                {
                    action = Action::Save;
                }
                if ui
                    .add_enabled(fresh.is_none(), button("更新預覽"))
                    .clicked()
                {
                    action = Action::Update;
                }
            });
        });
        action
    }
}

fn size(n: usize) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KiB", n as f64 / 1024.)
    } else {
        format!("{:.2} MiB", n as f64 / 1048576.)
    }
}
