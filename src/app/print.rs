//! Print previews are cancellable background jobs. The dialog only holds
//! one sheet texture and invalidates it on any layout or page change.
use super::*;
#[cfg(test)]
mod tests;
use crate::{
    job::Job,
    paper::Paper,
    printing::{Mode, Preview, Settings, Sides},
};

const UNIT: Rect = Rect {
    min: Pos2::ZERO,
    max: Pos2::new(1., 1.),
};

struct Sheet {
    texture: TextureHandle,
    count: usize,
    description: String,
    pages: Vec<Option<i32>>,
    page_frame: Option<Rect>,
}

pub(super) struct Dialog {
    settings: Settings,
    index: usize,
    pending: Option<Job>,
    sheet: Option<Sheet>,
    error: Option<String>,
    selecting: bool,
    anchor: Option<Pos2>,
}

impl Drop for Dialog {
    fn drop(&mut self) {
        if let Some(job) = &self.pending {
            job.cancel();
        }
    }
}

impl Dialog {
    fn new(count: i32) -> Self {
        Self {
            settings: Settings::all(count),
            index: 0,
            pending: None,
            sheet: None,
            error: None,
            selecting: false,
            anchor: None,
        }
    }

    fn invalidate(&mut self) {
        if let Some(job) = self.pending.take() {
            job.cancel();
        }
        self.sheet = None;
        self.error = None;
        self.anchor = None;
    }

    pub(super) fn receive(&mut self, ctx: &Context, result: anyhow::Result<Box<Preview>>) {
        self.pending = None;
        match result {
            Ok(image) => {
                self.index = image.index;
                self.sheet = Some(Sheet {
                    texture: ctx.load_texture("print-sheet", image.image, TextureOptions::LINEAR),
                    count: image.count,
                    description: image.description,
                    pages: image.pages,
                    page_frame: image.page_frame,
                });
            }
            Err(error) => self.error = Some(format!("{error:#}")),
        }
    }

    fn modes(&mut self, ui: &mut Ui, current: i32) {
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 4. * ui.spacing().item_spacing.x) / 5.;
            for (label, mode) in [
                ("一般", Mode::Single),
                (
                    "每張多頁",
                    Mode::Multiple {
                        per_sheet: 2,
                        vertical: false,
                        reverse: false,
                    },
                ),
                (
                    "書冊",
                    Mode::Booklet {
                        right_binding: false,
                        sides: Sides::Both,
                        flip_long_edge: false,
                    },
                ),
                (
                    "海報分頁",
                    Mode::Poster {
                        scale_percent: 150,
                        overlap_mm: 5.,
                    },
                ),
                (
                    "選取區",
                    Mode::Region {
                        page: current,
                        area: UNIT,
                    },
                ),
            ] {
                let active =
                    std::mem::discriminant(&mode) == std::mem::discriminant(&self.settings.mode);
                if ui
                    .add_sized([width, 32.], Button::selectable(active, label))
                    .clicked()
                    && !active
                {
                    self.settings.mode = mode;
                    self.selecting = matches!(mode, Mode::Region { .. });
                }
            }
        });
    }

    fn controls(&mut self, ui: &mut Ui, count: i32, current: i32, colors: Palette) {
        let options = &mut self.settings;
        ui.strong("列印範圍");
        if let Mode::Region { page, area } = &mut options.mode {
            ui.horizontal(|ui| {
                ui.label("第");
                if page_number(ui, page, count).changed() {
                    *area = UNIT;
                    self.selecting = true;
                }
                ui.label("頁");
            });
            if self.selecting {
                ui.label("在預覽頁面上拖曳框選要列印的區域。");
            } else if ui.button("重新框選").clicked() {
                *area = UNIT;
                self.selecting = true;
            }
        } else {
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(options.first == 0 && options.last == count - 1, "全部")
                    .clicked()
                {
                    options.first = 0;
                    options.last = count - 1;
                }
                if ui
                    .selectable_label(
                        options.first == current && options.last == current && count > 1,
                        "目前頁",
                    )
                    .clicked()
                {
                    options.first = current;
                    options.last = current;
                }
            });
            ui.horizontal(|ui| {
                if page_number(ui, &mut options.first, count).changed() {
                    options.last = options.last.max(options.first);
                }
                ui.label("至");
                if page_number(ui, &mut options.last, count).changed() {
                    options.first = options.first.min(options.last);
                }
                ui.label("頁");
            });
        }
        ui.separator();
        match &mut options.mode {
            Mode::Single | Mode::Region { .. } => {}
            Mode::Multiple {
                per_sheet,
                vertical,
                reverse,
            } => {
                ui.strong("每張頁數");
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.;
                    for n in [2, 4, 6, 9, 16] {
                        ui.selectable_value(per_sheet, n, n.to_string());
                    }
                });
                check_option(ui, true, vertical, "先直排，再橫排", colors);
                check_option(ui, true, reverse, "從右至左", colors);
                ui.separator();
            }
            Mode::Booklet {
                right_binding,
                sides,
                flip_long_edge,
            } => {
                ui.strong("書冊裝訂");
                ui.horizontal(|ui| {
                    ui.selectable_value(right_binding, false, "左側");
                    ui.selectable_value(right_binding, true, "右側");
                });
                ui.horizontal(|ui| {
                    ui.selectable_value(sides, Sides::Both, "雙面");
                    ui.selectable_value(sides, Sides::Fronts, "正面");
                    ui.selectable_value(sides, Sides::Backs, "背面");
                });
                ui.horizontal(|ui| {
                    ui.selectable_value(flip_long_edge, false, "短邊翻頁");
                    ui.selectable_value(flip_long_edge, true, "長邊翻頁");
                });
                let hint = if *sides == Sides::Both {
                    "在印表機內容選擇雙面列印及相同翻頁邊。"
                } else {
                    "手動雙面請按紙張順序放回，再印另一面。"
                };
                ui.label(RichText::new(hint).size(14.).color(colors.muted));
                ui.separator();
            }
            Mode::Poster {
                scale_percent,
                overlap_mm,
            } => {
                ui.strong("海報拼接");
                ui.horizontal(|ui| {
                    ui.label("比例");
                    ui.add(DragValue::new(scale_percent).range(10..=1000).suffix("%"));
                });
                ui.horizontal(|ui| {
                    ui.label("重疊");
                    ui.add(
                        DragValue::new(overlap_mm)
                            .range(0.0..=100.)
                            .speed(0.5)
                            .suffix(" mm"),
                    );
                });
                ui.label(
                    RichText::new("請在印表機選擇相同紙張，列印原始比例。")
                        .size(14.)
                        .color(colors.muted),
                );
                ui.separator();
            }
        }
        ui.strong("紙張");
        let booklet = matches!(options.mode, Mode::Booklet { .. });
        let paper = &mut options.paper;
        ui.horizontal(|ui| {
            ComboBox::from_id_salt("print-paper")
                .selected_text(paper.preset().unwrap_or("自訂"))
                .width(75.)
                .show_ui(ui, |ui| {
                    for (name, w, h) in Paper::PRESETS {
                        if ui
                            .selectable_label(paper.preset() == Some(name), name)
                            .clicked()
                        {
                            let landscape = paper.landscape();
                            paper.width_mm = w;
                            paper.height_mm = h;
                            paper.set_landscape(landscape);
                        }
                    }
                });
            if booklet {
                ui.label("橫向");
            } else {
                for (horizontal, label) in [(false, "直向"), (true, "橫向")] {
                    if ui
                        .selectable_label(paper.landscape() == horizontal, label)
                        .clicked()
                    {
                        paper.set_landscape(horizontal);
                    }
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("留白");
            ui.add(
                DragValue::new(&mut options.margin_mm)
                    .range(0.0..=70.0)
                    .speed(0.5)
                    .suffix(" mm"),
            );
        });
        if !self.selecting && !matches!(options.mode, Mode::Poster { .. }) {
            check_option(
                ui,
                true,
                &mut options.auto_rotate,
                "自動旋轉以符合紙張",
                colors,
            );
        }
    }

    fn canvas(&mut self, ui: &mut Ui, size: Vec2, colors: Palette) {
        let (canvas, _) = ui.allocate_exact_size(vec2(size.x, size.y - 69.), Sense::hover());
        ui.painter().rect_filled(canvas, 7., colors.workspace);
        if let Some(error) = &self.error {
            let mut text = ui.new_child(UiBuilder::new().max_rect(canvas.shrink(18.)));
            text.colored_label(colors.error, error);
            return;
        }
        let Some(sheet) = &self.sheet else {
            ui.put(
                Rect::from_center_size(canvas.center(), Vec2::splat(24.)),
                Spinner::new(),
            );
            return;
        };
        let paper = scale_to(canvas.shrink(11.), sheet.texture.size_vec2());
        ui.painter().rect_filled(
            paper.translate(vec2(1., 2.)).expand(1.),
            2.,
            Color32::from_black_alpha(26),
        );
        ui.painter()
            .image(sheet.texture.id(), paper, UNIT, Color32::WHITE);
        if self.selecting
            && let Some(frame) = sheet.page_frame
        {
            let at = |p: Pos2| paper.min + paper.size() * p.to_vec2();
            let page = Rect::from_min_max(at(frame.min), at(frame.max));
            let drag = ui
                .interact(page, Id::new("print-region-drag"), Sense::drag())
                .on_hover_cursor(CursorIcon::Crosshair);
            ui.painter().rect_stroke(
                page,
                0.,
                Stroke::new(1.5_f32, colors.action),
                StrokeKind::Inside,
            );
            if drag.drag_started() {
                self.anchor = ui
                    .input(|i| i.pointer.press_origin())
                    .map(|p| page.clamp(p));
            }
            if let Some(from) = self.anchor
                && let Some(pointer) = ui.input(|i| i.pointer.latest_pos())
            {
                let area = Rect::from_two_pos(from, page.clamp(pointer));
                ui.painter()
                    .rect_filled(area, 0., colors.action.gamma_multiply(0.2));
                ui.painter().rect_stroke(
                    area,
                    0.,
                    Stroke::new(3.0_f32, Color32::WHITE),
                    StrokeKind::Inside,
                );
                ui.painter().rect_stroke(
                    area,
                    0.,
                    Stroke::new(1.5_f32, colors.action),
                    StrokeKind::Inside,
                );
                if drag.drag_stopped()
                    && area.size().min_elem() >= 3.
                    && let Mode::Region { area: selected, .. } = &mut self.settings.mode
                {
                    let map = |p: Pos2| UNIT.clamp(((p - page.min) / page.size()).to_pos2());
                    *selected = Rect::from_min_max(map(area.min), map(area.max));
                    self.selecting = false;
                }
            }
            if drag.drag_stopped() {
                self.anchor = None;
            }
        }
        ui.vertical_centered(|ui| {
            ui.add(
                Label::new(
                    RichText::new(&sheet.description)
                        .size(14.)
                        .color(colors.muted),
                )
                .truncate(),
            );
        });
        ui.horizontal(|ui| {
            ui.add_space(((size.x - 242.) * 0.5).max(0.));
            if ui.add_enabled(self.index > 0, button("上一面")).clicked() {
                self.index -= 1;
            }
            let mut value = self.index + 1;
            if ui
                .add(DragValue::new(&mut value).range(1..=sheet.count))
                .changed()
            {
                self.index = value - 1;
            }
            ui.label(format!("/ {}", sheet.count));
            if ui
                .add_enabled(self.index + 1 < sheet.count, button("下一面"))
                .clicked()
            {
                self.index += 1;
            }
        });
    }
}

fn page_number(ui: &mut Ui, page: &mut i32, count: i32) -> Response {
    let mut value = *page + 1;
    let response = ui.add(DragValue::new(&mut value).range(1..=count));
    if response.changed() {
        *page = value - 1;
    }
    response
}

impl Reader {
    pub(super) fn print(&mut self) {
        if self.busy || self.count() == 0 || self.redactions.is_some() {
            return;
        }
        if !self.access().print {
            self.error = Some("此文件禁止高品質列印".to_string());
            return;
        }
        self.error = None;
        self.printing = Some(Dialog::new(self.count()));
    }

    pub(super) fn print_dialog(&mut self, ctx: &Context) {
        let Some(mut state) = self.printing.take() else {
            return;
        };
        if self.count() == 0 || !self.access().print || self.redactions.is_some() {
            return;
        }
        let colors = Palette::current(ctx);
        let size = ctx.content_rect().size();
        let width = (size.x - 68.).clamp(448., 952.);
        let height = (size.y - 188.).clamp(225., 592.);
        let controls = if width < 690. { 220. } else { 260. };
        let mut cancel = false;
        let mut accept = false;
        let previous = (state.settings, state.selecting, state.index);
        let modal = Modal::new(Id::new("print-layout"))
            .frame(Frame::popup(&ctx.style()).inner_margin(15))
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.horizontal(|ui| {
                    ui.heading("列印預覽");
                    ui.label(RichText::new(format!("{} 頁", self.count())).color(colors.muted));
                });
                state.modes(ui, self.page);
                ui.add_space(4.);
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(controls, height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ScrollArea::vertical()
                                .id_salt("print-options")
                                .min_scrolled_height(height)
                                .max_height(height)
                                .auto_shrink([false, false])
                                .show(ui, |ui| state.controls(ui, self.count(), self.page, colors));
                        },
                    );
                    let area = vec2(ui.available_width(), height);
                    ui.allocate_ui_with_layout(area, Layout::top_down(Align::Min), |ui| {
                        state.canvas(ui, area, colors)
                    });
                });
                if previous.0 != state.settings || previous.1 != state.selecting {
                    state.index = 0;
                }
                if previous != (state.settings, state.selecting, state.index) {
                    state.invalidate();
                    self.error = None;
                    ctx.request_repaint();
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let hint = if let Some(error) = &self.error {
                        RichText::new(error).color(colors.error)
                    } else if state.selecting {
                        RichText::new("拖曳框選列印範圍").color(colors.accent)
                    } else if let Some(sheet) = &state.sheet {
                        let pages = sheet.pages.iter().flatten().count();
                        RichText::new(format!("共 {} 面 · 本面 {} 頁", sheet.count, pages))
                            .color(colors.muted)
                    } else {
                        RichText::new("")
                    };
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        accept = ui
                            .add_enabled(
                                state.sheet.is_some() && !state.selecting && !self.busy,
                                primary("列印…", colors).min_size(vec2(100., 33.)),
                            )
                            .clicked();
                        cancel = ui.add(button("取消").min_size(vec2(72., 33.))).clicked();
                        ui.add(Label::new(hint).truncate());
                    });
                });
            });
        if cancel || modal.should_close() {
            return;
        }
        if accept && let Some(sheet) = &state.sheet {
            let job = Job::default();
            if self.request(Request::PrintLayout {
                owner: self.window,
                settings: state.settings,
                job: job.clone(),
            }) {
                self.tools.job = Some((job, "正在列印", 1, sheet.count as i32));
            }
        } else if state.pending.is_none() && state.sheet.is_none() && state.error.is_none() {
            let job = Job::default();
            let mut settings = state.settings;
            if state.selecting {
                settings.auto_rotate = false;
            }
            if self.send(Request::PrintPreview {
                settings,
                index: state.index,
                edge: 1200,
                job: job.clone(),
            }) {
                state.pending = Some(job);
            } else {
                state.error = Some("無法建立列印預覽".into());
            }
        }
        self.printing = Some(state);
    }
}
