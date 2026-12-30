//! Review suggestions in the context of the current PDF page. No edits are
//! sent to the worker until the user explicitly applies this plan.
use super::*;
use crate::form_design::{
    Kind,
    advanced::{self, Mode, Plan, Preview, Rule},
};

#[cfg(test)]
mod tests;

pub(super) struct Dialog {
    plan: Plan,
    original: Plan,
    image: TextureHandle,
    index: usize,
    preview_only: bool,
    report: bool,
    reveal: bool,
}

enum Action {
    Idle,
    Apply,
    Cancel,
}

// Keep the entire badge outside the paper. A dense row may have more
// fields than fit in the two margins. Reserve the active field's slot
// first, and keep every identifier in the list and field tooltip.
fn preview_layout(rect: Rect, plan: &Plan, active: usize) -> (Rect, f32, Vec<Option<Pos2>>) {
    let radius = if plan.rows.len() >= 100 { 11. } else { 8. };
    let inset = radius + 5.;
    let space = rect.shrink2(vec2(2. * inset, inset));
    let scale = (space.size() / plan.size).min_elem();
    let area = Rect::from_center_size(rect.center(), plan.size * scale);
    let mut badges = vec![None; plan.rows.len()];
    for index in std::iter::once(active).chain((0..plan.rows.len()).filter(|&i| i != active)) {
        let Some(row) = plan.rows.get(index) else {
            continue;
        };
        let center = row.bounds.center();
        let mut sides = [area.left() - inset, area.right() + inset];
        if center.x > 0.5 {
            sides.reverse();
        }
        let y = area.top() + center.y.clamp(0., 1.) * area.height();
        badges[index] = sides.into_iter().map(|x| pos2(x, y)).find(|p| {
            badges
                .iter()
                .flatten()
                .all(|other| p.distance(*other) >= 2. * radius + 2.)
        });
    }
    (area, radius, badges)
}

fn checkbox_colors(ui: &mut Ui, colors: Palette) {
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.inactive.bg_fill = colors.surface;
    widgets.inactive.bg_stroke = Stroke::new(1.5_f32, colors.muted);
    widgets.inactive.fg_stroke = Stroke::new(2_f32, colors.accent);
    for state in [&mut widgets.hovered, &mut widgets.active] {
        state.bg_fill = colors.selection;
        state.bg_stroke = Stroke::new(2_f32, colors.accent);
        state.fg_stroke = Stroke::new(2_f32, colors.accent);
    }
}

fn form_checkbox(
    ui: &mut Ui,
    enabled: bool,
    checked: &mut bool,
    text: &str,
    colors: Palette,
) -> Response {
    // Use egui's real checkbox to retain keyboard activation, focus and
    // accessibility semantics. Restrict the contrast change to this control.
    ui.scope(|ui| {
        checkbox_colors(ui, colors);
        let control = if text.is_empty() {
            Checkbox::without_text(checked)
        } else {
            Checkbox::new(checked, text)
        };
        ui.add_enabled(enabled, control)
    })
    .inner
}

fn existing_mark(ui: &mut Ui, colors: Palette) {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::splat(ui.spacing().interact_size.y), Sense::hover());
    let center = rect.center();
    ui.painter().circle_filled(center, 8., colors.accent);
    ui.painter().add(Shape::line(
        vec![
            center + vec2(-4., 0.),
            center + vec2(-1., 3.),
            center + vec2(4., -3.),
        ],
        Stroke::new(1.9_f32, colors.surface),
    ));
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, ui.is_enabled(), "現有欄位"));
    response.on_hover_text("現有欄位會保留，無需勾選。");
}

impl Reader {
    pub(super) fn form_alert_bar(&mut self, ctx: &Context) {
        let Some(alert) = self.info.as_ref().and_then(|info| info.form_alert) else {
            return;
        };
        let colors = Palette::current(ctx);
        let available = !self.busy
            && !self.dialog_open()
            && self.redactions.is_none()
            && advanced::permitted(self.access());
        let (message, action) = if alert.can_recalculate {
            ("表單計算結果已過期", "核對並重算…")
        } else {
            ("表單規則或數值未能核實", "檢查欄位…")
        };
        TopBottomPanel::top("form-rules-alert")
            .frame(
                Frame::new()
                    .fill(colors.surface)
                    .inner_margin(Margin::symmetric(12, 5)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(
                        colors.error,
                        RichText::new(format!("第 {} 頁 · {message}", alert.page + 1)).strong(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(available, button(action))
                            .on_hover_text("預覽本頁計算。確認後才會修改，可用 Ctrl+Z 復原。")
                            .clicked()
                        {
                            if self.page != alert.page {
                                self.navigate(alert.page);
                            }
                            self.request(Request::InspectForm(alert.page));
                        }
                    });
                });
            });
    }

    pub(super) fn form_rules_button(&mut self, ui: &mut Ui, menu: bool) {
        let available = self.info.is_some()
            && !self.busy
            && self.redactions.is_none()
            && advanced::permitted(self.access());
        let button = if menu {
            button("進階表單…")
        } else {
            Button::new("辨識與設定欄位…").min_size(vec2(ui.available_width(), 28.))
        };
        if ui
            .add_enabled(available, button)
            .on_hover_text("辨識本頁欄位、設定 Tab 順序、必填及計算規則")
            .on_disabled_hover_text("請開啟可編輯和複製、未簽署及未受保護的 PDF")
            .clicked()
        {
            self.request(Request::InspectForm(self.page));
            if menu {
                ui.close();
            }
        }
    }

    pub(super) fn preview_form_rules(&mut self, ctx: &Context, preview: Preview) {
        self.busy = false;
        if preview.plan.page != self.page || self.info.is_none() {
            return;
        }
        self.designer.advanced = Some(Box::new(Dialog {
            report: preview.plan.needs_recalculation()
                || self
                    .info
                    .as_ref()
                    .and_then(|i| i.form_alert)
                    .is_some_and(|a| a.page == preview.plan.page),
            original: preview.plan.clone(),
            plan: preview.plan,
            image: ctx.load_texture("form-page", preview.image, TextureOptions::LINEAR),
            index: 0,
            preview_only: false,
            reveal: false,
        }));
    }

    pub(super) fn form_rules_dialog(&mut self, ctx: &Context) {
        let Some(dialog) = &mut self.designer.advanced else {
            return;
        };
        let modal = Modal::new(Id::new("advanced-form")).show(ctx, |ui| {
            let colors = Palette::current(ctx);
            let width = (ctx.content_rect().width() - 56.).clamp(350., 952.);
            let height = (ctx.content_rect().height() - 196.).clamp(168., 520.);
            ui.set_width(width);
            ui.spacing_mut().item_spacing = vec2(7., 5.);
            ui.horizontal(|ui| {
                ui.heading("進階表單");
                ui.colored_label(colors.muted, format!("第 {} 頁", dialog.plan.page + 1));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.busy {
                        ui.spinner();
                    }
                    if ui
                        .add_enabled(!self.busy, Button::new("檢查本頁").selected(dialog.report))
                        .clicked()
                    {
                        dialog.report = !dialog.report;
                        dialog.preview_only = false;
                    }
                    if width < 740.
                        && ui
                            .add_enabled(
                                !self.busy,
                                Button::new("位置預覽").selected(dialog.preview_only),
                            )
                            .clicked()
                    {
                        dialog.preview_only = !dialog.preview_only;
                        dialog.report = false;
                    }
                });
            });
            ui.add_enabled_ui(!self.busy, |ui| {
                dialog.summary(ui, colors);
                let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                let mut body = ui.new_child(
                    UiBuilder::new()
                        .max_rect(rect)
                        .layout(Layout::top_down(Align::Min)),
                );
                body.set_clip_rect(rect);
                if width >= 740. {
                    let split = (width * 0.39).min(width - 442.);
                    let left = Rect::from_min_size(rect.min, vec2(split, height));
                    dialog.preview(&mut body, left, colors);
                    let right = Rect::from_min_max(
                        pos2(left.right() + 14., rect.top()),
                        rect.right_bottom(),
                    );
                    let mut pane = body.new_child(
                        UiBuilder::new()
                            .max_rect(right)
                            .layout(Layout::top_down(Align::Min)),
                    );
                    dialog.editor(&mut pane, colors);
                } else if dialog.preview_only {
                    dialog.preview(&mut body, rect, colors);
                } else {
                    dialog.editor(&mut body, colors);
                }
            });
            let validation = dialog.plan.validate().err().map(|e| format!("{e:#}"));
            let ready = dialog.changed() && validation.is_none() && !self.busy;
            let text = self.error.as_ref().or(validation.as_ref());
            if let Some(message) = text {
                let color = if dialog.plan.selected().next().is_some() || self.error.is_some() {
                    colors.error
                } else {
                    colors.muted
                };
                ui.add(Label::new(RichText::new(message).color(color)).truncate())
                    .on_hover_text(message);
            } else {
                ui.add(
                    Label::new(
                        RichText::new(
                            "按清單順序填寫。計算結果可在其他閱讀器查看，重新計算需要 RDF。",
                        )
                        .color(colors.muted),
                    )
                    .truncate(),
                )
                .on_hover_text(
                    "RDF 支援本頁數值範圍及計算。其他閱讀器的 Tab 順序與驗證方式可能不同。",
                );
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.add_enabled(!self.busy, button("取消")).clicked() {
                    return Action::Cancel;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = if dialog.recalculate_only() {
                        "重新計算"
                    } else {
                        "套用欄位"
                    };
                    if ui
                        .add_enabled(ready, primary(label, colors))
                        .on_hover_text("以一次編輯套用本頁變更，可用 Ctrl+Z 復原")
                        .clicked()
                    {
                        return Action::Apply;
                    }
                    if dialog.changed() {
                        ui.colored_label(colors.muted, "尚未套用");
                    }
                    Action::Idle
                })
                .inner
            })
            .inner
        });
        if !self.busy && (modal.should_close() || matches!(modal.inner, Action::Cancel)) {
            self.designer.advanced = None;
            self.error = None;
        } else if matches!(modal.inner, Action::Apply) {
            let plan = dialog.plan.clone();
            self.request(Request::Edit(plan.page, Edit::AdvancedForm(Box::new(plan))));
        }
    }
}

impl Dialog {
    fn changed(&self) -> bool {
        self.plan.selected().ne(self.original.selected()) || self.plan.needs_recalculation()
    }

    fn recalculate_only(&self) -> bool {
        self.plan.selected().eq(self.original.selected()) && self.plan.needs_recalculation()
    }

    fn summary(&mut self, ui: &mut Ui, colors: Palette) {
        let existing = self
            .plan
            .rows
            .iter()
            .filter(|r| r.origin.existing())
            .count();
        let suggested = self.plan.rows.len() - existing;
        let added = self
            .plan
            .selected()
            .filter(|r| !r.origin.existing())
            .count();
        ui.horizontal(|ui| {
            ui.label(if suggested == 0 {
                format!("現有欄位 {existing} · 沒有新增建議")
            } else {
                format!("現有欄位 {existing} · 已勾選新增建議 {added} / {suggested}")
            })
            .on_hover_text("現有欄位會保留。只有勾選的新增建議會建立欄位。");
            if self.plan.skipped > 0 {
                ui.colored_label(colors.muted, format!("略過 {}", self.plan.skipped))
                    .on_hover_text("複雜欄位、受保護欄位或特殊格式未納入本頁檢查");
            }
            if self.plan.limited {
                ui.label("已達辨識上限");
            }
            if suggested > 0 {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let all = added == suggested;
                    if ui
                        .button(if all {
                            "清除建議選取"
                        } else {
                            "全選建議"
                        })
                        .clicked()
                    {
                        for row in &mut self.plan.rows {
                            if !row.origin.existing() {
                                row.selected = !all;
                            }
                        }
                    }
                });
            }
        });
    }

    fn preview(&mut self, ui: &mut Ui, rect: Rect, colors: Palette) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 6., colors.workspace);
        let (area, radius, badges) = preview_layout(rect, &self.plan, self.index);
        painter.image(
            self.image.id(),
            area,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
        let mut order = 0;
        for (i, row) in self.plan.rows.iter().enumerate() {
            let field = Rect::from_min_size(
                area.min + row.bounds.min.to_vec2() * area.size(),
                row.bounds.size() * area.size(),
            );
            let focus = i == self.index;
            let color = if focus {
                Color32::from_rgb(0, 76, 181)
            } else if row.selected {
                Color32::from_rgb(9, 125, 103)
            } else {
                Color32::from_rgb(157, 89, 10)
            };
            let label = if !row.selected {
                "+".to_owned()
            } else if row.rule.mode.calculated() {
                "=".to_owned()
            } else {
                order += 1;
                order.to_string()
            };
            let hover = ui
                .interact(
                    field.expand(2.),
                    ui.id().with(("form-location", row.id)),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(format!("{label}   {} · {}", row.name, row.origin.label()));
            if hover.clicked() {
                self.index = i;
                self.reveal = true;
                self.report = false;
                self.preview_only = false;
            }
            painter.rect_filled(
                field,
                2.,
                color.gamma_multiply(if focus { 0.19 } else { 0.07 }),
            );
            painter.rect_stroke(
                field,
                2.,
                Stroke::new(if focus { 2_f32 } else { 1_f32 }, color),
                StrokeKind::Outside,
            );
            let Some(center) = badges[i] else {
                continue;
            };
            painter.circle_filled(center, radius, color);
            painter.text(
                center,
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(10.),
                Color32::WHITE,
            );
        }
    }

    fn editor(&mut self, ui: &mut Ui, colors: Palette) {
        if self.plan.rows.is_empty() {
            ui.add_space(10.);
            ui.strong(if self.plan.scan {
                "本頁為掃描影像"
            } else {
                "本頁沒有可管理的欄位"
            });
            ui.label(if self.plan.scan {
                "無法從圖片可靠判斷欄位位置，請在表單設計工具手動新增。"
            } else {
                "可在表單設計工具拖曳建立文字欄位、核取方塊或選單。"
            });
            return;
        }
        if self.report {
            ui.strong("本頁檢查結果");
            let issues = self.plan.issues();
            if self.plan.selected().next().is_none() {
                ui.label("請先選擇要加入的欄位。");
            } else if issues.is_empty() {
                ui.label("已選欄位沒有缺漏或超出數值範圍。");
            } else {
                if self.recalculate_only() {
                    ui.label("其他閱讀器不會自動重算。確認新數值後按「重新計算」。");
                } else {
                    ui.label(format!("{} 項待處理 · 可保留空白模板", issues.len()));
                }
                ScrollArea::vertical()
                    .id_salt("form-issues")
                    .show(ui, |ui| {
                        for (id, label) in issues {
                            if ui
                                .add(
                                    Button::new(RichText::new(&label).color(colors.error))
                                        .truncate(),
                                )
                                .on_hover_text(&label)
                                .clicked()
                                && let Some(i) = self.plan.rows.iter().position(|r| r.id == id)
                            {
                                self.index = i;
                                self.reveal = true;
                                self.report = false;
                            }
                        }
                    });
            }
            return;
        }
        // Limit these settings to the editor pane. Float the scrollbar so
        // its appearance on overflow doesn't resize either list.
        ui.visuals_mut().clip_rect_margin = 0.;
        ui.spacing_mut().scroll = egui::style::ScrollStyle {
            floating_width: 4.,
            dormant_handle_opacity: 0.6,
            active_handle_opacity: 0.8,
            dormant_background_opacity: 0.35,
            ..egui::style::ScrollStyle::floating()
        };
        let height = ui.available_height();
        ui.horizontal(|ui| {
            ui.strong("欄位與 Tab 順序");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (delta, name) in [(1, "下移"), (-1, "上移")] {
                    let destination = self
                        .index
                        .checked_add_signed(delta)
                        .filter(|to| *to < self.plan.rows.len());
                    if ui
                        .add_enabled(destination.is_some(), button(name))
                        .clicked()
                        && let Some(to) = destination
                    {
                        self.plan.rows.swap(self.index, to);
                        self.index = to;
                        self.reveal = true;
                    }
                }
            });
        });
        // Leave room for the field, rule, help and one row of sources even
        // at minimum height. Keep the same list size when switching rules.
        let list_height = (height * 0.44)
            .min(ui.available_height() - 168.)
            .clamp(68., 225.);
        ScrollArea::vertical()
            .id_salt("form-rows")
            .max_height(list_height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut n = 0;
                for (i, row) in self.plan.rows.iter_mut().enumerate() {
                    ui.push_id(row.id, |ui| {
                        ui.horizontal(|ui| {
                            let toggle = if row.origin.existing() {
                                existing_mark(ui, colors);
                                None
                            } else {
                                let response =
                                    form_checkbox(ui, true, &mut row.selected, "", colors)
                                        .on_hover_text(format!("加入「{}」", row.name));
                                if response.changed() {
                                    self.index = i;
                                }
                                Some(response)
                            };
                            let badge = if !row.selected {
                                "+".to_owned()
                            } else if row.rule.mode.calculated() {
                                "=".into()
                            } else {
                                n += 1;
                                n.to_string()
                            };
                            let title = format!(
                                "{}   {}{}",
                                badge,
                                row.name,
                                if row.required { " *" } else { "" }
                            );
                            let width = (ui.available_width() - 91.).max(70.);
                            let button = ui
                                .add_sized(
                                    [width, 24.],
                                    Button::new(&title).selected(self.index == i).truncate(),
                                )
                                .on_hover_text(&row.name);
                            if let Some(toggle) = toggle {
                                if toggle.gained_focus() {
                                    toggle.scroll_to_me(None);
                                }
                                toggle.labelled_by(button.id);
                            }
                            if button.clicked() {
                                self.index = i;
                            }
                            if self.index == i && self.reveal {
                                button.scroll_to_me(Some(Align::Center));
                                self.reveal = false;
                            } else if button.gained_focus() {
                                button.scroll_to_me(None);
                            }
                            ui.colored_label(
                                colors.muted,
                                if row.rule.mode != Mode::Plain {
                                    row.rule.mode.label()
                                } else {
                                    row.origin.label()
                                },
                            );
                        });
                    });
                }
            });
        ui.separator();
        self.settings(ui, colors);
    }

    fn settings(&mut self, ui: &mut Ui, colors: Palette) {
        let mut order = 0;
        let source_ids = self
            .plan
            .rows
            .iter()
            .filter_map(|r| {
                let available = r.selected && !r.rule.mode.calculated();
                if available {
                    order += 1;
                }
                (r.kind == Kind::Text).then(|| (r.id, r.name.clone(), available, order))
            })
            .collect::<Vec<_>>();
        let row = &mut self.plan.rows[self.index];
        // The preview texture is unique to this dialog. Preserve per-field
        // undo across reordering, never across other rows or canceled plans.
        let editor = Id::new(("form-rule-settings", self.image.id(), row.id));
        let pos = row.bounds.min.to_vec2() * self.plan.size;
        let size = row.bounds.size() * self.plan.size;
        let location = format!(
            "{} · 左 {:.0}　上 {:.0}　寬 {:.0}　高 {:.0} pt",
            row.kind.label(),
            pos.x,
            pos.y,
            size.x,
            size.y
        );
        ui.colored_label(colors.muted, location);
        ui.horizontal(|ui| {
            if !row.origin.existing() {
                let label = ui.label("名稱");
                ui.add(
                    TextEdit::singleline(&mut row.name)
                        .id(editor.with("name"))
                        .char_limit(128)
                        .desired_width((ui.available_width() - 158.).max(90.)),
                )
                .labelled_by(label.id);
                form_checkbox(ui, true, &mut row.selected, "加入", colors);
            } else {
                ui.add_sized(
                    [ui.available_width() - 85., 22.],
                    Label::new(RichText::new(&row.name).strong()).truncate(),
                );
            }
            form_checkbox(
                ui,
                row.selected && !row.rule.mode.calculated(),
                &mut row.required,
                "必填",
                colors,
            );
        });
        if !row.selected {
            return;
        }
        if row.kind != Kind::Text {
            return;
        }
        let current = row.rule.mode;
        let mut mode = current;
        ui.horizontal(|ui| {
            let label = ui.label("規則");
            ComboBox::from_id_salt(("rule-mode", row.id))
                .width(94.)
                .height(248.)
                .selected_text(mode.label())
                .show_ui(ui, |ui| {
                    for item in Mode::ALL {
                        if !item.calculated() || row.can_calculate() {
                            ui.selectable_value(&mut mode, item, item.label());
                        }
                    }
                })
                .response
                .labelled_by(label.id);
            if mode != current {
                if current.calculated() && mode.calculated() {
                    row.rule.mode = mode;
                } else {
                    row.rule = Rule {
                        mode,
                        ..Default::default()
                    };
                }
                if mode.calculated() {
                    row.required = false;
                }
            }
            if mode == Mode::Number {
                for (label, value) in [("下限", &mut row.rule.min), ("上限", &mut row.rule.max)]
                {
                    let edit_id = editor.with(label);
                    let label = ui.label(label);
                    ui.add(
                        TextEdit::singleline(value)
                            .id(edit_id)
                            .char_limit(21)
                            .desired_width(77.)
                            .hint_text("不限"),
                    )
                    .labelled_by(label.id);
                }
            }
        });
        if mode.calculated() {
            ui.colored_label(
                colors.muted,
                "勾選同頁數值來源。全部填妥後才顯示結果，保留最多六位小數。",
            );
            let sources = |ui: &mut Ui| {
                // Give the wrapping layout each checkbox directly. A separate
                // scope per item constrains it to the previous line's tail.
                checkbox_colors(ui, colors);
                for (id, name, available, order) in source_ids {
                    if id == row.id {
                        continue;
                    }
                    let mut enabled = row.rule.inputs.contains(&id);
                    if !available && !enabled {
                        continue;
                    }
                    // Include the Tab-order badge even when both ends of long names
                    // match. Keep the full source name for keyboard and speech users.
                    let mut short = if name.chars().count() > 20 {
                        let start = name.chars().take(8).collect::<String>();
                        let end = &name[name.char_indices().rev().nth(7).unwrap().0..];
                        if available {
                            format!("{order} · {start}…{end}")
                        } else {
                            format!("{start}…{end}")
                        }
                    } else {
                        name.clone()
                    };
                    let mut full = name;
                    if !available {
                        short.push_str("（不可用）");
                        full.push_str("（不可用）");
                    }
                    let source = ui.checkbox(&mut enabled, short);
                    if source.gained_focus() {
                        source.scroll_to_me(None);
                    }
                    ui.ctx()
                        .accesskit_node_builder(source.id, |node| node.set_label(full.clone()));
                    if source.on_hover_text(full).changed() {
                        if enabled {
                            row.rule.inputs.push(id);
                        } else {
                            row.rule.inputs.retain(|n| *n != id);
                        }
                    }
                }
            };
            // Labels above the list vary with the installed fonts. At either
            // scroll limit leave only complete checkbox rows and, if there
            // is space, a gap for keyboard focus to scroll into view.
            let row_height = ui.spacing().interact_size.y.max(ui.spacing().icon_width);
            let gap = ui.spacing().item_spacing.y;
            let pitch = row_height + gap;
            let rows = ((ui.available_height() + gap) / pitch).floor().max(1.);
            ScrollArea::vertical()
                .id_salt(editor.with("sources"))
                .min_scrolled_height(row_height)
                .max_height(rows * pitch)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    // Reserve the expanded thumb's width even before hover.
                    ui.set_max_width(ui.available_width() - ui.spacing().scroll.bar_width);
                    ui.horizontal_wrapped(sources);
                });
        } else if mode == Mode::Number {
            ui.colored_label(colors.muted, "包含上下限，留空代表不限。僅接受十進位數值。");
        }
    }
}
