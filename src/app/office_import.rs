use super::*;
use crate::job::Job;
use crate::pdf::office_import::{Converted, Reply, Task};
use std::sync::Arc;

struct Preview {
    doc: Arc<Converted>,
    texture: TextureHandle,
    page: i32,
}

#[derive(Default)]
pub(super) struct Dialog {
    preview: Option<Preview>,
    pending: Option<(Job, &'static str)>,
    saved: Option<PathBuf>,
}

impl Reader {
    pub(super) fn office_import_button(&mut self, ui: &mut Ui) {
        if ui
            .add_enabled(
                !self.busy && self.redactions.is_none(),
                button("從 Office 建立 PDF…"),
            )
            .on_hover_text("從 DOCX、XLSX 或 PPTX 建立可搜尋的 PDF 副本")
            .clicked()
        {
            ui.close();
            self.choose_office();
        }
    }

    pub(super) fn choose_office(&mut self) {
        if !self.busy
            && self.redactions.is_none()
            && let Some(path) = rfd::FileDialog::new()
                .set_title("從 Office 建立 PDF")
                .add_filter("Office 文件", &["docx", "xlsx", "pptx"])
                .pick_file()
        {
            self.begin_office_import(path);
        }
    }

    pub(super) fn open_document_path(&mut self, path: PathBuf) {
        if pdf::office_import::supported(&path) {
            self.begin_office_import(path);
        } else {
            self.request(Request::Open(path));
        }
    }

    fn begin_office_import(&mut self, path: PathBuf) {
        let job = Job::default();
        if self.request(Request::OfficeImport(Task::Convert {
            path,
            job: job.clone(),
        })) {
            self.tools.office_import = Some(Dialog {
                pending: Some((job, "正在建立 PDF 預覽")),
                ..Default::default()
            });
        }
    }

    pub(super) fn office_import_reply(&mut self, ctx: &Context, reply: Reply) {
        self.busy = false;
        let mut dialog = Dialog::default();
        match reply {
            Reply::Preview { doc, page, image } => {
                let texture = ctx.load_texture("office_import", image, TextureOptions::LINEAR);
                dialog.preview = Some(Preview { doc, texture, page });
            }
            Reply::Saved(path) => {
                self.status = format!("已建立 PDF · {}", file_name(&path));
                dialog.saved = Some(path);
            }
        }
        self.tools.office_import = Some(dialog);
    }

    pub(super) fn office_import_stopped(&mut self) {
        if let Some(dialog) = &mut self.tools.office_import {
            dialog.pending = None;
            if dialog.preview.is_none() {
                self.tools.office_import = None;
            }
        }
    }

    pub(super) fn office_import_dialog(&mut self, ctx: &Context) -> bool {
        let Some(mut dialog) = self.tools.office_import.take() else {
            return false;
        };
        if let Some((job, label)) = &dialog.pending {
            Modal::new(Id::new("office_import_work")).show(ctx, |ui| {
                ui.set_width(352.);
                ui.heading(*label);
                ui.horizontal(|ui| {
                    ui.spinner();
                    if job.page() > 0 {
                        ui.label(format!("核對第 {} 頁…", job.page()));
                    } else {
                        ui.label("檔案只會在本機處理");
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if job.cancelled() {
                            ui.label("取消中…");
                        } else if ui.button("取消").clicked()
                            || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            job.cancel();
                        }
                    });
                });
            });
            ctx.request_repaint_after(Duration::from_millis(100));
        } else if let Some(path) = &dialog.saved {
            let mut open = false;
            let mut done = false;
            let modal = Modal::new(Id::new("office_import_saved")).show(ctx, |ui| {
                ui.set_width(390.);
                ui.heading("已建立 PDF");
                ui.add(Label::new(file_name(path)).truncate())
                    .on_hover_text(path.display().to_string());
                ui.label("原始 Office 文件保持不變。");
                ui.separator();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    open = ui.add(primary("開啟副本", Palette::current(ctx))).clicked();
                    done = ui.button("完成").clicked();
                });
            });
            if open {
                self.pending_open.push_front(path.clone());
                ctx.request_repaint();
                return true;
            }
            if done || modal.should_close() {
                return true;
            }
        } else if let Some(preview) = &dialog.preview {
            let mut target = preview.page + 1;
            let mut cancel = false;
            let mut save = false;
            let modal = Modal::new(Id::new("office_import_review")).show(ctx, |ui| {
                let screen = ctx.content_rect();
                ui.set_width((screen.width() - 68.).clamp(340., 880.));
                ui.heading("從 Office 建立 PDF");
                ui.add(Label::new(file_name(&preview.doc.source)).truncate());
                ui.separator();
                let height = (screen.height() - 204.).clamp(124., 620.);
                review(ui, preview, height);
                ui.separator();
                if let Some(error) = &self.error {
                    let text = RichText::new(error).color(ui.visuals().error_fg_color);
                    ui.add(Label::new(text).truncate()).on_hover_text(error);
                }
                ui.horizontal(|ui| {
                    let last = preview.doc.pages;
                    if ui.add_enabled(target > 1, button("上一頁")).clicked() {
                        target -= 1;
                    }
                    let page = ui.add(DragValue::new(&mut target).range(1..=last));
                    ui.label(format!("/ {last}"));
                    if ui.add_enabled(target < last, button("下一頁")).clicked() {
                        target += 1;
                    }
                    if !page.has_focus() {
                        if ui.input(|i| i.key_pressed(Key::ArrowLeft)) {
                            target = (target - 1).max(1);
                        }
                        if ui.input(|i| i.key_pressed(Key::ArrowRight)) {
                            target = (target + 1).min(last);
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        save = ui
                            .add(primary("另存 PDF…", Palette::current(ctx)))
                            .clicked();
                        cancel = ui.button("取消").clicked();
                    });
                });
            });
            if cancel || modal.should_close() {
                self.error = None;
                return true;
            }
            let doc = Arc::clone(&preview.doc);
            if save {
                let stem = doc
                    .source
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Office");
                if let Some(mut path) = Self::copy_dialog(Some(&doc.source))
                    .set_title("另存 PDF 副本")
                    .add_filter("PDF", &["pdf"])
                    .set_file_name(format!("{stem}.pdf"))
                    .save_file()
                {
                    if path.extension().is_none() {
                        path.set_extension("pdf");
                    }
                    let job = Job::default();
                    if self.request(Request::OfficeImport(Task::Save {
                        doc,
                        path,
                        job: job.clone(),
                    })) {
                        dialog.pending = Some((job, "正在另存 PDF 副本"));
                    }
                }
            } else if target != preview.page + 1 {
                let job = Job::default();
                if self.request(Request::OfficeImport(Task::Preview {
                    doc,
                    page: target - 1,
                    job: job.clone(),
                })) {
                    dialog.pending = Some((job, "正在載入頁面"));
                }
            }
        }
        self.tools.office_import = Some(dialog);
        true
    }
}

fn review(ui: &mut Ui, preview: &Preview, height: f32) {
    let colors = Palette::current(ui.ctx());
    let width = ui.available_width();
    let side = (width * 0.36).clamp(166., 264.);
    let image_width = width - side - ui.spacing().item_spacing.x;
    ui.horizontal_top(|ui| {
        let (area, _) = ui.allocate_exact_size(vec2(image_width, height), Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(area, 6., colors.workspace);
        let size = preview.texture.size_vec2();
        let limit = area.shrink(10.).size();
        let page = Rect::from_center_size(
            area.center(),
            size * (limit.x / size.x).min(limit.y / size.y),
        );
        painter.rect_filled(
            page.translate(vec2(1., 2.)),
            0.,
            Color32::from_black_alpha(30),
        );
        painter.image(
            preview.texture.id(),
            page,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
        ui.vertical(|ui| {
            ui.set_width(side);
            ui.strong("轉換說明");
            ScrollArea::vertical()
                .id_salt("office_import_notes")
                .max_height((height - 34.).max(64.))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label("文字可搜尋及選取，字型和換行可能與原檔不同。另存前請檢查頁面。");
                    for note in &preview.doc.notes {
                        ui.add_space(4.);
                        ui.separator();
                        ui.label(*note);
                    }
                });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispatch_files_by_extension_without_opening_an_office_document_as_a_pdf() {
        for name in ["Letter.DoCx", "記錄.xlsx", "Brief.PPTX"] {
            let (mut doc, rx) = crate::app::interaction_tests::reader();
            doc.open_document_path(PathBuf::from(name));
            let Ok(Request::OfficeImport(Task::Convert { path, .. })) = rx.try_recv() else {
                panic!("No conversion for {name}")
            };
            assert_eq!(path, PathBuf::from(name));
            assert!(doc.tools.modal() && doc.busy);
            assert!(rx.try_recv().is_err());
        }
        let (mut doc, rx) = crate::app::interaction_tests::reader();
        doc.open_document_path(PathBuf::from("report.docx.PDF"));
        assert!(
            matches!(rx.try_recv(), Ok(Request::Open(path)) if path == Path::new("report.docx.PDF"))
        );
        assert!(!doc.tools.modal());
    }

    #[test]
    fn compact_preview_allows_page_navigation_and_cancellation() {
        for theme in [Theme::Light, Theme::Dark] {
            let (mut reader, requests) = crate::app::interaction_tests::reader();
            let ctx = Context::default();
            appearance::configure(&ctx);
            ctx.set_theme(theme);
            let doc = Arc::new(Converted::sample());
            let reply = |page| Reply::Preview {
                doc: Arc::clone(&doc),
                page,
                image: ColorImage::filled([128, 96], Color32::WHITE),
            };
            reader.office_import_reply(&ctx, reply(0));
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
                out.shapes.iter().any(|s| {
                    matches!(&s.shape,Shape::Text(t) if
                    t.galley.text()==label && s.clip_rect.contains_rect(t.visual_bounding_rect()))
                })
            };
            draw(&mut reader, vec![]);
            let top = draw(&mut reader, vec![]);
            for label in [
                "從 Office 建立 PDF",
                "轉換說明",
                "上一頁",
                "下一頁",
                "取消",
                "另存 PDF…",
            ] {
                assert!(visible(&top, label), "Missing {label}");
            }
            let key = |key| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            draw(&mut reader, vec![key(Key::ArrowRight)]);
            let job = requests
                .try_iter()
                .find_map(|req| match req {
                    Request::OfficeImport(Task::Preview { page: 1, job, .. }) => Some(job),
                    _ => None,
                })
                .expect("request for second page");
            draw(&mut reader, vec![key(Key::Escape)]);
            assert!(job.cancelled());
            reader.office_import_stopped();
            reader.office_import_reply(&ctx, reply(1));
            draw(&mut reader, vec![]);
            draw(&mut reader, vec![key(Key::Escape)]);
            assert!(!reader.tools.modal());
            reader.office_import_reply(&ctx, Reply::Saved(PathBuf::from("sample.pdf")));
            draw(&mut reader, vec![]);
            let saved = draw(&mut reader, vec![]);
            for label in ["已建立 PDF", "開啟副本", "完成"] {
                assert!(visible(&saved, label), "Missing {label}");
            }
        }
    }
}
