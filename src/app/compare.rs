//! Read-only side-by-side review. The worker owns all source parsing and rendering.
use super::*;
use crate::job::Job;
use crate::pdf::compare::{Comparison, PairId, Reply, Row, Task};
use std::sync::Arc;

mod navigation;
#[cfg(test)]
mod tests;

const PAGE_LOADING: &str = "正在載入比較頁面";

struct View {
    doc: Arc<Comparison>,
    index: usize,
    textures: [Option<TextureHandle>; 2],
    correction: Option<usize>,
    zoom: Option<Pos2>,
    navigation: navigation::State,
}

#[derive(Default)]
pub(super) struct Dialog {
    paths: [Option<PathBuf>; 2],
    pending: Option<(Job, &'static str)>,
    rail_focus: Option<Id>,
    view: Option<View>,
    verified: HashSet<PairId>,
    all: bool,
    saved: Option<PathBuf>,
}

enum Action {
    Close,
    Pick(usize),
    Choose,
    Run(Task, Job, &'static str),
    Open(PathBuf),
}

impl Reader {
    pub(super) fn compare_button(&mut self, ui: &mut Ui) {
        if ui
            .add_enabled(!self.busy && self.redactions.is_none(), button("比較文件…"))
            .clicked()
        {
            ui.close();
            self.error = None;
            self.tools.compare = Some(Dialog {
                paths: [self.info.as_ref().and_then(|info| info.path.clone()), None],
                ..Dialog::default()
            });
        }
    }

    pub(super) fn compare_reply(&mut self, ctx: &Context, reply: Reply) {
        self.busy = false;
        let Some(dialog) = &mut self.tools.compare else {
            return;
        };
        dialog.pending = None;
        match reply {
            Reply::View { doc, index, images } => {
                let textures = (*images).map(|image| {
                    image.map(|image| {
                        ctx.load_texture("compare-page", image, TextureOptions::LINEAR)
                    })
                });
                dialog
                    .verified
                    .retain(|id| doc.rows.iter().any(|r| r.link.id == *id));
                if !doc.rows[index].interesting() {
                    dialog.all = true;
                }
                dialog.view = Some(View {
                    doc,
                    index,
                    textures,
                    correction: None,
                    zoom: None,
                    navigation: navigation::State::default(),
                });
            }
            Reply::Saved(path) => {
                self.status = format!("已建立比較報告 · {}", file_name(&path));
                dialog.saved = Some(path);
            }
        }
    }

    pub(super) fn compare_stopped(&mut self) {
        if let Some(dialog) = &mut self.tools.compare {
            dialog.pending = None;
        }
    }

    pub(super) fn compare_dialog(&mut self, ctx: &Context) -> bool {
        self.compare_dialog_with(ctx, |_, source| {
            Self::copy_dialog(source)
                .add_filter("PDF", &["pdf"])
                .pick_file()
        })
    }

    fn compare_dialog_with(
        &mut self,
        ctx: &Context,
        pick: impl FnOnce(usize, Option<&Path>) -> Option<PathBuf>,
    ) -> bool {
        let Some(mut dialog) = self.tools.compare.take() else {
            return false;
        };
        let response = Modal::new(Id::new("compare_pdf")).show(ctx, |ui| {
            if let Some((job, label)) = &dialog.pending {
                // Freeze the current pair in place between adjacent pages. A small
                // spinner dialog would resize and recenter the review on every tick.
                if *label == PAGE_LOADING
                    && let Some(view) = &mut dialog.view
                {
                    // Honour Tab and window changes while the old page is frozen.
                    if !ui.input(|i| i.focused) {
                        dialog.rail_focus = None;
                    } else if let Some(id) = ui.memory(|m| m.focused()) {
                        dialog.rail_focus = navigation::is_rail(id).then_some(id);
                    }
                    // The previous pair may be unchanged while we're switching to
                    // differences only. Rendering that pair must not reset the filter.
                    let mut previous_filter = dialog.all;
                    view.review(ui, &mut dialog.verified, &mut previous_filter, Some(job));
                    ctx.request_repaint_after(Duration::from_millis(100));
                    return None;
                }
                ui.set_width(332.);
                ui.heading(*label);
                ui.horizontal(|ui| {
                    ui.spinner();
                    if job.page() > 0 {
                        ui.label(format!("處理中 · {}", job.page()));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if job.cancelled() {
                            ui.label("正在取消…");
                        } else if ui.button("取消").clicked()
                            || ui.input(|input| input.key_pressed(Key::Escape))
                        {
                            job.cancel();
                        }
                    });
                });
                ctx.request_repaint_after(Duration::from_millis(100));
                return None;
            }
            if let Some(path) = dialog.saved.clone() {
                ui.set_width(418.);
                ui.heading("已建立比較報告");
                ui.add(Label::new(file_name(&path)).truncate())
                    .on_hover_text(path.display().to_string());
                ui.separator();
                return ui
                    .horizontal(|ui| {
                        if ui.button("開啟報告").clicked() {
                            return Some(Action::Open(path));
                        }
                        if ui.button("返回比較").clicked()
                            || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            dialog.saved = None;
                        }
                        if ui.button("完成").clicked() {
                            return Some(Action::Close);
                        }
                        None
                    })
                    .inner;
            }
            let mut action = if let Some(view) = &mut dialog.view {
                if let Some(id) = dialog.rail_focus.take()
                    && ui.input(|i| i.focused && !i.pointer.any_pressed())
                    && ui.memory(|m| m.focused().is_none())
                {
                    ui.memory_mut(|m| m.request_focus(id));
                }
                // An arrow key disables the rail in this very pass. egui then
                // surrenders focus before the loading UI gets its first frame.
                let focus = ui.memory(|m| m.focused());
                let action = view.review(ui, &mut dialog.verified, &mut dialog.all, None);
                if matches!(action, Some(Action::Run(Task::Show { .. }, ..)))
                    && ui.input(|i| i.focused && !i.pointer.any_released())
                {
                    dialog.rail_focus = focus.filter(|&id| navigation::is_rail(id));
                }
                action
            } else {
                // A delayed UIA request from the review must not open a file picker.
                ui.set_width((ui.ctx().content_rect().width() - 72.).clamp(320., 482.));
                ui.push_id("compare_file_selection", |ui| {
                    dialog.choose(ui, &mut self.error)
                })
                .inner
            };
            if let Some(error) = &self.error {
                let color = Palette::current(ctx).error;
                ui.add(Label::new(RichText::new(error).color(color)).truncate())
                    .on_hover_text(error);
            }
            if ui.input(|input| input.key_pressed(Key::Escape)) {
                if let Some(view) = &mut dialog.view
                    && view.correction.take().is_some()
                {
                    action = None;
                } else {
                    action = Some(Action::Close);
                }
            }
            action
        });
        match response.inner {
            Some(Action::Pick(side)) => {
                let source = dialog.paths[side]
                    .as_deref()
                    .or(dialog.paths[1 - side].as_deref());
                if let Some(path) = pick(side, source) {
                    dialog.paths[side] = Some(path);
                    self.error = None;
                }
                ctx.request_repaint();
            }
            Some(Action::Close) => {
                self.error = None;
                return true;
            }
            Some(Action::Choose) => {
                self.error = None;
                dialog = Dialog {
                    paths: dialog.paths,
                    ..Dialog::default()
                };
            }
            Some(Action::Run(task, job, label)) => {
                if self.request(Request::Compare(task)) {
                    dialog.pending = Some((job, label));
                }
            }
            Some(Action::Open(path)) => {
                if self.request(Request::Open(path)) {
                    return true;
                }
            }
            None => {}
        }
        self.tools.compare = Some(dialog);
        true
    }
}

impl Dialog {
    fn dropped(&mut self, files: &[egui::DroppedFile]) -> Result<(), &'static str> {
        let pdf = |file: &egui::DroppedFile| {
            file.path
                .as_ref()
                .filter(|path| {
                    path.extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
                })
                .cloned()
                .ok_or("請拖入本機 PDF 檔案")
        };
        match files {
            [one] => {
                let side = usize::from(self.paths[0].is_some());
                self.paths[side] = Some(pdf(one)?);
            }
            [old, new] => self.paths = [Some(pdf(old)?), Some(pdf(new)?)],
            _ => return Err("每次可拖入一至兩份 PDF，原有選擇已保留"),
        }
        Ok(())
    }

    fn choose(&mut self, ui: &mut Ui, error: &mut Option<String>) -> Option<Action> {
        ui.input(|input| {
            let dropped = &input.raw.dropped_files;
            if !dropped.is_empty() {
                *error = self.dropped(dropped).err().map(str::to_owned);
            }
        });
        ui.heading("比較文件");
        ui.label("比較磁碟上的兩份 PDF，未儲存的編輯不會納入。");
        let tip = if self.paths[0].is_none() {
            "拖入一份 PDF 作為原檔，或同時拖入兩份 PDF。"
        } else {
            "拖入一份 PDF 作為新檔，或同時拖入兩份以更換兩檔。"
        };
        ui.colored_label(Palette::current(ui.ctx()).accent, tip);
        ui.add_space(6.);
        enum Control {
            Pick(usize),
            Swap,
            Start,
            Cancel,
        }
        let mut controls = Vec::with_capacity(5);
        for (side, label) in ["選擇原檔…", "選擇新檔…"].into_iter().enumerate() {
            ui.horizontal(|ui| {
                controls.push((Control::Pick(side), ui.button(label)));
                if let Some(path) = &self.paths[side] {
                    ui.add(Label::new(file_name(path)).truncate())
                        .on_hover_text(path.display().to_string());
                } else {
                    ui.weak("尚未選擇");
                }
            });
        }
        ui.add_space(6.);
        ui.weak("每檔上限 64 MiB、200 頁。不支援受保護或已簽署的文件。");
        ui.weak("比對文字及頁面畫面。掃描頁只比畫面，微細或隱藏內容可能漏列。");
        ui.separator();
        ui.horizontal(|ui| {
            controls.push((Control::Swap, ui.button("交換兩檔")));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                controls.push((
                    Control::Start,
                    ui.add_enabled(
                        self.paths.iter().all(Option::is_some),
                        primary("開始比較", Palette::current(ui.ctx())),
                    ),
                ));
                controls.push((Control::Cancel, ui.button("取消")));
            });
        });

        // A pending Enter can make the previously focused file button report a
        // click before egui applies an accessibility focus request further down.
        // Resolve one action after all five controls have settled, before opening
        // a blocking native picker. Prefer the explicit target over a key press.
        let (target, activate) = ui.input(|input| {
            let (mut click, mut focus) = (None, None);
            let (mut activate, mut returning) = (false, false);
            for e in &input.events {
                match e {
                    Event::AccessKitActionRequest(req) => match req.action {
                        accesskit::Action::Click => click = Some(req.target),
                        accesskit::Action::Focus => focus = Some(req.target),
                        _ => {}
                    },
                    Event::Key {
                        key: Key::Enter | Key::Space,
                        pressed: true,
                        repeat: false,
                        ..
                    } => activate = true,
                    Event::WindowFocused(true) => returning = true,
                    _ => {}
                }
            }
            // Window focus loss clears egui's key-down state. An Enter held
            // while confirming the native picker can look like a new press.
            (click.or(focus.filter(|_| activate)), activate && !returning)
        });
        let (control, response) = if let Some(id) = target {
            controls
                .iter()
                .find(|(_, r)| r.enabled() && accesskit::NodeId::from(r.id.value()) == id)
        } else {
            controls
                .iter()
                .find(|(_, r)| r.clicked_by(PointerButton::Primary))
                .or_else(|| {
                    controls
                        .iter()
                        .find(|(_, r)| activate && r.enabled() && r.has_focus())
                })
        }?;
        if target.is_some() {
            response.request_focus();
        }
        match *control {
            Control::Pick(side) => Some(Action::Pick(side)),
            Control::Swap => {
                self.paths.swap(0, 1);
                *error = None;
                ui.ctx().request_repaint();
                None
            }
            Control::Start => {
                let [Some(old), Some(new)] = self.paths.clone() else {
                    return None;
                };
                let job = Job::default();
                Some(Action::Run(
                    Task::Start {
                        paths: [old, new],
                        job: job.clone(),
                    },
                    job,
                    "正在比對文字與畫面",
                ))
            }
            Control::Cancel => Some(Action::Close),
        }
    }
}

impl View {
    fn show(&self, index: usize) -> Action {
        let job = Job::default();
        Action::Run(
            Task::Show {
                doc: self.doc.clone(),
                index,
                job: job.clone(),
            },
            job,
            PAGE_LOADING,
        )
    }

    fn review(
        &mut self,
        ui: &mut Ui,
        verified: &mut HashSet<PairId>,
        all: &mut bool,
        turning: Option<&Job>,
    ) -> Option<Action> {
        let size = ui.ctx().content_rect().size();
        ui.set_width((size.x - 64.).clamp(350., 1100.));
        let stats = self.doc.stats(verified);
        let row = &self.doc.rows[self.index];
        if !row.interesting() {
            *all = true;
        }
        let id = row.link.id;
        let mut action = None;
        ui.horizontal(|ui| {
            ui.heading("文件比較");
            if let Some(job) = turning {
                ui.spinner();
                if job.cancelled() {
                    ui.label("正在取消…");
                } else {
                    ui.label("載入中 · Esc 取消");
                    if ui.button("取消").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                        job.cancel();
                    }
                }
                return;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("關閉").clicked() {
                    action = Some(Action::Close);
                }
                if ui
                    .add(primary("另存報告…", Palette::current(ui.ctx())))
                    .on_hover_text(
                        "PDF 報告包含統計、差異及覆核項目的頁面影像與文字摘錄。請使用新檔名。",
                    )
                    .clicked()
                    && let Some(mut path) = Reader::copy_dialog(Some(self.doc.path(0)))
                        .add_filter("PDF", &["pdf"])
                        .set_file_name(format!(
                            "{}-比較報告.pdf",
                            self.doc
                                .path(0)
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or("RDF")
                        ))
                        .save_file()
                {
                    if path.extension().is_none() {
                        path.set_extension("pdf");
                    }
                    let job = Job::default();
                    action = Some(Action::Run(
                        Task::Save {
                            doc: self.doc.clone(),
                            verified: verified.clone(),
                            path,
                            job: job.clone(),
                        },
                        job,
                        "正在製作及核對報告",
                    ));
                }
                if ui.button("更換文件").clicked() {
                    action = Some(Action::Choose);
                }
            });
        });
        if turning.is_some() {
            ui.disable();
            ui.set_opacity(1.);
        }
        ui.label(format!(
            "新增 {}　刪除 {}　修改 {}　移動 {}　相同 {}　待覆核 {}",
            stats.inserted, stats.removed, stats.changed, stats.moved, stats.equal, stats.pending
        ))
        .on_hover_text("修改和移動可同時出現在同一頁。重複頁和手動配對請核對頁碼。");
        ui.separator();
        let items: Vec<_> = self
            .doc
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| (*all || row.interesting()).then_some(i))
            .collect();
        let position = items.iter().position(|&i| i == self.index).unwrap_or(0);
        let navigating = self.correction.is_none() && ui.is_enabled();
        if let Some(page) = &mut self.correction {
            let mut cancel = false;
            ui.horizontal(|ui| {
                let old = id.old.unwrap();
                ui.label(format!("原檔 {} 配對新檔", old + 1));
                ui.add(DragValue::new(page).range(0..=self.doc.pages(1)).speed(0.1));
                ui.weak("0 取消配對，佔用時互換");
                let new = page.checked_sub(1);
                if ui.add_enabled(new != id.new, button("套用")).clicked() {
                    let job = Job::default();
                    action = Some(Action::Run(
                        Task::Remap {
                            doc: self.doc.clone(),
                            old,
                            new,
                            job: job.clone(),
                        },
                        job,
                        "正在更新配對",
                    ));
                }
                cancel = ui.button("返回").clicked();
            });
            if cancel {
                self.correction = None;
            }
        } else {
            ui.horizontal(|ui| {
                let key = |key| navigating && keyboard::take(ui.ctx(), key, false, false);
                let back = key(Key::ArrowLeft);
                let next = key(Key::ArrowRight);
                let multiple = items.len() > 1;
                if (ui.add_enabled(multiple, button("上一項")).clicked() || back) && multiple {
                    action = Some(self.show(items[(position + items.len() - 1) % items.len()]));
                }
                ui.add_sized(
                    vec2(72., ui.spacing().interact_size.y),
                    Label::new(format!("{} / {}", position + 1, items.len())).halign(Align::Center),
                );
                if (ui.add_enabled(multiple, button("下一項")).clicked() || next) && multiple {
                    action = Some(self.show(items[(position + 1) % items.len()]));
                }
                ui.separator();
                if ui
                    .add_enabled(
                        self.doc.rows.iter().any(Row::interesting),
                        Button::selectable(!*all, "差異與覆核"),
                    )
                    .clicked()
                {
                    *all = false;
                    if !row.interesting()
                        && let Some(i) = self.doc.rows.iter().position(Row::interesting)
                    {
                        action = Some(self.show(i));
                    }
                }
                if ui.selectable_label(*all, "全部頁面").clicked() {
                    *all = true;
                }
                if ui
                    .add_enabled(stats.pending > 0, button("找待覆核"))
                    .clicked()
                {
                    let count = self.doc.rows.len();
                    if let Some(index) = (1..=count).map(|n| (self.index + n) % count).find(|&i| {
                        let link = self.doc.rows[i].link;
                        link.confidence.uncertain() && !verified.contains(&link.id)
                    }) {
                        action = Some(self.show(index));
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            ui.strong(row.label());
            ui.label(row.link.confidence.label());
            if row.link.confidence.uncertain() {
                let mut checked = verified.contains(&id);
                if ui.checkbox(&mut checked, "已覆核").changed() {
                    if checked {
                        verified.insert(id);
                    } else {
                        verified.remove(&id);
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        id.old.is_some() && self.correction.is_none(),
                        button("調整配對…"),
                    )
                    .on_disabled_hover_text("請先切換到原始頁面，再選擇新版本頁碼。")
                    .clicked()
                {
                    self.correction = Some(id.new.map_or(0, |i| i + 1));
                }
                if self.zoom.is_some() && ui.button("顯示全頁").clicked() {
                    self.zoom = None;
                }
            });
        });
        let height = (size.y - 280.).clamp(100., 710.);
        let width = ui.available_width() - navigation::WIDTH - ui.spacing().item_spacing.x;
        let mut pages = Rect::NOTHING;
        ui.scope(|ui| {
            ui.set_width(width);
            ui.columns(2, |columns| {
                for (side, col) in columns.iter_mut().enumerate() {
                    let number = [id.old, id.new][side]
                        .map_or_else(|| "無此頁".into(), |i| format!("第 {} 頁", i + 1));
                    let name = if side == 0 {
                        "原始文件"
                    } else {
                        "新版本"
                    };
                    let path = self.doc.path(side);
                    col.add(
                        Label::new(
                            RichText::new(format!("{name} · {number}　{}", file_name(path)))
                                .strong(),
                        )
                        .truncate(),
                    )
                    .on_hover_text(path.display().to_string());
                    pages = pages.union(panel(
                        col,
                        height,
                        &self.textures[side],
                        side,
                        row,
                        &mut self.zoom,
                    ));
                    // Keep the navigation row in place when the next pair has no text excerpt.
                    // Excerpts summarise the page and can describe a different region.
                    let caption = if row.diff.text && self.zoom.is_none() {
                        row.diff.excerpt[side].as_str()
                    } else if self.textures[side].is_none() {
                        if side == 0 {
                            "此頁只出現在新版本"
                        } else {
                            "此頁只出現在原始文件"
                        }
                    } else if self.zoom.is_some() {
                        if side == 0 {
                            "原檔 · 拖曳移動，再按一下還原"
                        } else {
                            "新檔 · ↑ ↓ 查看本頁差異"
                        }
                    } else if row.link.confidence.uncertain() {
                        "請核對配對頁碼及內容"
                    } else if row.diff.image {
                        if side == 0 {
                            "紅框標出原始內容"
                        } else {
                            "綠框標出新版本內容"
                        }
                    } else if row.diff.geometry {
                        "請核對頁面尺寸及方向"
                    } else {
                        "點選頁面可同步放大"
                    };
                    col.add(Label::new(caption).truncate())
                        .on_hover_text(caption);
                }
            });
        });
        let guide = navigation::Guide {
            rows: &self.doc.rows,
            items: &items,
            position,
            verified,
        };
        let target = ui
            .add_enabled_ui(
                navigating && action.is_none() && self.correction.is_none(),
                |ui| guide.show(ui, pages, &mut self.zoom, &mut self.navigation),
            )
            .inner;
        action.or_else(|| target.map(|index| self.show(index)))
    }
}

fn panel(
    ui: &mut Ui,
    height: f32,
    texture: &Option<TextureHandle>,
    side: usize,
    row: &Row,
    zoom: &mut Option<Pos2>,
) -> Rect {
    let colors = Palette::current(ui.ctx());
    let (area, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    let painter = ui.painter_at(area);
    painter.rect_filled(area, 4., colors.workspace);
    let Some(texture) = texture else {
        painter.text(
            area.center(),
            Align2::CENTER_CENTER,
            "無對應頁面",
            FontId::proportional(14.),
            colors.muted,
        );
        return area;
    };
    let scale = area.shrink(4.).size() / texture.size_vec2();
    let base = texture.size_vec2() * scale.x.min(scale.y);
    let size = if zoom.is_some() { base * 3. } else { base };
    let center = zoom.unwrap_or(pos2(0.5, 0.5));
    let rect = Rect::from_min_size(area.center() - center.to_vec2() * size, size);
    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
    painter.image(texture.id(), rect, whole, Color32::WHITE);
    let color = if side == 0 {
        Color32::from_rgb(205, 36, 36)
    } else {
        Color32::from_rgb(0, 116, 93)
    };
    let frame = |bounds: Rect| {
        let bounds = Rect::from_min_max(
            rect.min + bounds.min.to_vec2() * size,
            rect.min + bounds.max.to_vec2() * size,
        );
        painter.rect_stroke(
            bounds.expand(1.),
            1.,
            Stroke::new(4_f32, Color32::WHITE),
            StrokeKind::Middle,
        );
        painter.rect_stroke(
            bounds.expand(1.),
            1.,
            Stroke::new(2_f32, color),
            StrokeKind::Middle,
        );
    };
    if row.link.id.old.is_none() || row.link.id.new.is_none() || row.diff.geometry {
        frame(whole);
    }
    for bounds in &row.diff.areas[side] {
        frame(*bounds);
    }
    if response.clicked()
        && let Some(point) = response.interact_pointer_pos()
    {
        *zoom = if zoom.is_some() {
            None
        } else {
            Some(whole.clamp(((point - rect.min) / size).to_pos2()))
        };
        ui.ctx().request_repaint();
    } else if response.dragged()
        && let Some(center) = zoom
    {
        *center = whole.clamp(*center - response.drag_delta() / size);
        ui.ctx().request_repaint();
    }
    response
        .on_hover_cursor(if zoom.is_some() {
            CursorIcon::Grab
        } else {
            CursorIcon::ZoomIn
        })
        .on_hover_text("按一下同步放大或還原，放大後可拖曳查看細節。");
    area
}
