//! Scope and settings are part of the draft, never shared across tabs.
use super::*;
use crate::placed_text::paragraph::{Alignment, Change, Group, join_lines};

pub(super) struct Draft {
    group: Group,
    pub enabled: bool,
    joined: bool,
    offset: usize,
    alternate: Option<String>,
    width: f32,
    leading: f32,
    alignment: Alignment,
    pub preview: Option<(TextureHandle, usize)>,
}

impl Draft {
    pub fn for_object(page: &PageText, object: usize) -> Option<Box<Self>> {
        let group = Group::at(&page.runs, object)?;
        Some(Box::new(Self {
            width: group.width,
            leading: group.leading,
            offset: object - group.start,
            alternate: None,
            alignment: group.alignment,
            group,
            enabled: false,
            joined: false,
            preview: None,
        }))
    }

    fn switch_scope(&mut self, value: &mut String) {
        // The first expansion includes any correction made in quick mode.
        // Subsequent switches keep both drafts intact until apply or cancel.
        let other = self.alternate.get_or_insert_with(|| {
            let mut rows = self.group.originals.clone();
            rows[self.offset].clone_from(value);
            join_lines(&rows)
        });
        std::mem::swap(value, other);
    }

    pub fn controls(
        &mut self,
        ui: &mut Ui,
        value: &mut String,
        focus: &mut bool,
        colors: Palette,
    ) -> bool {
        let mut changed = false;
        let count = self.group.originals.len();
        ui.horizontal(|ui| {
            let quick = ui
                .add_enabled(
                    !self.joined && !value.contains(['\n', '\r']),
                    Button::selectable(!self.enabled, "單行"),
                )
                .on_disabled_hover_text("請先取消合併相鄰行，並移除手動換行");
            let multi = ui.selectable_label(self.enabled, "段落");
            if quick.clicked() || multi.clicked() {
                self.enabled = multi.clicked();
                *focus = true;
                changed = true;
            }
            ui.separator();
            let font = self
                .group
                .font
                .split_once('+')
                .map_or(self.group.font.as_str(), |(_, name)| name);
            ui.add(
                Label::new(
                    RichText::new(format!("{}  ·  {:.1} pt", font, self.group.height))
                        .color(colors.muted),
                )
                .truncate(),
            );
        });
        if self.enabled {
            if count > 1
                && check_option(
                    ui,
                    true,
                    &mut self.joined,
                    format!("一併編輯相鄰的 {count} 行"),
                    colors,
                )
                .on_hover_text("合併原有換行，依欄寬排版。切換範圍時會保留兩份草稿。")
                .changed()
            {
                self.switch_scope(value);
                *focus = true;
                changed = true;
            }
            ui.horizontal(|ui| {
                ui.label("對齊");
                for (align, title) in Alignment::ALL {
                    changed |= ui
                        .selectable_value(&mut self.alignment, align, title)
                        .changed();
                }
            });
            ui.horizontal(|ui| {
                let label = ui.label("欄寬");
                changed |= ui
                    .add(
                        DragValue::new(&mut self.width)
                            .speed(1.)
                            .range(1.0..=14400.)
                            .max_decimals(1)
                            .suffix(" pt"),
                    )
                    .labelled_by(label.id)
                    .changed();
                ui.separator();
                let label = ui.label("行距");
                changed |= ui
                    .add(
                        DragValue::new(&mut self.leading)
                            .speed(0.01)
                            .range(1.0..=3.)
                            .fixed_decimals(2)
                            .suffix(" 倍"),
                    )
                    .labelled_by(label.id)
                    .changed();
                if ui
                    .button("重設")
                    .on_hover_text("恢復原有對齊、建議欄寬及行距")
                    .clicked()
                {
                    self.width = self.group.width;
                    self.leading = self.group.leading;
                    self.alignment = self.group.alignment;
                    changed = true;
                }
            });
        }
        changed
    }

    pub fn change(&self, object: usize, original: &str, text: String, local_font: bool) -> Change {
        let (start, originals) = if self.joined {
            (self.group.start, self.group.originals.clone())
        } else {
            (object, vec![original.to_owned()])
        };
        Change {
            start,
            originals,
            text,
            width: self.width,
            leading: self.leading,
            alignment: self.alignment,
            source: self.group.alignment,
            local_font,
        }
    }

    pub fn show_preview(&self, ui: &mut Ui, colors: Palette) {
        if let Some((texture, rows)) = &self.preview {
            ui.label(RichText::new(format!("排版預覽  ·  {rows} 行")).color(colors.muted));
            let size = texture.size_vec2();
            let height = match ui.ctx().content_rect().height() {
                h if h < 570. => (h - 359.).clamp(80., 155.),
                h => (h - 452.).clamp(104., 196.),
            };
            let width_scale = (ui.available_width() / size.x).min(1.);
            let target = if *rows <= 3 {
                width_scale.min((height / size.y).max(0.65 * width_scale))
            } else {
                width_scale
            };
            ScrollArea::vertical()
                .id_salt("paragraph_preview")
                .max_height(height)
                .show(ui, |ui| {
                    ui.add(
                        egui::Image::new((texture.id(), size * target))
                            .alt_text(format!("段落排版預覽，{rows} 行"))
                            .corner_radius(3.),
                    );
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expanding_a_mid_paragraph_correction_keeps_both_drafts() {
        let group = Group {
            start: 8,
            originals: vec!["Start".into(), "Old".into(), "End".into()],
            width: 150.,
            leading: 1.3,
            font: "Helvetica".into(),
            alignment: Alignment::Left,
            height: 14.,
        };
        let mut draft = Draft {
            group,
            enabled: true,
            joined: true,
            offset: 1,
            alternate: None,
            width: 150.,
            leading: 1.3,
            alignment: Alignment::Left,
            preview: None,
        };
        let mut value = "Corrected".to_owned();
        draft.switch_scope(&mut value);
        assert_eq!(value, "Start Corrected End");
        value.push('!');
        draft.switch_scope(&mut value);
        assert_eq!(value, "Corrected");
        draft.switch_scope(&mut value);
        assert_eq!(value, "Start Corrected End!");
    }
}
