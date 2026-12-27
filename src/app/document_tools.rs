use super::*;
use crate::job::Job;
use crate::protection::{Access, Secret};

struct PasswordDialog {
    open: Option<PathBuf>,
    retry: bool,
    focus: bool,
    password: Secret,
    confirm: Secret,
}

impl PasswordDialog {
    fn new(open: Option<PathBuf>, retry: bool) -> Self {
        Self {
            open,
            retry,
            focus: true,
            password: Secret::default(),
            confirm: Secret::default(),
        }
    }
}

#[cfg(windows)]
use crate::ocr::windows_ocr::{Direction, LanguageChoice, Languages};

#[derive(Default)]
pub(super) struct Tools {
    password: Option<PasswordDialog>,
    #[cfg(windows)]
    pub(super) report: Option<Vec<crate::signature::Report>>,
    #[cfg(windows)]
    signing: Option<SigningDialog>,
    pub(super) job: Option<(Job, &'static str, i32, i32)>,
    #[cfg(windows)]
    ocr: Option<OcrSettings>,
    #[cfg(windows)]
    ocr_language: LanguageChoice,
}

impl Tools {
    #[cfg(windows)]
    pub(super) fn set_ocr_languages(&mut self, languages: Option<Languages>) {
        if let Some(options) = &mut self.ocr {
            // An unavailable capability query should not prevent trying the
            // actual engine. Creation reports errors for the chosen pack.
            let languages = languages.unwrap_or(Languages {
                traditional_chinese: true,
                english: true,
            });
            options.languages = Some(languages);
            if let Some(preferred) = languages.pick(options.language) {
                options.language = preferred;
            }
        }
    }

    pub(super) fn modal(&self) -> bool {
        #[cfg(windows)]
        if self.ocr.is_some() || self.report.is_some() || self.signing.is_some() {
            return true;
        }
        self.job.is_some() || self.password.is_some()
    }

    pub(super) fn ask_password(&mut self, path: PathBuf, retry: bool) {
        self.password = Some(PasswordDialog::new(Some(path), retry));
    }
}

#[cfg(windows)]
struct SigningDialog {
    certificate: Option<PathBuf>,
    password: Secret,
    focus: bool,
}

#[cfg(windows)]
struct OcrSettings {
    first: i32,
    last: i32,
    language: LanguageChoice,
    languages: Option<Languages>,
    direction: Direction,
}

impl Reader {
    pub(super) fn access(&self) -> Access {
        self.info
            .as_ref()
            .map(|info| info.access)
            .unwrap_or_default()
    }

    #[cfg(windows)]
    fn can_recognize(&self) -> bool {
        self.info.is_some()
            && !self.busy
            && self.access().edit
            && self.access().copy
            && self.redactions.is_none()
    }

    #[cfg(windows)]
    pub(super) fn offer_ocr(&self) -> bool {
        self.can_recognize() && self.active_text().is_some_and(PageText::image_only)
    }

    #[cfg(windows)]
    pub(super) fn start_ocr(&mut self) {
        if self.can_recognize() && self.send(Request::OcrLanguages) {
            self.tools.ocr = Some(OcrSettings {
                first: self.page + 1,
                last: self.page + 1,
                language: self.tools.ocr_language,
                languages: None,
                direction: Direction::default(),
            });
        }
    }

    pub(super) fn tools_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("工具", |ui| {
            #[cfg(windows)]
            if ui
                .add_enabled(self.can_recognize(), button("辨識掃描文字 (OCR)"))
                .clicked()
            {
                self.start_ocr();
                ui.close();
            }
            if ui
                .add_enabled(
                    !self.busy && !self.access().protected && !self.access().signed,
                    button("建立密碼保護副本"),
                )
                .clicked()
            {
                self.tools.password = Some(PasswordDialog::new(None, false));
                ui.close();
            }
            #[cfg(windows)]
            {
                if ui
                    .add_enabled(
                        !self.busy && !self.access().signed && !self.access().protected,
                        button("使用憑證簽署副本"),
                    )
                    .clicked()
                {
                    self.tools.signing = Some(SigningDialog {
                        certificate: None,
                        password: Secret::default(),
                        focus: false,
                    });
                    ui.close();
                }
                if ui
                    .add_enabled(
                        !self.busy && self.access().signed && !self.access().protected,
                        button("驗證數位簽章"),
                    )
                    .clicked()
                {
                    self.request(Request::VerifySignatures);
                    ui.close();
                }
            }
            ui.separator();
            if ui
                .add_enabled(
                    !self.busy && !self.access().protected && !self.access().signed,
                    button("永久遮蔽內容"),
                )
                .clicked()
            {
                self.start_redaction();
                ui.close();
            }
        });
    }

    pub(super) fn tools_dialogs(&mut self, ctx: &Context) {
        self.password_dialog(ctx);
        if let Some((job, label, first, last)) = &self.tools.job {
            Modal::new(Id::new("document_job")).show(ctx, |ui| {
                ui.set_width(356.0);
                ui.heading(*label);
                let page = job.page().clamp(*first, *last);
                let progress = (page - first) as f32 / (last - first + 1) as f32;
                ui.add(ProgressBar::new(progress).animate(true));
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!("第 {page} 頁  /  範圍 {first}–{last}"));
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
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        #[cfg(windows)]
        self.ocr_dialog(ctx);
        #[cfg(windows)]
        self.signature_dialogs(ctx);
    }

    #[cfg(windows)]
    fn signature_dialogs(&mut self, ctx: &Context) {
        let colors = Palette::current(ctx);
        if let Some(reports) = &self.tools.report {
            let mut done = false;
            let modal = Modal::new(Id::new("signatures")).show(ctx, |ui| {
                ui.set_width(410.0);
                ui.heading("數位簽章驗證");
                if reports.is_empty() {
                    ui.label("此文件沒有可驗證的數位簽章。");
                }
                ScrollArea::vertical()
                    .max_height(ctx.content_rect().height() * 0.45)
                    .show(ui, |ui| {
                        for (index, report) in reports.iter().enumerate() {
                            ui.separator();
                            let color = if report.complete {
                                colors.accent
                            } else {
                                colors.error
                            };
                            ui.label(
                                RichText::new(format!("簽章 {}   {}", index + 1, report.message))
                                    .color(color)
                                    .strong(),
                            );
                            if let Some(identity) = &report.identity {
                                ui.label(format!("憑證名稱　{}", identity.name));
                                if !identity.current {
                                    ui.colored_label(colors.error, "憑證已過期或尚未生效");
                                }
                                if identity.chain_ok {
                                    ui.label("Windows 本機憑證鏈檢查通過");
                                } else {
                                    ui.colored_label(
                                        colors.error,
                                        "本機無法確認憑證的信任鏈，請另行核對簽署者。",
                                    );
                                }
                            }
                        }
                    });
                ui.separator();
                ui.label(
                    RichText::new("離線檢查內容及憑證鏈。未查詢撤銷狀態或驗證時間戳記。")
                        .color(colors.muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    done = ui.add(primary("關閉", colors)).clicked();
                });
            });
            if done || modal.should_close() {
                self.tools.report = None;
            }
        }
        let Some(dialog) = &mut self.tools.signing else {
            return;
        };
        let mut submit = false;
        let mut cancel = false;
        let modal = Modal::new(Id::new("sign_document")).show(ctx, |ui| {
            ui.set_width(398.0);
            ui.heading("使用憑證簽署副本");
            ui.label(
                RichText::new(
                    "將數位簽章加入新 PDF，保留原檔。簽章可驗證整份文件，頁面上不會新增簽名圖片。",
                )
                .color(colors.muted),
            );
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                if ui.button("選擇憑證").clicked()
                    && let Some(file) = rfd::FileDialog::new()
                        .add_filter("PKCS #12", &["pfx", "p12"])
                        .pick_file()
                {
                    dialog.certificate = Some(file);
                    dialog.password = Secret::default();
                    dialog.focus = true;
                }
                ui.add(
                    Label::new(
                        dialog
                            .certificate
                            .as_deref()
                            .map_or("PFX 或 P12 檔案", file_name),
                    )
                    .truncate(),
                );
            });
            let label = ui.label("憑證密碼");
            let input = ui
                .add_enabled(
                    dialog.certificate.is_some(),
                    TextEdit::singleline(&mut *dialog.password)
                        .password(true)
                        .desired_width(f32::INFINITY),
                )
                .labelled_by(label.id);
            if dialog.focus {
                input.request_focus();
                dialog.focus = false;
            }
            ui.label(
                RichText::new("只使用本機憑證檔，私密金鑰不會安裝到 Windows。").color(colors.muted),
            );
            ui.separator();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                submit = ui
                    .add_enabled(dialog.certificate.is_some(), primary("簽署並另存", colors))
                    .clicked();
                cancel = ui.button("取消").clicked();
            });
        });
        if cancel || modal.should_close() {
            self.tools.signing = None;
        } else if submit
            && let Some(path) = self.copy_path("signed")
            && let Some(SigningDialog {
                certificate: Some(certificate),
                password,
                ..
            }) = self.tools.signing.take()
        {
            self.request(Request::Sign {
                certificate,
                password,
                path,
            });
        }
    }

    pub(super) fn copy_path(&mut self, suffix: &str) -> Option<PathBuf> {
        let name = self
            .info
            .as_ref()?
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .unwrap_or("RDF");
        let mut path = rfd::FileDialog::new()
            .add_filter("PDF", &["pdf"])
            .set_file_name(format!("{name}-{suffix}.pdf"))
            .save_file()?;
        if path.extension().is_none() {
            path.set_extension("pdf");
        } else if !path.extension()?.eq_ignore_ascii_case("pdf") {
            self.error = Some("請使用 .pdf 副檔名".into());
            return None;
        }
        if path.exists() {
            self.error = Some("請為副本選擇新的檔名".into());
            return None;
        }
        Some(path)
    }

    fn password_dialog(&mut self, ctx: &Context) {
        let Some(dialog) = &mut self.tools.password else {
            return;
        };
        let colors = Palette::current(ctx);
        let mut submit = false;
        let mut cancel = false;
        let modal = Modal::new(Id::new("document_password")).show(ctx, |ui| {
            ui.set_width(364.0);
            let creating = dialog.open.is_none();
            if let Some(path) = &dialog.open {
                ui.heading("開啟受保護的 PDF");
                ui.add(Label::new(RichText::new(file_name(path)).color(colors.muted)).truncate());
            } else {
                ui.heading("建立密碼保護副本");
                ui.label(
                    RichText::new("使用 AES-256 加密目前的文件，原檔保持不變。請妥善保管密碼。")
                        .color(colors.muted),
                );
            }
            ui.add_space(5.0);
            let field = |ui: &mut Ui, label, secret: &mut Secret| {
                let label = ui.label(label);
                ui.add(
                    TextEdit::singleline(&mut **secret)
                        .password(true)
                        .desired_width(f32::INFINITY),
                )
                .labelled_by(label.id)
            };
            let password = field(
                ui,
                if creating {
                    "設定密碼"
                } else {
                    "文件密碼"
                },
                &mut dialog.password,
            );
            if dialog.focus {
                password.request_focus();
                dialog.focus = false;
            }
            let mut enter = password.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if creating {
                let confirm = field(ui, "再次輸入密碼", &mut dialog.confirm);
                if enter {
                    confirm.request_focus();
                }
                enter = confirm.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if dialog.password.len() > 127 {
                    ui.colored_label(colors.error, "密碼不能超過 127 個 UTF-8 位元組");
                } else if !dialog.confirm.is_empty() && dialog.confirm != dialog.password {
                    ui.colored_label(colors.error, "兩次輸入的密碼不同");
                }
            } else if dialog.retry {
                ui.colored_label(colors.error, "密碼不正確，請再試一次。");
            }
            let valid = if creating {
                dialog.password.len() <= 127
                    && !dialog.password.trim().is_empty()
                    && dialog.password == dialog.confirm
            } else {
                !dialog.password.is_empty()
            };
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if creating {
                    "選擇儲存位置"
                } else {
                    "開啟"
                };
                submit =
                    ui.add_enabled(valid, primary(label, colors)).clicked() || (valid && enter);
                cancel = ui.button("取消").clicked();
            });
        });
        if cancel || modal.should_close() {
            self.tools.password = None;
        } else if submit {
            let dialog = self.tools.password.take().unwrap();
            if let Some(path) = dialog.open {
                self.request(Request::Unlock(path, dialog.password));
            } else if let Some(path) = self.copy_path("protected") {
                self.request(Request::Protect(path, dialog.password));
            } else {
                self.tools.password = Some(dialog);
            }
        }
    }

    #[cfg(windows)]
    fn ocr_dialog(&mut self, ctx: &Context) {
        let count = self.count();
        let Some(options) = &mut self.tools.ocr else {
            return;
        };
        let mut run = false;
        let mut cancel = false;
        let colors = Palette::current(ctx);
        let modal = Modal::new(Id::new("recognize_text"))
            .frame(Frame::popup(&ctx.style()).inner_margin(16))
            .show(ctx, |ui| {
                ui.set_width(394.0);
                ui.heading("辨識掃描文字");
                ui.label(
                    RichText::new(
                        "使用本機 Windows OCR，將可搜尋、複製的文字加到掃描頁。原始影像會保留。",
                    )
                    .color(colors.muted),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("辨識語言").strong());
                    ui.add_space(112.0);
                    ui.label(RichText::new("文字方向").strong());
                });
                let languages = options.languages.unwrap_or(Languages { traditional_chinese: false, english: false });
                let ready = languages.pick(options.language).is_some();
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(languages.traditional_chinese, |ui| {
                        ui.selectable_value(&mut options.language, LanguageChoice::TraditionalChinese, "繁體中文")
                    }).response.on_disabled_hover_text("需要 Windows 繁體中文 (zh-TW) OCR。");
                    ui.add_enabled_ui(languages.english, |ui| {
                        ui.selectable_value(&mut options.language, LanguageChoice::English, "英文")
                    }).response.on_disabled_hover_text("需要 Windows 英文 (en-US) OCR。");
                    ui.add_space(42.0);
                    ComboBox::from_id_salt("recognition_orientation")
                        .selected_text(options.direction.label())
                        .width(140.0)
                        .show_ui(ui, |ui| {
                            for option in Direction::OPTIONS {
                                ui.selectable_value(&mut options.direction, option, option.label());
                            }
                        })
                        .response
                        .on_hover_text("嘗試轉正辨識用的圖片，不會旋轉原始 PDF。");
                });
                ui.add_space(4.0);
                ui.label(RichText::new("頁面範圍").strong());
                ui.horizontal(|ui| {
                    let from = ui.label("從");
                    ui.add(DragValue::new(&mut options.first).range(1..=options.last))
                        .labelled_by(from.id);
                    let through = ui.label("至");
                    ui.add(DragValue::new(&mut options.last).range(options.first..=count))
                        .labelled_by(through.id);
                    if ui.button("本頁").clicked() {
                        options.first = self.page + 1;
                        options.last = options.first;
                    }
                    if ui.button("全部").clicked() {
                        options.first = 1;
                        options.last = count;
                    }
                });
                let help = if options.languages.is_none() {
                    "正在檢查 Windows OCR 語言…"
                } else if ready {
                    "略過已有文字和無法辨識的頁面。請在儲存前核對辨識結果。"
                } else {
                    "請在 Windows 語言設定安裝繁體中文 (zh-TW) 或英文 (en-US) 的光學字元辨識功能，再開啟此視窗。"
                };
                ui.label(RichText::new(help).color(if options.languages.is_some() && !ready {
                    ui.visuals().error_fg_color
                } else { colors.muted }));
                ui.separator();
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    run = ui.add_enabled(ready, primary("開始辨識", colors)).clicked();
                    cancel = ui.button("取消").clicked();
                });
            });
        if run {
            let (first, last, language, direction) = (
                options.first,
                options.last,
                options.language,
                options.direction,
            );
            self.tools.ocr = None;
            self.tools.ocr_language = language;
            let job = Job::default();
            if self.request(Request::Ocr {
                first: first - 1,
                last: last - 1,
                language,
                direction,
                job: job.clone(),
            }) {
                self.tools.job = Some((job, "辨識掃描文字", first, last));
            }
        } else if cancel || modal.should_close() {
            self.tools.ocr = None;
        }
    }
}
