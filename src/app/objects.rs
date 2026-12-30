use super::*;
use crate::page_objects::{self, Change, Item, Kind};
mod image_edit;

#[derive(Default)]
pub(super) struct ObjectTool {
    selected: Option<Item>,
    reveal: bool,
    drag: Option<Drag>,
    pending: Option<Item>,
    pub(super) confirm_remove: bool,
    inspected: Option<image_edit::Inspection>,
    pub(super) picture: Option<image_edit::Editor>,
}

impl ObjectTool {
    pub(super) fn select_image(&mut self, item: Item) {
        self.selected = Some(item);
    }
}

struct Drag {
    item: Item,
    corner: Option<Align2>,
    start: Pos2,
    preview: Rect,
}

impl Drag {
    fn update(&mut self, point: Pos2, size: Vec2) {
        let delta = point - self.start;
        let bounds = self.item.bounds;
        if let Some(corner) = self.corner {
            let start = corner.pos_in_rect(&bounds);
            let anchor = bounds.min + (bounds.max - start);
            let axis = (start - anchor) * size;
            // Project onto the diagonal in screen pixels. A PDF image may
            // have a rotated or mirrored matrix which must stay intact.
            let scale = 1.0 + (delta * size).dot(axis) / axis.length_sq();
            let space = |from: f32, to: f32| {
                if to < from {
                    from / (from - to)
                } else {
                    (1.0 - from) / (to - from)
                }
            };
            let max = space(anchor.x, start.x)
                .min(space(anchor.y, start.y))
                .max(1.0);
            let min = (10.0 / axis.abs().min_elem()).min(1.0);
            self.preview =
                Rect::from_two_pos(anchor, anchor + (start - anchor) * scale.clamp(min, max));
        } else {
            let min = -bounds.min.to_vec2();
            let max = Vec2::splat(1.0) - bounds.max.to_vec2();
            self.preview = bounds.translate(delta.clamp(min.min(Vec2::ZERO), max.max(Vec2::ZERO)));
        }
    }
}

pub(super) fn corner_at(bounds: Rect, pointer: Pos2) -> Option<Align2> {
    SHAPE_CORNERS
        .into_iter()
        .min_by(|a, b| {
            a.pos_in_rect(&bounds)
                .distance_sq(pointer)
                .total_cmp(&b.pos_in_rect(&bounds).distance_sq(pointer))
        })
        .filter(|corner| {
            Rect::from_center_size(corner.pos_in_rect(&bounds), Vec2::splat(20.0)).contains(pointer)
        })
}

fn selection_frame(rect: Rect) -> Rect {
    // Give the handles a margin so that small type is still legible at fit-to-page.
    let margin = (Vec2::splat(22.0) - rect.size()).max(Vec2::ZERO) * 0.5;
    rect.expand2(margin.max(Vec2::splat(3.0)))
}

impl Reader {
    pub(super) fn selected_object(&self) -> Option<Item> {
        let item = self.object_tool.selected?;
        self.active_text()?
            .objects
            .iter()
            .copied()
            .find(|o| o.index == item.index && o.kind == item.kind)
    }

    // Selection follows only the specific transform we just committed.
    // A later unrelated edit or Undo can change object indices.
    pub(super) fn reset_after_edit(&mut self, refresh: pdf::Refresh) {
        if let pdf::Refresh::Reordered(focus) = refresh {
            if let Some(org) = self.organizer.as_mut() {
                org.set_focus(&focus);
            }
            self.navigate(focus.active);
            self.clear_rendering();
            return;
        }
        if let pdf::Refresh::Navigate(to) = refresh {
            self.navigate(to);
            self.clear_rendering();
            return;
        }
        if self.page >= self.count() {
            self.navigate(self.page);
            self.clear_rendering();
            return;
        }
        // Keep a zoomed-in reader on the edited paragraph. A page reorder
        // or a removed page above navigates explicitly instead.
        let selected = self.object_tool.pending.take();
        self.invalidate_rendering(refresh);
        self.restored_scroll = Some(self.scroll_offset);
        self.reset_scroll = false;
        if self.tool == PageTool::Object && self.editing {
            self.object_tool.selected = selected;
        } else if !matches!(
            self.tool,
            PageTool::Ink | PageTool::Markup(_) | PageTool::Field
        ) {
            self.set_tool(PageTool::Select);
        }
    }

    pub(super) fn object_failure(&mut self) {
        self.object_tool.pending = None;
    }

    fn item_at(&self, at: Pos2, page: Rect, page_index: i32) -> Option<Item> {
        let layer = self.page_text.get(&page_index)?.as_ref()?;
        let hit = |item: &&Item| annotation_pixels(page, item.bounds).contains(at);
        layer
            .objects
            .iter()
            .rev()
            .find(hit)
            .or_else(|| {
                layer.objects.iter().rev().find(|item| {
                    annotation_pixels(page, item.bounds)
                        .expand(3.0)
                        .contains(at)
                })
            })
            .copied()
    }

    fn handle_at(&self, point: Pos2, page: Rect) -> Option<(Item, Align2)> {
        let item = self.selected_object()?;
        let bounds = selection_frame(annotation_pixels(page, item.bounds));
        // Keep even tiny text movable by reserving space in the middle.
        if bounds.center().distance(point) < 3.0 {
            return None;
        }
        Some((item, corner_at(bounds, point)?))
    }

    pub(super) fn object_cursor(&self, index: i32, page: Rect, point: Pos2) -> PageCursor {
        if self.page == index {
            if let Some(drag) = &self.object_tool.drag {
                return drag
                    .corner
                    .map_or(PageCursor::Hand, PageCursor::ResizeCorner);
            }
            if let Some((_, corner)) = self.handle_at(point, page) {
                return PageCursor::ResizeCorner(corner);
            }
        }
        if self.item_at(point, page, index).is_some() {
            PageCursor::Hand
        } else {
            PageCursor::Arrow
        }
    }

    fn change_object(&mut self, item: Item, change: Change) {
        let edit = Edit::Object(page_objects::Edit { item, change });
        if self.request(Request::Edit(self.page, edit)) {
            self.object_tool.pending = matches!(change, Change::Transform(_)).then_some(item);
        }
    }

    fn edit_selected_text(&mut self, item: Item) {
        if let Some(run) = self
            .active_text()
            .and_then(|layer| layer.runs.iter().find(|r| r.object == item.index))
        {
            self.begin_text_correction(run.object, run.text.clone());
        } else {
            self.error = Some("此物件沒有可編輯的文字".into());
        }
    }

    fn cycle_object(&mut self, previous: bool) {
        let Some(layer) = self.active_text() else {
            return;
        };
        let count = layer.objects.len();
        if count == 0 || self.object_tool.drag.is_some() || self.busy {
            return;
        }
        let current = self
            .selected_object()
            .and_then(|item| layer.objects.iter().position(|&o| o == item));
        let next = match (current, previous) {
            (None, false) => 0,
            (None, true) => count - 1,
            (Some(i), false) => (i + 1) % count,
            (Some(i), true) => (i + count - 1) % count,
        };
        let item = layer.objects[next];
        let kind = if item.kind == Kind::Image {
            "圖片"
        } else {
            "文字"
        };
        self.object_tool.selected = Some(item);
        self.object_tool.reveal = true;
        self.find.reveal = false;
        self.error = None;
        self.status = format!("{kind}   {} / {count}", next + 1);
        self.reading_focus();
    }

    // A keyboard selection can be under another item or outside the viewport.
    // Keep an already visible object still while the user steps through a page.
    pub(super) fn take_object_reveal(&mut self, page: Rect, viewport: Vec2) -> Option<Vec2> {
        if !std::mem::take(&mut self.object_tool.reveal) {
            return None;
        }
        let mark = annotation_pixels(page, self.selected_object()?.bounds);
        let mut offset = self.scroll_offset;
        for axis in 0..2 {
            let room = viewport[axis];
            let start = mark.min[axis];
            let end = mark.max[axis];
            if start < offset[axis] + 12. || end > offset[axis] + room - 12. {
                let lead = ((room - (end - start)) * 0.5).max(16.);
                offset[axis] = (start - lead).max(0.);
            }
        }
        Some(offset)
    }

    fn object_navigation(&mut self, ui: &mut Ui, colors: Palette) {
        let Some(layer) = self.active_text().filter(|text| !text.objects.is_empty()) else {
            return;
        };
        let count = layer.objects.len();
        let index = self
            .selected_object()
            .and_then(|item| layer.objects.iter().position(|&o| o == item));
        let position = index.map_or_else(
            || format!("本頁共 {count} 個物件"),
            |i| format!("本頁物件 {} / {count}", i + 1),
        );
        ui.separator();
        ui.label(position);
        ui.horizontal(|ui| {
            for (back, title, name, key) in [
                (true, "上一個", "上一個物件", "Shift+F2"),
                (false, "下一個", "下一個物件", "F2"),
            ] {
                let response =
                    ui.add_enabled(!self.busy && self.object_tool.drag.is_none(), button(title));
                keyboard::named(&response, name, key);
                if response.on_hover_text(key).clicked() {
                    self.cycle_object(back);
                }
            }
        });
        ui.label(RichText::new("F2 往後選取，Shift+F2 往前。").color(colors.muted));
    }

    pub(super) fn object_keys(&mut self, ctx: &Context) -> bool {
        let previous = keyboard::take(ctx, Key::F2, false, true);
        if previous || keyboard::take(ctx, Key::F2, false, false) {
            self.cycle_object(previous);
            return true;
        }
        let Some(item) = self.selected_object() else {
            return false;
        };
        if self.object_tool.drag.is_some() {
            return false;
        }
        if ctx.input_mut(|i| {
            i.consume_key(Modifiers::NONE, Key::Delete)
                || i.consume_key(Modifiers::NONE, Key::Backspace)
        }) {
            self.object_tool.confirm_remove = true;
            return true;
        }
        if item.kind == Kind::Text
            && self.keyboard.page_or_unfocused(ctx)
            && keyboard::take(ctx, Key::Enter, false, false)
        {
            self.edit_selected_text(item);
            return true;
        }
        false
    }

    pub(super) fn object_panel(&mut self, ui: &mut Ui, colors: Palette) {
        if let Some(item) = self.selected_object() {
            let bounds = self
                .object_tool
                .drag
                .as_ref()
                .map_or(item.bounds, |drag| drag.preview);
            let label = if item.kind == Kind::Text {
                "文字"
            } else {
                "圖片"
            };
            let size = self.active_text().unwrap().size * bounds.size();
            ui.label(RichText::new(format!("{label}   {:.0} × {:.0} pt", size.x, size.y)).strong());
            if item.kind == Kind::Image {
                self.image_actions(ui, item);
            }
            ui.horizontal(|ui| {
                if item.kind == Kind::Image {
                    self.copy_picture_button(ui);
                }
                if item.kind == Kind::Text
                    && ui
                        .add_enabled(!self.busy, button("編輯原文"))
                        .on_hover_text("Enter")
                        .clicked()
                {
                    self.edit_selected_text(item);
                }
                if ui
                    .add_enabled(!self.busy, button("移除"))
                    .on_hover_text("Delete")
                    .clicked()
                {
                    self.object_tool.confirm_remove = true;
                }
            });
            ui.label(
                RichText::new("拖曳移動。拖曳角點等比例縮放。按 Esc 結束。").color(colors.muted),
            );
        } else {
            let hint = if self.active_text().is_some_and(|layer| {
                layer.objects.is_empty() && layer.runs.is_empty() && !layer.glyphs.is_empty()
            }) {
                "本頁包含隱藏文字層。為保留文字位置，無法單獨編輯下方的掃描圖片。"
            } else if self
                .active_text()
                .is_some_and(|layer| layer.objects.is_empty())
            {
                "本頁沒有可單獨編輯的文字或圖片。"
            } else {
                "選取文字或圖片後拖曳移動，拖曳角點縮放。雙擊可編輯文字。"
            };
            ui.label(RichText::new(hint).color(colors.muted));
        }
        self.object_navigation(ui, colors);
    }

    pub(super) fn remove_dialog(&mut self, ctx: &Context) {
        if !self.object_tool.confirm_remove {
            return;
        }
        let Some(item) = self.selected_object() else {
            self.object_tool.confirm_remove = false;
            return;
        };
        let mut yes = false;
        let mut no = false;
        let modal = Modal::new(Id::new("remove_page_object")).show(ctx, |ui| {
            ui.set_width(318.0);
            ui.heading(if item.kind == Kind::Text {
                "移除此段文字？"
            } else {
                "移除此張圖片？"
            });
            ui.label(
                "可以復原。移除物件可能保留原始資料，敏感資訊請使用「永久遮蔽內容」匯出副本。",
            );
            ui.horizontal(|ui| {
                yes = ui.add(primary("移除", Palette::current(ctx))).clicked();
                no = ui.button("取消").clicked();
            });
        });
        if no || yes || modal.should_close() {
            self.object_tool.confirm_remove = false;
        }
        if yes {
            self.change_object(item, Change::Remove)
        }
    }

    pub(super) fn interact_object(
        &mut self,
        ui: &Ui,
        page: Rect,
        response: &Response,
        double_click: bool,
    ) {
        if self.canvas_blocked(ui.ctx()) || !self.editing {
            return;
        }
        let primary = PointerButton::Primary;
        if response.drag_started_by(primary)
            && let Some(start) = ui.input(|i| i.pointer.press_origin())
        {
            let hit = self
                .handle_at(start, page)
                .map(|(item, c)| (item, Some(c)))
                .or_else(|| {
                    self.item_at(start, page, self.page)
                        .map(|item| (item, None))
                });
            self.object_tool.selected = hit.map(|(item, _)| item);
            self.object_tool.drag = hit.map(|(item, corner)| Drag {
                item,
                corner,
                start: normalized_position(page, start),
                preview: item.bounds,
            });
        }
        if let Some(drag) = &mut self.object_tool.drag {
            if let Some(at) = response.interact_pointer_pos() {
                drag.update(normalized_position(page, at), page.size());
            }
            let released = response.drag_stopped_by(primary);
            let held = ui.input(|i| i.focused && i.pointer.primary_down());
            if released || !held {
                let drag = self.object_tool.drag.take().unwrap();
                let original = drag.item.bounds;
                let change = (original.min - drag.preview.min)
                    .abs()
                    .max((original.max - drag.preview.max).abs());
                if released
                    && ui.input(|i| i.focused && i.pointer.button_released(primary))
                    && (change * page.size()).max_elem() >= 1.0
                {
                    self.change_object(drag.item, Change::Transform(drag.preview));
                }
            }
        } else if response.clicked_by(primary)
            && let Some(at) = response.interact_pointer_pos()
        {
            let item = self
                .handle_at(at, page)
                .map(|(o, _)| o)
                .or_else(|| self.item_at(at, page, self.page));
            self.object_tool.selected = item;
            self.error = None;
            self.status.clear();
            if double_click
                && let Some(o) = item
                && o.kind == Kind::Text
            {
                self.edit_selected_text(o);
            }
        }
    }

    pub(super) fn draw_objects(&self, painter: &Painter, page: Rect, colors: Palette) {
        let drag = self.object_tool.drag.as_ref();
        let selected = self.selected_object();
        if drag.is_none()
            && !self.busy
            && !self.canvas_blocked(painter.ctx())
            && let Some(p) = painter
                .ctx()
                .pointer_hover_pos()
                .filter(|p| painter.clip_rect().intersect(page).contains(*p))
            && let Some(hover) = self.item_at(p, page, self.page)
            && Some(hover) != selected
        {
            let rect = annotation_pixels(page, hover.bounds).expand(2.0);
            painter.rect_filled(rect, 2.0, Color32::from_rgba_unmultiplied(20, 96, 221, 22));
            painter.rect_stroke(
                rect,
                2.0,
                Stroke::new(1.25_f32, colors.action),
                StrokeKind::Outside,
            );
        }
        let Some(item) = selected else { return };
        let rect = annotation_pixels(page, drag.map_or(item.bounds, |d| d.preview));
        if let Some(action) = drag {
            let original = annotation_pixels(page, item.bounds);
            painter.rect_filled(original, 0.0, Color32::from_white_alpha(165));
            if let Some((_, texture)) = self
                .textures
                .iter()
                .filter(|(k, _)| k.page == self.page)
                .max_by_key(|(k, _)| k.width)
            {
                painter.image(
                    texture.id(),
                    rect,
                    item.bounds,
                    Color32::from_white_alpha(218),
                );
            }
            let text = if action.corner.is_some() {
                format!(
                    "{:.0}%",
                    100.0 * action.preview.width() / item.bounds.width()
                )
            } else {
                "移動".to_string()
            };
            let top = if rect.top() - 30. > painter.clip_rect().top() {
                rect.top() - 30.
            } else {
                rect.bottom() + 9.
            };
            let bubble = Rect::from_min_size(
                pos2(rect.left().min(page.right() - 58.), top),
                vec2(58., 22.),
            );
            painter.rect_filled(bubble, 4., colors.action);
            painter.text(
                bubble.center(),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(13.),
                Color32::WHITE,
            );
        }
        let rect = selection_frame(rect);
        let blue = Color32::from_rgb(24, 85, 203);
        painter.rect_stroke(
            rect,
            1.,
            Stroke::new(4_f32, Color32::WHITE),
            StrokeKind::Outside,
        );
        painter.rect_stroke(rect, 1., Stroke::new(2_f32, blue), StrokeKind::Outside);
        for c in SHAPE_CORNERS {
            let handle = Rect::from_center_size(c.pos_in_rect(&rect), Vec2::splat(9.));
            painter.rect_filled(handle, 2.0, Color32::WHITE);
            painter.rect_stroke(handle, 2.0, Stroke::new(2_f32, blue), StrokeKind::Inside);
        }
    }
}
