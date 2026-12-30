//! Per-tool PDF colours are independent of the application theme.
use super::*;
use crate::review::{self, Rgb};
use egui::ecolor::{hsv_from_rgb, rgb_from_hsv};

const STORAGE: &str = "rdf.tool-colors.v1";
const MARKERS: [(&str, Rgb); 6] = [
    ("黃色", review::YELLOW),
    ("橙色", [255, 149, 56]),
    ("粉紅色", [255, 106, 168]),
    ("綠色", [70, 222, 129]),
    ("天藍色", [55, 190, 255]),
    ("紫色", [174, 126, 255]),
];
const PENS: [(&str, Rgb); 6] = [
    ("黑色", [0, 0, 0]),
    ("藍色", review::BLUE),
    ("紅色", review::RED),
    ("綠色", [0, 136, 87]),
    ("紫色", [128, 65, 204]),
    ("橙色", [222, 92, 11]),
];

pub(super) fn rgb([r, g, b]: Rgb) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub(super) fn color_name(color: Rgb) -> String {
    MARKERS
        .iter()
        .chain(PENS.iter())
        .chain([("墨藍色", review::INK)].iter())
        .find_map(|(label, value)| (*value == color).then(|| (*label).to_owned()))
        .unwrap_or_else(|| format_hex(color))
}

fn format_hex([r, g, b]: Rgb) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn from_hex(text: &str) -> Option<Rgb> {
    let trimmed = text.trim();
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

#[derive(Clone, Copy)]
pub(super) enum Swatches {
    Marker,
    Pen,
    Ink,
    Text,
}

impl Swatches {
    fn colors(self) -> [(&'static str, Rgb); 6] {
        let mut result = PENS;
        match self {
            Self::Marker => return MARKERS,
            Self::Pen => (),
            // Keep the original blue pen and the four text presets.
            Self::Ink => result[1].1 = review::INK,
            Self::Text => {
                result[1].1 = [17, 68, 166];
                result[2].1 = [180, 37, 46];
                result[3].1 = [0, 111, 90];
            }
        }
        result
    }
}

pub(super) struct ToolColors {
    pub highlight: Rgb,
    pub underline: Rgb,
    pub strike: Rgb,
    pub ink: Rgb,
    pub rect: Rgb,
    pub ellipse: Rgb,
    pub note: Rgb,
}

impl Default for ToolColors {
    fn default() -> Self {
        Self {
            highlight: review::YELLOW,
            underline: review::BLUE,
            strike: review::RED,
            ink: review::INK,
            rect: review::BLUE,
            ellipse: review::BLUE,
            note: review::YELLOW,
        }
    }
}

impl ToolColors {
    pub fn markup(&self, kind: Markup) -> Rgb {
        match kind {
            Markup::Highlight => self.highlight,
            Markup::Underline => self.underline,
            Markup::Strikeout => self.strike,
        }
    }

    pub fn shape(&self, shape: Outline) -> Rgb {
        match shape {
            Outline::Rectangle => self.rect,
            Outline::Ellipse => self.ellipse,
        }
    }

    fn encode(&self, text: Rgb) -> String {
        [
            self.highlight,
            self.underline,
            self.strike,
            self.ink,
            self.rect,
            self.ellipse,
            self.note,
            text,
        ]
        .map(format_hex)
        .join(" ")
    }

    fn decode(source: &str) -> Option<(Self, Rgb)> {
        let [highlight, underline, strike, ink, rect, ellipse, note, text]: [Rgb; 8] = source
            .split_whitespace()
            .map(from_hex)
            .collect::<Option<Vec<_>>>()?
            .try_into()
            .ok()?;
        Some((
            Self {
                highlight,
                underline,
                strike,
                ink,
                rect,
                ellipse,
                note,
            },
            text,
        ))
    }
}

impl Reader {
    pub(super) fn load_colors(&mut self, storage: Option<&dyn eframe::Storage>) {
        if self.capture.is_none()
            && let Some(value) = storage.and_then(|s| s.get_string(STORAGE))
            && let Some((tools, text)) = ToolColors::decode(&value)
        {
            self.paint = tools;
            self.text_style.color = text;
        }
    }

    pub(super) fn save_colors(&self, storage: &mut dyn eframe::Storage) {
        if self.capture.is_none() {
            storage.set_string(STORAGE, self.paint.encode(self.text_style.color));
        }
    }

    pub(super) fn tool_palette(&mut self, ui: &mut Ui) {
        use Swatches::*;
        let (label, palette, color) = match self.tool {
            PageTool::Markup(Markup::Underline) => ("底線顏色", Pen, &mut self.paint.underline),
            PageTool::Markup(Markup::Strikeout) => ("刪除線顏色", Pen, &mut self.paint.strike),
            PageTool::Ink => ("手寫顏色", Ink, &mut self.paint.ink),
            PageTool::Shape(Outline::Rectangle) => ("方框顏色", Pen, &mut self.paint.rect),
            PageTool::Shape(Outline::Ellipse) => ("橢圓顏色", Pen, &mut self.paint.ellipse),
            PageTool::Text => ("文字顏色", Text, &mut self.text_style.color),
            PageTool::Comment => ("註解顏色", Marker, &mut self.paint.note),
            PageTool::Select | PageTool::Markup(Markup::Highlight) => {
                ("螢光筆顏色", Marker, &mut self.paint.highlight)
            }
            _ => return,
        };
        ui.add_enabled_ui(!self.busy, |ui| {
            choose(ui, label, palette, color);
        });
    }

    pub(super) fn markup_menu(&mut self, ui: &mut Ui) {
        ui.separator();
        ui.add_enabled_ui(!self.busy, |ui| {
            for (kind, name) in editor::MARKUP_TOOLS {
                let (palette, color) = match kind {
                    Markup::Highlight => (Swatches::Marker, &mut self.paint.highlight),
                    Markup::Underline => (Swatches::Pen, &mut self.paint.underline),
                    Markup::Strikeout => (Swatches::Pen, &mut self.paint.strike),
                };
                let mut apply = false;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.;
                    let action = ui.add_sized(vec2(64., 26.), Button::new(name));
                    let center = action.rect.center_bottom() - vec2(0., 2.);
                    let half = vec2(12., 0.);
                    ui.painter().line_segment(
                        [center - half, center + half],
                        Stroke::new(2.0_f32, rgb(*color)),
                    );
                    apply = action.clicked();
                    if let Some(picked) = choices(ui, palette, Some(*color)) {
                        *color = picked;
                        apply = true;
                    }
                });
                if apply {
                    self.mark_selection(kind);
                    ui.close();
                    break;
                }
            }
        });
    }

    pub(super) fn recolor(&mut self, index: usize, color: Rgb) {
        if self.access().edit
            && self.request(Request::Edit(self.page, Edit::Recolor { index, color }))
        {
            self.recoloring = Some(index);
        }
    }
}

pub(super) fn choose(ui: &mut Ui, label: &str, palette: Swatches, color: &mut Rgb) {
    if let Some(value) = picker(ui, label, palette, Some(*color)) {
        *color = value;
    }
}

pub(super) fn picker(
    ui: &mut Ui,
    label: &str,
    palette: Swatches,
    color: Option<Rgb>,
) -> Option<Rgb> {
    let mut picked = None;
    let current = color.unwrap_or(palette.colors()[0].1);
    ui.push_id(label, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).size(14.));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let more = ui.button("自訂").on_hover_text(color.map_or_else(
                    || "自訂顏色".to_owned(),
                    |c| format!("自訂顏色 · {}", format_hex(c)),
                ));
                let center = ui
                    .allocate_exact_size(Vec2::splat(16.), Sense::hover())
                    .0
                    .center();
                ui.painter().circle(
                    center,
                    7.,
                    color.map_or(Color32::TRANSPARENT, rgb),
                    Stroke::new(1.0_f32, ui.visuals().weak_text_color()),
                );
                picked = custom_popup(&more, current);
            });
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            picked = picked.or(choices(ui, palette, color));
        });
    });
    picked.filter(|value| Some(*value) != color)
}

fn choices(ui: &mut Ui, palette: Swatches, selected: Option<Rgb>) -> Option<Rgb> {
    let mut picked = None;
    for (name, value) in palette.colors() {
        if swatch(ui, name, value, Some(value) == selected) {
            picked = Some(value);
        }
    }
    picked
}

fn swatch(ui: &mut Ui, name: &str, value: Rgb, selected: bool) -> bool {
    let (area, response) = ui.allocate_exact_size(Vec2::splat(26.), Sense::click());
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), selected, name));
    let center = area.center();
    let colors = Palette::current(ui.ctx());
    let border = if response.has_focus() || response.hovered() || selected {
        Stroke::new(1.8_f32, colors.accent)
    } else {
        Stroke::new(1.0_f32, colors.border)
    };
    let p = ui.painter();
    p.circle(center, 12., rgb(value), border);
    if selected {
        let [r, g, b] = crate::review::device_rgb(value).map(|v| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        let tick = if 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.18 {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
        p.line(
            vec![
                center + vec2(-5., 0.),
                center + vec2(-1., 4.),
                center + vec2(6., -4.),
            ],
            Stroke::new(2.0_f32, tick),
        );
    }
    response
        .on_hover_text(format!("{name} · {}", format_hex(value)))
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
}

#[derive(Clone)]
struct Draft {
    hsv: (f32, f32, f32),
    code: String,
}

impl Draft {
    fn new(value: Rgb) -> Self {
        Self {
            hsv: hsv_from_rgb(review::device_rgb(value)),
            code: format_hex(value),
        }
    }
}

fn custom_popup(response: &Response, color: Rgb) -> Option<Rgb> {
    let mut picked = None;
    let id = response.id.with("custom-pdf-color");
    if response.clicked() {
        response
            .ctx
            .data_mut(|d| d.insert_temp(id, Draft::new(color)));
    }
    Popup::from_toggle_button_response(response)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .width(222.)
        .show(|ui| {
            ui.set_width(216.);
            ui.strong("自訂顏色");
            let mut draft = ui
                .data(|d| d.get_temp::<Draft>(id))
                .unwrap_or_else(|| Draft::new(color));
            let (h, s, v) = draft.hsv;
            let tone = spectrum(ui, 112., pos2(s, 1. - v), |x, y| (h, x, 1. - y));
            let hue = spectrum(ui, 18., pos2(h, 0.5), |x, _| (x, 1., 1.));
            if tone.is_some() || hue.is_some() {
                if let Some(p) = tone {
                    draft.hsv.1 = p.x;
                    draft.hsv.2 = 1. - p.y;
                }
                if let Some(p) = hue {
                    draft.hsv.0 = p.x;
                }
                draft.code = format_hex(rgb_from_hsv(draft.hsv).map(|v| (255. * v).round() as u8));
            }
            let mut enter = false;
            ui.horizontal(|ui| {
                let label = ui.label("HEX");
                let input = ui
                    .add(
                        TextEdit::singleline(&mut draft.code)
                            .desired_width(106.)
                            .char_limit(32),
                    )
                    .labelled_by(label.id);
                if input.changed()
                    && let Some(value) = from_hex(&draft.code)
                {
                    draft.hsv = hsv_from_rgb(review::device_rgb(value));
                }
                enter = input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let rect = ui.allocate_exact_size(vec2(44., 24.), Sense::hover()).0;
                ui.painter()
                    .rect_filled(rect, 4., rgb(from_hex(&draft.code).unwrap_or(color)));
                ui.painter().rect_stroke(
                    rect,
                    4.,
                    Stroke::new(1.0_f32, ui.visuals().weak_text_color()),
                    StrokeKind::Inside,
                );
            });
            let chosen = from_hex(&draft.code);
            let colors = Palette::current(ui.ctx());
            if chosen.is_none() {
                ui.colored_label(colors.error, "請輸入六位色碼，例如 #36B78C");
            }
            ui.horizontal(|ui| {
                if (ui
                    .add_enabled(chosen.is_some(), primary("使用顏色", colors))
                    .clicked()
                    || enter)
                    && let Some(value) = chosen
                {
                    picked = Some(value);
                    ui.close();
                }
                if ui.button("取消").clicked() {
                    ui.close();
                }
            });
            ui.data_mut(|d| d.insert_temp(id, draft));
        });
    picked
}

fn spectrum(
    ui: &mut Ui,
    height: f32,
    mark: Pos2,
    hsv: impl Fn(f32, f32) -> (f32, f32, f32),
) -> Option<Pos2> {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    let mut mesh = Mesh::default();
    let rows = if height > 20. { 10 } else { 1 };
    for y in 0..=rows {
        for x in 0..=18 {
            let u = x as f32 / 18.;
            let v = y as f32 / rows as f32;
            let c = rgb_from_hsv(hsv(u, v)).map(|n| (n * 255.).round() as u8);
            mesh.colored_vertex(rect.lerp_inside(vec2(u, v)), rgb(c));
            if x > 0 && y > 0 {
                let i = y * 19 + x;
                mesh.add_triangle(i - 20, i - 19, i);
                mesh.add_triangle(i - 20, i, i - 1);
            }
        }
    }
    let p = ui.painter();
    p.add(Shape::mesh(mesh));
    let center = rect.lerp_inside(mark.to_vec2());
    p.circle_stroke(center, 5., Stroke::new(3.0_f32, Color32::BLACK));
    p.circle_stroke(center, 5., Stroke::new(1.6_f32, Color32::WHITE));
    let point = response
        .on_hover_cursor(CursorIcon::Crosshair)
        .interact_pointer_pos()?;
    Some(
        ((point - rect.min) / rect.size())
            .clamp(Vec2::ZERO, Vec2::splat(1.))
            .to_pos2(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn custom_rgb_roundtrips_without_changing_the_other_tools() {
        assert_eq!(from_hex(" #64CaFF "), Some([100, 202, 255]));
        assert_eq!(from_hex("ff0099"), Some([255, 0, 153]));
        for bad in ["00", "#GGFFFF", "+12345", "123456FF", "0000字"] {
            assert_eq!(from_hex(bad), None);
        }
        let colors = ToolColors {
            highlight: [8, 162, 193],
            ink: [225, 101, 3],
            ..Default::default()
        };
        let stored = colors.encode([4, 7, 12]);
        let (result, text) = ToolColors::decode(&stored).unwrap();
        assert_eq!(result.encode(text), stored);
        assert_eq!(result.markup(Markup::Highlight), [8, 162, 193]);
        assert_eq!(result.ink, [225, 101, 3]);
        assert_eq!(result.shape(Outline::Ellipse), review::BLUE);
        assert!(ToolColors::decode("#fff").is_none());
    }
}
