//! Dedicated view. A restricted file is never a regular Reader tab, pending
//! open, clipboard item, thumbnail, recovery entry or library record.
use super::*;
use crate::guard::{EDGE, Raster, Session, Update, View};
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Viewer {
    selection: Option<PathBuf>,
    session: Option<Session>,
    count: u32,
    page: u32,
    zoom: u32,
    pending: Option<View>,
    sheet: Option<Sheet>,
    closing: bool,
    error: Option<String>,
}

struct Sheet {
    view: View,
    texture: TextureHandle,
    percent: f32,
}

impl Sheet {
    fn display_size(&self, dpi: f32) -> Vec2 {
        let pixels = self.texture.size_vec2();
        let scale = if self.view.zoom == 0 {
            1. / dpi
        } else {
            self.view.zoom as f32 / self.percent
        };
        // A bounded raster can be stretched for high zoom. Limit scroll
        // extents even for unusually large pages or untrusted metadata.
        pixels * scale.min(65536. / pixels.max_elem())
    }
}

impl Reader {
    pub(super) fn restricted_button(&mut self, ui: &mut Ui, in_menu: bool) {
        if ui
            .add_enabled(
                !self.busy && self.redactions.is_none(),
                button("受限制閱覽…"),
            )
            .clicked()
        {
            if in_menu {
                ui.close();
            }
            self.restricted = Some(Viewer::default());
        }
    }

    pub(super) fn restricted_screen(&mut self, ctx: &Context) -> bool {
        let Some(view) = &mut self.restricted else {
            return false;
        };
        if !view.show(ctx, self.window) {
            self.restricted = None;
            ctx.request_repaint();
        }
        true
    }
}

impl Viewer {
    fn show(&mut self, ctx: &Context, owner: isize) -> bool {
        let close_requested = ctx.input(|i| i.viewport().close_requested());
        if close_requested {
            // Close the isolated view first. Preserve the normal tabs and
            // their existing save prompts even if the user clicked window X.
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        self.poll(ctx);
        let colors = Palette::current(ctx);
        let mut exit = close_requested
            || (!Popup::is_any_open(ctx)
                && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)));
        let navigating = self.count > 0 && !self.closing;
        TopBottomPanel::top("guard_header")
            .exact_height(if navigating { 92. } else { 54. })
            .frame(surface(colors.surface, 12, colors.border))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("受限制閱覽");
                    ui.label(RichText::new("唯讀 · 本機隔離").color(colors.muted));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        exit |= ui
                            .add_enabled(!self.closing, button("結束閱覽"))
                            .on_hover_text("Esc")
                            .clicked();
                    });
                });
                if navigating {
                    self.controls(ui);
                }
            });
        if exit {
            if let Some(session) = &mut self.session {
                self.closing = true;
                session.cancel();
                self.sheet = None;
            } else {
                return false;
            }
        }
        if self.closing && self.session.is_none() {
            return false;
        }
        CentralPanel::default()
            .frame(Frame::NONE.fill(colors.workspace))
            .show(ctx, |ui| {
                if self.session.is_none() {
                    self.consent(ui, owner, colors);
                } else if self.count == 0 || self.closing {
                    ui.centered_and_justified(|ui| {
                        ui.label(if self.closing {
                            "正在停止程序並移除臨時副本…"
                        } else {
                            "正在驗證 Windows 隔離環境並開啟文件…"
                        });
                    });
                } else {
                    self.canvas(ui, colors);
                }
            });
        if self.session.is_some() {
            let wait = if self.pending.is_some() || self.closing || self.count == 0 {
                40
            } else {
                350
            };
            ctx.request_repaint_after(Duration::from_millis(wait));
        }
        true
    }

    fn poll(&mut self, ctx: &Context) {
        while let Some(update) = self.session.as_mut().and_then(Session::poll) {
            match update {
                Update::Opened(count) => self.count = count,
                Update::Image(view, Raster { image, density }) => {
                    if self.pending == Some(view) {
                        self.pending = None;
                        if view.page == self.page && view.zoom == self.zoom && !self.closing {
                            self.sheet = Some(Sheet {
                                view,
                                texture: ctx.load_texture(
                                    "restricted-sheet",
                                    image,
                                    TextureOptions::LINEAR,
                                ),
                                percent: density as f32 / 100.,
                            });
                        }
                    }
                }
                Update::Ended(result) => {
                    self.session = None;
                    self.sheet = None;
                    self.pending = None;
                    self.count = 0;
                    self.page = 0;
                    self.zoom = 0;
                    if let Err(error) = result {
                        self.error = Some(format!("{error:#}"));
                        self.closing = false;
                    } else if !self.closing {
                        self.error = Some("隔離程序意外結束".into());
                    }
                }
            }
        }
    }

    fn consent(&mut self, ui: &mut Ui, owner: isize, colors: Palette) {
        let drops = ui.input(|i| i.raw.dropped_files.clone());
        if !drops.is_empty() {
            self.selection = match drops.as_slice() {
                [file] => file.path.clone(),
                _ => None,
            };
            self.error = self
                .selection
                .is_none()
                .then(|| "請只拖入一份本機 PDF。".into());
        }
        let available = ui.available_rect_before_wrap();
        let width = (available.width() - 50.).clamp(160., 490.);
        let margin = 15.;
        let top = ((available.height() - 352.) * 0.38).max(12.);
        let height = (available.height() - top - 12.).max(2. * margin + 1.);
        let size = vec2(width + 2. * margin, height);
        let origin = pos2(available.center().x - size.x / 2., available.top() + top);
        let card = Rect::from_min_size(origin, size);
        ui.scope_builder(UiBuilder::new().max_rect(card), |ui| {
            surface(colors.surface, 14, colors.border).show(ui, |ui| {
                ui.set_width(width);
                ScrollArea::vertical()
                    .id_salt("guard_consent")
                    .auto_shrink([false, true])
                    .max_height(ui.available_height())
                    .show(ui, |ui| self.consent_controls(ui, owner, colors));
            });
        });
    }

    fn consent_controls(&mut self, ui: &mut Ui, owner: isize, colors: Palette) {
        ui.heading("在隔離程序中開啟 PDF");
        ui.label("選擇或拖入一份本機 PDF，大小上限 128 MiB。");
        ui.horizontal(|ui| {
            if ui.button("選擇檔案…").clicked() {
                match choose(owner) {
                    Ok(Some(path)) => {
                        self.selection = Some(path);
                        self.error = None;
                    }
                    Ok(None) => {}
                    Err(e) => {
                        self.selection = None;
                        self.error = Some(format!("{e:#}"));
                    }
                }
            }
            if let Some(path) = &self.selection {
                ui.add(Label::new(RichText::new(file_name(path)).strong()).truncate());
            }
        });
        ui.separator();
        ui.label("同意後，RDF 會建立臨時 Windows 隔離設定檔，並複製閱覽程式與 PDFium。結束時會移除這些項目。");
        ui.label(RichText::new("文件只在記憶體處理，不加入最近清單。僅能翻頁和縮放，無法開啟連結、編輯、複製、列印或匯出。").color(colors.muted));
        if let Some(error) = &self.error {
            ui.colored_label(colors.error, error);
            ui.label("文件未以一般模式開啟。");
        }
        if ui
            .add_enabled(
                self.selection.is_some(),
                primary("同意並受限制閱覽", colors),
            )
            .clicked()
            && let Some(path) = self.selection.take()
        {
            self.error = None;
            match Session::start(path) {
                Ok(session) => self.session = Some(session),
                Err(error) => self.error = Some(format!("{error:#}")),
            }
        }
    }

    fn zoom_by(&mut self, factor: f32, dpi: f32) {
        if !factor.is_finite() || factor <= 0. || factor == 1. {
            return;
        }
        let current = if self.zoom == 0 {
            let Some(sheet) = &self.sheet else { return };
            sheet.percent / dpi
        } else {
            self.zoom as f32
        };
        if (factor < 1. && current <= 10.) || (factor > 1. && current >= 400.) {
            return;
        }
        self.zoom = ((current * factor).round() as u32).clamp(10, 400);
    }

    fn controls(&mut self, ui: &mut Ui) {
        let previous = self.page;
        let mut page = self.page + 1;
        let keys = !Popup::is_any_open(ui.ctx());
        let arrows = keys && !ui.ctx().wants_keyboard_input();
        let (prev, next, gesture) = ui.input(|i| {
            (
                (keys && i.key_pressed(Key::PageUp)) || (arrows && i.key_pressed(Key::ArrowLeft)),
                (keys && i.key_pressed(Key::PageDown))
                    || (arrows && i.key_pressed(Key::ArrowRight)),
                i.zoom_delta(),
            )
        });
        let dpi = ui.ctx().pixels_per_point();
        self.zoom_by(gesture, dpi);
        ui.horizontal(|ui| {
            if (ui.add_enabled(page > 1, button("上一頁")).clicked() || prev) && page > 1 {
                page -= 1;
            }
            let input = ui
                .add(DragValue::new(&mut page).range(1..=self.count).speed(0.1))
                .on_hover_text("頁碼");
            keyboard::named(&input, "頁碼", "");
            ui.label(format!("/ {}", self.count));
            if (ui
                .add_enabled(page < self.count, button("下一頁"))
                .clicked()
                || next)
                && page < self.count
            {
                page += 1;
            }
            ui.separator();
            let ctx = ui.ctx().clone();
            let key = |k| ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, k));
            let minus = ui.button("−").on_hover_text("縮小 · Ctrl+−");
            keyboard::named(&minus, "縮小", "Ctrl+-");
            if minus.clicked() || key(Key::Minus) {
                self.zoom_by(0.8, dpi);
            }
            let scale = if self.zoom == 0 {
                "整頁".to_owned()
            } else {
                format!("{}%", self.zoom)
            };
            let zoom_button = ComboBox::from_id_salt("restricted_zoom")
                .width(88.)
                .height(354.)
                .selected_text(scale)
                .show_ui(ui, |ui| {
                    // Fit every preset below the toolbar in the minimum window.
                    ui.spacing_mut().item_spacing.y = 2.;
                    for z in [0, 25, 50, 75, 100, 125, 150, 200, 300, 400] {
                        let label = if z == 0 {
                            "整頁".to_owned()
                        } else {
                            format!("{z}%")
                        };
                        if ui.selectable_value(&mut self.zoom, z, label).clicked() {
                            // AccessKit can invoke the option without a pointer release.
                            ui.close();
                        }
                    }
                })
                .response;
            keyboard::named(&zoom_button, "縮放比例", "");
            let plus = ui.button("＋").on_hover_text("放大 · Ctrl++");
            keyboard::named(&plus, "放大", "Ctrl++");
            if plus.clicked() || key(Key::Plus) || key(Key::Equals) {
                self.zoom_by(1.25, dpi);
            }
            if key(Key::Num0) {
                self.zoom = 0;
            }
            if self.pending.is_some() {
                ui.spinner();
            }
        });
        self.page = page - 1;
        if self.page != previous {
            self.sheet = None;
        }
    }

    fn canvas(&mut self, ui: &mut Ui, colors: Palette) {
        let area = ui.available_size();
        let dpi = ui.ctx().pixels_per_point();
        let edge = |points: f32| (((points - 36.) * dpi) as u32).clamp(1, EDGE);
        let view = View {
            page: self.page,
            width: edge(area.x),
            height: edge(area.y),
            zoom: self.zoom,
        };
        if self.pending.is_none()
            && self.sheet.as_ref().is_none_or(|s| s.view != view)
            && self
                .session
                .as_ref()
                .is_some_and(|session| session.request(view))
        {
            self.pending = Some(view);
        }
        let Some(sheet) = &self.sheet else {
            ui.centered_and_justified(|ui| ui.spinner());
            return;
        };
        let size = sheet.display_size(dpi);
        ScrollArea::both()
            .id_salt(("guard_sheet", sheet.view.page))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let bounds = ui.allocate_space((size + Vec2::splat(32.)).max(area)).1;
                let rect = Rect::from_center_size(bounds.center(), size);
                paint_page(ui.painter(), rect, &sheet.texture, colors.border);
            });
    }
}

fn choose(owner: isize) -> anyhow::Result<Option<PathBuf>> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut path = vec![0u16; 32768];
    let filter = "PDF\0*.pdf\0\0".encode_utf16().collect::<Vec<_>>();
    let mut info = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner as _,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        Flags: OFN_DONTADDTORECENT
            | OFN_EXPLORER
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_NODEREFERENCELINKS
            | OFN_NONETWORKBUTTON
            | OFN_HIDEREADONLY,
        ..Default::default()
    };
    // SAFETY: the synchronous dialog borrows a writable path buffer and
    // double-NUL-terminated filter. Its selection bypasses Shell Recent.
    if unsafe { GetOpenFileNameW(&mut info) } == 0 {
        let error = unsafe { CommDlgExtendedError() };
        anyhow::ensure!(error == 0, "Windows 無法開啟檔案選單 ({error:#x})");
        return Ok(None);
    }
    let end = path.iter().position(|c| *c == 0).unwrap_or(path.len());
    Ok(Some(PathBuf::from(OsString::from_wide(&path[..end]))))
}
