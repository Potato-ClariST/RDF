//! Layout and authoring mode for AcroForm widgets, separate from filling.
use super::*;
use crate::form_design::{Change, Kind, Selection as FieldSelection, Spec};

#[derive(Default)]
pub(super) struct Designer {
    kind: Kind,
    pub draft: Option<Draft>,
    pub(super) advanced: Option<Box<form_rules::Dialog>>,
    drag: Option<Drag>,
}

struct Drag {
    widget: usize,
    start: Pos2,
    bounds: Rect,
    corner: Option<Align2>,
    target: Rect,
}

impl Drag {
    fn update(&mut self, point: Pos2) {
        let delta = point - self.start;
        let full = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
        self.target = if let Some(corner) = self.corner {
            let start = corner.pos_in_rect(&self.bounds);
            let anchor = self.bounds.min + (self.bounds.max - start);
            Rect::from_two_pos(anchor, (start + delta).clamp(full.min, full.max))
        } else {
            let v = delta.clamp(
                -self.bounds.min.to_vec2().max(Vec2::ZERO),
                (full.max - self.bounds.max).max(Vec2::ZERO),
            );
            self.bounds.translate(v)
        };
    }
}

pub(super) struct Draft {
    previous: Option<FieldSelection>,
    spec: Spec,
    choices: String,
    rect: Rect,
    size: Vec2,
    focus: bool,
    deleting: bool,
}
impl Draft {
    fn new(spec: Spec, area: Rect, size: Vec2, previous: Option<FieldSelection>) -> Self {
        let rect = Rect::from_min_size((area.min.to_vec2() * size).to_pos2(), area.size() * size);
        let choices = spec.choices.join("\n");
        Self {
            spec,
            choices,
            rect,
            size,
            previous,
            focus: true,
            deleting: false,
        }
    }
    fn bounds(&self) -> Rect {
        Rect::from_min_size(
            (self.rect.min.to_vec2() / self.size).to_pos2(),
            self.rect.size() / self.size,
        )
    }
    fn commit(&self) -> Change {
        let mut spec = self.spec.clone();
        spec.name = spec.name.trim().into();
        spec.tooltip = spec.tooltip.trim().into();
        if spec.kind.choices() && self.previous.as_ref().is_none_or(|o| o.designed_here) {
            spec.choices = self.choices.lines().map(|s| s.trim().to_owned()).collect();
        }
        let bounds = self.bounds();
        if let Some(previous) = &self.previous {
            let widget = previous.widget;
            let name = previous.spec.name.clone();
            if self.deleting {
                Change::Remove { widget, name }
            } else {
                Change::Update {
                    widget,
                    name,
                    spec,
                    bounds,
                }
            }
        } else {
            Change::Add { spec, bounds }
        }
    }

    fn position_editor(&mut self, ui: &mut Ui) {
        let mut pos = self.rect.min.to_vec2();
        let mut size = self.rect.size();
        Grid::new("form_metrics")
            .num_columns(4)
            .spacing(vec2(10., 6.))
            .show(ui, |ui| {
                let resize = self.previous.as_ref().is_none_or(|o| o.designed_here);
                for (label, v, max, end, enabled) in [
                    ("左距", &mut pos.x, self.size.x, false, true),
                    ("上距", &mut pos.y, self.size.y, true, true),
                    ("寬度", &mut size.x, self.size.x, false, resize),
                    ("高度", &mut size.y, self.size.y, true, resize),
                ] {
                    let id = ui.label(label).id;
                    ui.add_enabled(
                        enabled,
                        DragValue::new(v)
                            .range(0.0..=max)
                            .speed(0.5)
                            .max_decimals(1)
                            .suffix(" pt"),
                    )
                    .labelled_by(id);
                    if end {
                        ui.end_row();
                    }
                }
            });
        self.rect = Rect::from_min_size(pos.to_pos2(), size);
    }

    fn properties(&mut self, ui: &mut Ui, colors: Palette) {
        ui.horizontal(|ui| {
            let label = ui.label("欄位名稱");
            let name = ui
                .add(
                    TextEdit::singleline(&mut self.spec.name)
                        .desired_width(205.)
                        .hint_text("請輸入唯一名稱"),
                )
                .labelled_by(label.id);
            if self.focus {
                self.focus = false;
                name.request_focus();
                let mut state = TextEdit::load_state(ui.ctx(), name.id).unwrap_or_default();
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        egui::text::CCursor::new(self.spec.name.chars().count()),
                    )));
                state.store(ui.ctx(), name.id);
            }
            check_option(ui, true, &mut self.spec.required, "必填", colors);
        });
        ui.horizontal(|ui| {
            let label = ui.label("欄位說明");
            ui.add(
                TextEdit::singleline(&mut self.spec.tooltip)
                    .desired_width(277.)
                    .hint_text("選填，供閱讀器提示用途"),
            )
            .labelled_by(label.id);
        });
        if self.spec.kind.choices() {
            let edit = self.previous.as_ref().is_none_or(|o| o.designed_here);
            let id = ui
                .label(if edit {
                    "選項　每行一項"
                } else {
                    "原有選項　保留原始匯出值"
                })
                .id;
            ScrollArea::vertical()
                .id_salt("choices")
                .max_height(91.)
                .show(ui, |ui| {
                    ui.add_enabled(
                        edit,
                        TextEdit::multiline(&mut self.choices)
                            .desired_width(360.)
                            .desired_rows(3)
                            .hint_text("請輸入選項"),
                    )
                    .labelled_by(id);
                });
        }
        ui.separator();
        self.position_editor(ui);
        if self
            .previous
            .as_ref()
            .is_some_and(|field| !field.designed_here)
        {
            ui.label(RichText::new("保留匯入欄位的原有大小，避免文字變形。").color(colors.muted));
        }
    }
}

impl Reader {
    pub(super) fn open_field_design(&mut self, selection: FieldSelection, requested: Option<Rect>) {
        let Some(size) = self.active_text().map(|page| page.size) else {
            return;
        };
        let bounds = requested
            .filter(|area| {
                selection.designed_here
                    || (area.size() - selection.bounds.size()).abs().max_elem() <= 0.00001
            })
            .unwrap_or(selection.bounds);
        self.designer.draft = Some(Draft::new(
            selection.spec.clone(),
            bounds,
            size,
            Some(selection),
        ));
    }

    fn inspect_field(&mut self, widget: usize, proposed: Option<Rect>) {
        self.request(Request::InspectField {
            page: self.page,
            widget,
            proposed,
        });
    }

    fn new_field(&mut self, rect: Rect) {
        let Some(layer) = self.active_text() else {
            return;
        };
        let kind = self.designer.kind;
        let suffix = (1..)
            .find(|i| {
                let name = format!("{} {}-{}", kind.label(), self.page + 1, i);
                layer.fields.iter().all(|f| f.name != name)
            })
            .unwrap_or(1);
        let spec = Spec {
            kind,
            name: format!("{} {}-{}", kind.label(), self.page + 1, suffix),
            tooltip: String::new(),
            required: false,
            choices: if kind.choices() {
                vec!["選項一".into(), "選項二".into()]
            } else {
                Vec::new()
            },
        };
        self.designer.draft = Some(Draft::new(spec, rect, layer.size, None));
        self.error = None;
    }

    pub(super) fn form_panel(&mut self, ui: &mut Ui, colors: Palette) {
        self.form_rules_button(ui, false);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !self.busy && self.active_text().is_some(),
                    Button::new("新增 · Ins"),
                )
                .on_hover_text("新增選定種類的欄位，再按需要調整位置")
                .clicked()
            {
                self.insert_field();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(!self.busy && self.has_fields(), Button::new("填寫 · F6"))
                    .on_hover_text("切換至填寫並聚焦第一個欄位")
                    .clicked()
                {
                    self.set_tool(PageTool::Select);
                    self.focus_form = Some(FormFocus::First);
                }
            });
        });
        let width = ((ui.available_width() - ui.spacing().item_spacing.x) * 0.5).floor();
        for pair in Kind::ALL.as_chunks::<2>().0 {
            ui.horizontal(|ui| {
                for &kind in pair {
                    if ui
                        .add_enabled(
                            !self.busy,
                            Button::new(kind.label())
                                .selected(kind == self.designer.kind)
                                .min_size(vec2(width, 30.)),
                        )
                        .clicked()
                    {
                        self.designer.kind = kind;
                        self.error = None;
                    }
                }
            });
        }
        ui.add_space(3.);
        ui.label(
            RichText::new(if self.designer.kind == Kind::Radio {
                "拖出整組範圍，每個選項會建立一個按鈕。"
            } else {
                "點擊或拖曳新增。點選欄位改設定，拖曳移動或調整大小。"
            })
            .color(colors.muted),
        );
        ui.separator();
        let mut selected = None;
        if let Some(layer) = self.active_text() {
            let mut seen = HashSet::new();
            let fields: Vec<_> = layer
                .fields
                .iter()
                .filter(|f| {
                    !matches!(f.value, FormValue::Radio(_))
                        || f.name.is_empty()
                        || seen.insert(f.name.as_str())
                })
                .collect();
            ui.label(RichText::new(format!("本頁欄位　{}", fields.len())).strong());
            if !fields.is_empty() {
                for (i, f) in fields.into_iter().enumerate() {
                    if ui
                        .add_enabled(
                            !self.busy,
                            Button::new(format!(
                                "{}   {}{}",
                                i + 1,
                                f.name,
                                if f.required { " *" } else { "" }
                            ))
                            .min_size(vec2(ui.available_width(), 26.))
                            .truncate(),
                        )
                        .on_hover_text(format!("編輯欄位「{}」", f.name))
                        .clicked()
                    {
                        selected = Some(f.index);
                    }
                }
            }
        }
        if let Some(widget) = selected {
            self.inspect_field(widget, None);
        }
    }

    fn design_hit(&self, point: Pos2, rect: Rect) -> Option<(usize, Rect, Option<Align2>)> {
        let layer = self.active_text()?;
        let hit = layer.fields.iter().rev().find(|field| {
            annotation_pixels(rect, field.bounds)
                .expand(4.)
                .contains(point)
        })?;
        let bounds = if matches!(hit.value, FormValue::Radio(_)) {
            layer
                .fields
                .iter()
                .filter(|f| f.name == hit.name && matches!(f.value, FormValue::Radio(_)))
                .fold(hit.bounds, |value, f| value.union(f.bounds))
        } else {
            hit.bounds
        };
        let screen = annotation_pixels(rect, bounds);
        let corner = if point.distance(screen.center()) < 4. {
            None
        } else {
            objects::corner_at(screen, point)
        };
        Some((hit.index, bounds, corner))
    }

    pub(super) fn design_cursor(&self, at: Pos2, rect: Rect) -> PageCursor {
        match self.design_hit(at, rect) {
            Some((_, _, Some(corner))) => PageCursor::ResizeCorner(corner),
            Some(_) => PageCursor::Hand,
            None => PageCursor::Crosshair,
        }
    }

    fn field_size(&self, size: Vec2) -> Vec2 {
        let dimensions = match self.designer.kind {
            Kind::Checkbox => Vec2::splat(18.),
            Kind::Multiline | Kind::List | Kind::MultiList => vec2(178., 74.),
            Kind::Radio => vec2(178., 58.),
            _ => vec2(178., 28.),
        };
        (dimensions / size).min(Vec2::splat(1.))
    }

    pub(super) fn insert_field(&mut self) {
        let Some(page) = self.active_text() else {
            return;
        };
        let size = self.field_size(page.size);
        let gap = Vec2::splat(6.) / page.size;
        // Try the start of each free row, then the second column. Direct
        // clicks keep their exact requested placement, even over a scan.
        let margin = ((Vec2::splat(1.) - size) * 0.5).min(Vec2::splat(0.1));
        let mut area = Rect::from_min_size(margin.to_pos2(), size);
        let mut obstacles = page
            .fields
            .iter()
            .map(|f| f.bounds)
            .chain(page.runs.iter().map(|r| r.bounds))
            .chain(page.annotations.iter().map(|a| a.bounds))
            .filter(|r| r.is_positive() && r.is_finite())
            .collect::<Vec<_>>();
        obstacles.sort_unstable_by(|a, b| a.min.y.total_cmp(&b.min.y));
        for x in [margin.x, 1. - margin.x - size.x] {
            let mut y = margin.y;
            for obstacle in &obstacles {
                if obstacle.min.y > y + size.y + gap.y {
                    break;
                }
                if obstacle.max.x + gap.x > x && obstacle.min.x < x + size.x + gap.x {
                    y = y.max(obstacle.max.y + gap.y);
                }
            }
            if y + size.y <= 1. {
                area = Rect::from_min_size(pos2(x, y), size);
                break;
            }
        }
        self.new_field(area);
    }

    fn default_field(&mut self, point: Pos2) {
        let Some(size) = self.active_text().map(|p| p.size) else {
            return;
        };
        let area = self.field_size(size);
        self.new_field(Rect::from_min_size(
            point.clamp(Pos2::ZERO, pos2(1., 1.) - area),
            area,
        ));
    }

    pub(super) fn design_input(&mut self, ui: &Ui, rect: Rect, response: &Response) {
        let pointer = response.interact_pointer_pos();
        if response.clicked_by(PointerButton::Primary)
            && let Some(pos) = pointer
        {
            if let Some((widget, _, _)) = self.design_hit(pos, rect) {
                self.inspect_field(widget, None);
            } else {
                self.default_field(normalized_position(rect, pos));
            }
            return;
        }
        if response.drag_started_by(PointerButton::Primary)
            && let Some(start) = ui.input(|i| i.pointer.press_origin())
        {
            self.designer.drag = self
                .design_hit(start, rect)
                .map(|(widget, bounds, corner)| Drag {
                    widget,
                    bounds,
                    corner,
                    start: normalized_position(rect, start),
                    target: bounds,
                });
        }
        if (response.dragged_by(PointerButton::Primary)
            || response.drag_stopped_by(PointerButton::Primary))
            && let Some(point) = pointer
        {
            let p = normalized_position(rect, point).clamp(Pos2::ZERO, pos2(1., 1.));
            if let Some(drag) = &mut self.designer.drag {
                drag.update(p);
            } else if let Some(start) = ui.input(|i| i.pointer.press_origin()) {
                self.drag_box = Some(Rect::from_two_pos(
                    normalized_position(rect, start).clamp(Pos2::ZERO, pos2(1., 1.)),
                    p,
                ));
            }
        }
        if response.drag_stopped_by(PointerButton::Primary) {
            if let Some(drag) = self.designer.drag.take() {
                self.inspect_field(drag.widget, Some(drag.target));
            } else if let Some(area) = self.drag_box.take() {
                if (area.size() * rect.size()).min_elem() >= 4. {
                    self.new_field(area);
                } else {
                    self.error = Some("請拖出較大的欄位範圍".into());
                }
            }
        }
    }

    pub(super) fn draw_design(&self, painter: &Painter, page: Rect, colors: Palette) {
        let Some(layer) = self.active_text() else {
            return;
        };
        let hover = painter
            .ctx()
            .pointer_hover_pos()
            .and_then(|p| self.design_hit(p, page));
        for f in &layer.fields {
            let r = annotation_pixels(page, f.bounds);
            painter.rect_stroke(
                r,
                2.,
                Stroke::new(1.0_f32, colors.accent),
                StrokeKind::Outside,
            );
        }
        let target = self
            .designer
            .draft
            .as_ref()
            .map(Draft::bounds)
            .or_else(|| self.designer.drag.as_ref().map(|d| d.target))
            .or_else(|| hover.map(|(_, r, _)| r));
        if let Some(area) = target {
            let r = annotation_pixels(page, area);
            let blue = Color32::from_rgb(25, 89, 203);
            painter.rect_filled(r, 2., Color32::from_rgba_unmultiplied(42, 107, 227, 36));
            painter.rect_stroke(r, 2., Stroke::new(2.0_f32, blue), StrokeKind::Outside);
            for corner in SHAPE_CORNERS {
                let h = Rect::from_center_size(corner.pos_in_rect(&r), Vec2::splat(8.));
                painter.rect_filled(h, 1., Color32::WHITE);
                painter.rect_stroke(h, 1., Stroke::new(1.5_f32, blue), StrokeKind::Inside);
            }
        }
    }

    pub(super) fn design_dialog(&mut self, ctx: &Context) {
        let Some(draft) = &mut self.designer.draft else {
            return;
        };
        let mut submit = false;
        let mut cancel = false;
        let colors = Palette::current(ctx);
        let modal = Modal::new(Id::new("field_design")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 52.).clamp(336., 392.));
            if draft.deleting {
                ui.heading(if draft.spec.kind == Kind::Radio {
                    "刪除整組單選按鈕？"
                } else {
                    "刪除此欄位？"
                });
                ui.label(format!(
                    "「{}」和已填寫的值會一併移除。可使用復原還原。",
                    draft.spec.name
                ));
                ui.horizontal(|ui| {
                    submit = ui.add_enabled(!self.busy, button("刪除")).clicked();
                    if ui.add_enabled(!self.busy, button("返回")).clicked() {
                        draft.deleting = false;
                        self.error = None;
                    }
                });
            } else {
                let adding = draft.previous.is_none();
                ui.heading(format!(
                    "{}{}欄位",
                    if adding { "新增" } else { "編輯" },
                    draft.spec.kind.label()
                ));
                ui.add_space(4.);
                ScrollArea::vertical()
                    .id_salt("properties")
                    .max_height((ctx.content_rect().height() - 169.).max(130.))
                    .show(ui, |ui| {
                        ui.add_enabled_ui(!self.busy, |ui| draft.properties(ui, colors));
                    });
                ui.add_space(5.);
                ui.horizontal(|ui| {
                    submit = ui
                        .add_enabled(
                            !self.busy && !draft.spec.name.trim().is_empty(),
                            primary(if adding { "建立欄位" } else { "套用" }, colors),
                        )
                        .clicked();
                    cancel = ui.add_enabled(!self.busy, button("取消")).clicked();
                    if !adding {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add_enabled(
                                    !self.busy,
                                    Button::new(RichText::new("刪除欄位").color(colors.error)),
                                )
                                .clicked()
                            {
                                draft.deleting = true;
                                self.error = None;
                            }
                        });
                    }
                });
                submit |=
                    !self.busy && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
            }
            if let Some(error) = &self.error {
                ui.label(RichText::new(error).color(colors.error));
            }
        });
        if !self.busy && (cancel || modal.should_close()) {
            self.designer.draft = None;
            self.error = None;
        } else if submit {
            let change = draft.commit();
            self.request(Request::Edit(self.page, Edit::Design(change)));
        }
    }
}
