//! 100% maps a 72-point PDF inch to 96 logical screen pixels.
//! Raster density is applied separately when the page texture is requested.
use super::*;

const PRESETS: [u16; 14] = [
    10, 25, 50, 75, 100, 125, 150, 175, 200, 250, 300, 400, 600, 800,
];
const MIN: f32 = 0.1;
const MAX: f32 = 8.0;

#[derive(Default)]
pub(super) struct Controls {
    command: Option<Change>,
    text: String,
    editing: bool,
    dirty: bool,
    invalid: bool,
}

enum Change {
    By(f32),
    To(f32),
}

fn parse(text: &str) -> Option<f32> {
    let text = text.trim();
    let number = text.strip_suffix(['%', '％']).unwrap_or(text).trim_end();
    if !number.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
        return None;
    }
    let ratio = number.parse::<f32>().ok()? / 100.;
    (MIN..=MAX).contains(&ratio).then_some(ratio)
}

fn display(ratio: f32) -> String {
    let percent = (ratio * 1000.).round() * 0.1;
    if percent.fract() == 0. {
        format!("{percent:.0}%")
    } else {
        format!("{percent:.1}%")
    }
}

impl Reader {
    pub(super) fn zoom_by(&mut self, factor: f32) {
        self.zoom_controls.command = Some(Change::By(factor));
    }

    pub(super) fn zoom_to(&mut self, ratio: f32) {
        self.zoom_controls.command = Some(Change::To(ratio));
    }

    // Use page geometry from PDFium even on scans. Texture dimensions are
    // quantized and capped, so they cannot be used to compute magnification.
    pub(super) fn pdf_size(&self) -> Option<Vec2> {
        self.page_sizes
            .get(self.page as usize)
            .copied()
            .or_else(|| self.active_text().map(|text| text.size))
            .filter(|s| s.is_finite() && s.x > 0. && s.y > 0.)
    }

    pub(super) fn magnification(&self) -> Option<f32> {
        if self.fit == Fit::Percent {
            return Some(self.zoom);
        }
        let view = self.page_view.filter(|v| v.index == self.page)?;
        Some(view.bounds.width() / (self.pdf_size()?.x * POINT_SCALE))
    }

    // Resolve an absolute request in the canvas, after computing the previous
    // layout. This lets the same anchor math serve commands and gestures.
    pub(super) fn apply_zoom(&mut self, gesture: f32, before: f32) -> bool {
        let requested = match self.zoom_controls.command.take() {
            Some(Change::To(value)) => value,
            action => {
                let factor = if let Some(Change::By(step)) = action {
                    step
                } else {
                    gesture
                };
                if !factor.is_finite()
                    || factor <= 0.
                    || factor == 1.
                    || (factor < 1. && before <= MIN)
                    || (factor > 1. && before >= MAX)
                {
                    return false;
                }
                (before * factor).clamp(MIN, MAX)
            }
        };
        if !(MIN..=MAX).contains(&requested) {
            return false;
        }
        self.fit = Fit::Percent;
        self.zoom = requested;
        self.zoom_controls = Default::default();
        true
    }

    pub(super) fn zoom_requested(&self) -> bool {
        self.zoom_controls.command.is_some()
    }

    pub(super) fn zoom_id(&self) -> Id {
        Id::new(("pdf-zoom-percent", self.active_tab))
    }

    pub(super) fn cancel_zoom_entry(&mut self, ctx: &Context) -> bool {
        if self.zoom_controls.editing && ctx.input(|i| i.key_pressed(Key::Escape)) {
            ctx.memory_mut(|memory| memory.surrender_focus(self.zoom_id()));
            self.zoom_controls = Default::default();
            return true;
        }
        false
    }

    pub(super) fn zoom_toolbar(&mut self, ui: &mut Ui) {
        let ratio = self.magnification();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            let smaller = ui
                .add_enabled(ratio.is_none_or(|z| z > MIN), button("−"))
                .on_hover_text("縮小 · Ctrl+−");
            keyboard::named(&smaller, "縮小文件", "Ctrl+-");
            self.zoom_controls.entry(ui, self.zoom_id(), ratio);
            self.zoom_controls.presets(ui, ratio);
            if smaller.clicked() {
                self.zoom_by(0.8);
            }
            let larger = ui
                .add_enabled(ratio.is_none_or(|z| z < MAX), button("+"))
                .on_hover_text("放大 · Ctrl++");
            keyboard::named(&larger, "放大文件", "Ctrl++");
            if larger.clicked() {
                self.zoom_by(1.25);
            }
        });
    }

    pub(super) fn fit_buttons(&mut self, ui: &mut Ui, menu: bool) {
        let page = ui
            .selectable_label(self.fit == Fit::Page, "全頁")
            .on_hover_text("配合視窗顯示全頁 · Ctrl+0")
            .clicked();
        let width = ui
            .selectable_label(self.fit == Fit::Width, "頁寬")
            .on_hover_text("配合視窗寬度 · Ctrl+2")
            .clicked();
        if page {
            self.fit_page();
        } else if width {
            self.fit_width();
        } else {
            return;
        }
        if menu {
            ui.close();
        }
    }
}

impl Controls {
    fn entry(&mut self, ui: &mut Ui, id: Id, ratio: Option<f32>) {
        if !self.editing {
            self.text = ratio.map(display).unwrap_or_default();
        }
        let mut output = TextEdit::singleline(&mut self.text)
            .id(id)
            .desired_width(62.)
            .horizontal_align(Align::Center)
            .vertical_align(Align::Center)
            .margin(Margin::symmetric(4, 5))
            .char_limit(24)
            .hint_text("縮放")
            .show(ui);
        let response = output.response;
        response.widget_info(|| {
            let mut info = WidgetInfo::text_edit(true, &self.text, &self.text, "縮放百分比");
            info.label = Some("縮放百分比".to_owned());
            info
        });
        if response.changed() {
            self.dirty = true;
            self.invalid = false;
        }
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let cancel = ui.input(|i| i.key_pressed(Key::Escape));
        if self.editing && (response.lost_focus() || enter || cancel) {
            let ratio = parse(&self.text);
            self.invalid = self.dirty && enter && !cancel && ratio.is_none();
            if self.invalid {
                response.request_focus();
            } else {
                if self.dirty
                    && !cancel
                    && let Some(ratio) = ratio
                {
                    self.command = Some(Change::To(ratio));
                }
                response.surrender_focus();
                self.dirty = false;
                ui.ctx().request_repaint();
            }
        }
        self.editing = ui.memory(|memory| memory.has_focus(id));
        if response.gained_focus() || (self.invalid && enter) {
            output
                .state
                .cursor
                .set_char_range(Some(text::CCursorRange::select_all(&output.galley)));
            output.state.store(ui.ctx(), response.id);
        }
        if self.invalid {
            let color = Palette::current(ui.ctx()).error;
            ui.painter()
                .rect_stroke(response.rect, 3., (1.5, color), StrokeKind::Inside);
            Tooltip::for_widget(&response).show(|ui| {
                ui.colored_label(color, "請輸入 10% 至 800% 之間的數值");
            });
        } else {
            response.on_hover_text("輸入百分比後按 Enter · 100% 為原始大小 · Ctrl+1");
        }
    }

    fn presets(&mut self, ui: &mut Ui, ratio: Option<f32>) {
        let response = ui
            .add_sized([24., 29.], button(""))
            .on_hover_text("常用縮放比例");
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "常用縮放比例"));
        let center = response.rect.center();
        ui.painter().add(Shape::line(
            vec![
                center + vec2(-4., -2.),
                center + vec2(0., 2.),
                center + vec2(4., -2.),
            ],
            Stroke::new(1.5_f32, ui.visuals().text_color()),
        ));
        Popup::menu(&response).show(|ui| {
            ui.spacing_mut().item_spacing = vec2(4., 3.);
            ui.label(
                RichText::new("縮放比例")
                    .small()
                    .color(Palette::current(ui.ctx()).muted),
            );
            Grid::new("pdf-zoom-presets")
                .num_columns(2)
                .spacing([4., 3.])
                .show(ui, |ui| {
                    for row in PRESETS.chunks(2) {
                        for &percent in row {
                            let value = f32::from(percent) / 100.;
                            let selected = ratio.is_some_and(|v| (v - value).abs() < 0.0001);
                            if ui
                                .add_sized(
                                    [65., 27.],
                                    Button::selectable(selected, format!("{percent}%")),
                                )
                                .clicked()
                            {
                                self.command = Some(Change::To(value));
                                ui.close();
                            }
                        }
                        ui.end_row();
                    }
                });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_and_custom_percentages() {
        for n in PRESETS {
            let ratio = n as f32 / 100.;
            assert_eq!(parse(&display(ratio)), Some(ratio));
            assert_eq!(parse(&n.to_string()), Some(ratio));
        }
        for text in ["137.5", " 137.5 % ", "137.5％"] {
            assert_eq!(parse(text), Some(1.375));
        }
        for text in [
            "", "%", "12%3", "100%%", "NaN", "inf", "-75", "1e2", "800.1", "9.99", "1.2.3",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
