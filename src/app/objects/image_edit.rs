//! Crop in an isolated image preview. Coordinates are normalized in the
//! orientation on screen. Committing once sends exactly one undoable edit.
use super::*;
use crate::pdf::image_edit::{Draft, FULL};
#[cfg(test)]
mod tests;

pub(super) struct Inspection {
    page: i32,
    item: Item,
    ready: bool,
    problem: Option<String>,
}

impl ObjectTool {
    pub(in crate::app) fn picture_access(
        &mut self,
        page: i32,
        item: Item,
        problem: Option<String>,
    ) {
        if let Some(probe) = &mut self.inspected
            && (probe.page, probe.item) == (page, item)
        {
            probe.problem = problem;
            probe.ready = true;
        }
    }
}

pub(in crate::app) struct Editor {
    draft: Box<Draft>,
    texture: TextureHandle,
    crop: Rect,
    drag: Option<CropDrag>,
}

#[derive(Clone, Copy, PartialEq)]
enum Handle {
    Draw,
    Move,
    Size(i8, i8),
}

struct CropDrag {
    start: Pos2,
    before: Rect,
    handle: Handle,
}

fn handle_at(pointer: Pos2, crop: Rect, full: bool) -> Handle {
    let edge = |v: f32, start: f32, end: f32| {
        if (v - start).abs() <= 9. && v <= 0.5 * (start + end) {
            -1
        } else if (v - end).abs() <= 9. {
            1
        } else {
            0
        }
    };
    if crop.expand(9.).contains(pointer) {
        let x = edge(pointer.x, crop.left(), crop.right());
        let y = edge(pointer.y, crop.top(), crop.bottom());
        if (x, y) != (0, 0) {
            return Handle::Size(x, y);
        }
        if !full && crop.contains(pointer) {
            return Handle::Move;
        }
    }
    Handle::Draw
}

impl Handle {
    fn cursor(self) -> CursorIcon {
        match self {
            Self::Move => CursorIcon::Move,
            Self::Draw => CursorIcon::Crosshair,
            Self::Size(0, _) => CursorIcon::ResizeVertical,
            Self::Size(_, 0) => CursorIcon::ResizeHorizontal,
            Self::Size(x, y) if x == y => CursorIcon::ResizeNwSe,
            Self::Size(..) => CursorIcon::ResizeNeSw,
        }
    }
}

impl CropDrag {
    fn update(&self, at: Pos2, min: Vec2) -> Rect {
        let rect = self.before;
        let delta = at - self.start;
        match self.handle {
            Handle::Draw => Rect::from_two_pos(at, self.start),
            Handle::Move => rect
                .translate(delta.clamp(-rect.min.to_vec2(), Vec2::splat(1.) - rect.max.to_vec2())),
            Handle::Size(x, y) => {
                let mut out = rect;
                for (axis, side) in [x, y].into_iter().enumerate() {
                    if side < 0 {
                        out.min[axis] = (rect.min[axis] + delta[axis])
                            .clamp(0., (rect.max[axis] - min[axis]).max(0.));
                    }
                    if side > 0 {
                        out.max[axis] = (rect.max[axis] + delta[axis])
                            .clamp((rect.min[axis] + min[axis]).min(1.), 1.);
                    }
                }
                out
            }
        }
    }
}

impl Reader {
    fn pick_replacement(&mut self, item: Item) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("PNG / JPEG", &["png", "jpg", "jpeg"])
            .pick_file()
        {
            self.request(Request::PreparePicture(self.page, item, Some(path)));
        }
    }

    pub(super) fn image_actions(&mut self, ui: &mut Ui, item: Item) {
        if self
            .object_tool
            .inspected
            .as_ref()
            .is_none_or(|probe| (probe.page, probe.item) != (self.page, item))
            && !self.busy
            && self.object_tool.drag.is_none()
            && self.access().edit
            && self.send(Request::InspectPicture(self.page, item))
        {
            self.object_tool.inspected = Some(Inspection {
                page: self.page,
                item,
                ready: false,
                problem: None,
            });
        }
        let state = self
            .object_tool
            .inspected
            .as_ref()
            .filter(|probe| (probe.page, probe.item) == (self.page, item) && probe.ready);
        if let Some(reason) = state.and_then(|probe| probe.problem.as_deref()) {
            ui.label(RichText::new(reason).color(Palette::current(ui.ctx()).muted));
            return;
        }
        let enabled =
            state.is_some() && !self.busy && self.access().edit && self.object_tool.drag.is_none();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(enabled, button("替換圖片…"))
                .on_hover_text("選擇 PNG 或 JPEG 並預覽")
                .clicked()
            {
                self.pick_replacement(item);
            }
            if ui
                .add_enabled(enabled, button("裁切圖片"))
                .on_hover_text("框選保留區域")
                .clicked()
            {
                self.request(Request::PreparePicture(self.page, item, None));
            }
        });
    }

    pub(in crate::app) fn receive_picture(
        &mut self,
        ctx: &Context,
        draft: Box<Draft>,
        preview: ColorImage,
    ) {
        self.busy = false;
        if self.editing
            && self.tool == PageTool::Object
            && self.page == draft.page
            && self.selected_object() == Some(draft.item)
            && self.access().edit
        {
            self.object_tool.picture = Some(Editor {
                draft,
                texture: ctx.load_texture("picture-preview", preview, TextureOptions::LINEAR),
                crop: FULL,
                drag: None,
            });
        }
    }

    pub(in crate::app) fn picture_dialog(&mut self, ctx: &Context) {
        let Some(editor) = &mut self.object_tool.picture else {
            return;
        };
        let replacing = editor.draft.replacing;
        let colors = Palette::current(ctx);
        let screen = ctx.content_rect().size();
        let width = (screen.x - 70.).clamp(280., 680.);
        let height = (screen.y - 216.).clamp(100., 460.);
        let mut apply = false;
        let mut cancel = false;
        let mut editing_margins = false;
        let response = Modal::new(Id::new("edit-picture")).show(ctx, |ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                ui.heading(if replacing {
                    "替換圖片"
                } else {
                    "裁切圖片"
                });
                let size = (editor.draft.dimensions() * editor.crop.size()).round();
                ui.label(
                    RichText::new(format!("{:.0} × {:.0} px", size.x, size.y)).color(colors.muted),
                );
                if !replacing {
                    ui.add_space((ui.available_width() - 363.).max(0.));
                    ui.add_enabled_ui(editor.drag.is_none(), |ui| {
                        editing_margins = editor.margins(ui);
                    });
                }
            });
            ui.label(if replacing {
                "新圖片會保持比例並置中於原框，其他位置使用的同一張圖不受影響。"
            } else {
                "拖曳框選或輸入各邊要裁去的像素。拖動邊角微調，拖動框內移動選區。"
            });
            editor.canvas(ui, vec2(width, height), colors);
            ui.label(
                RichText::new("原始資料可能保留在 PDF 中。移除敏感內容請使用「永久遮蔽內容」。")
                    .color(colors.muted),
            );
            ui.horizontal(|ui| {
                let valid = editor.drag.is_none() && (replacing || editor.crop != FULL);
                apply = ui
                    .add_enabled(
                        valid,
                        primary(
                            if replacing {
                                "套用替換"
                            } else {
                                "套用裁切"
                            },
                            colors,
                        ),
                    )
                    .clicked();
                if !replacing
                    && ui
                        .add_enabled(editor.crop != FULL, button("重設"))
                        .clicked()
                {
                    editor.crop = FULL;
                }
                cancel = ui.button("取消").clicked();
                if valid && !editing_margins && !cancel && (replacing || editor.crop != FULL) {
                    apply |= keyboard::take(ui.ctx(), Key::Enter, false, false);
                }
            });
        });
        if apply {
            let Some(editor) = self.object_tool.picture.take() else {
                return;
            };
            let item = editor.draft.item;
            if self.selected_object() == Some(item)
                && self.page == editor.draft.page
                && self.request(Request::Edit(
                    self.page,
                    Edit::ModifyPicture(editor.draft, editor.crop),
                ))
            {
                self.object_tool.pending = Some(item);
            }
        } else if cancel || response.should_close() {
            self.object_tool.picture = None;
        }
    }
}

impl Editor {
    fn margins(&mut self, ui: &mut Ui) -> bool {
        let size = self.draft.dimensions();
        let mut editing = false;
        ui.spacing_mut().interact_size.x = 44.;
        ui.spacing_mut().item_spacing.x = 5.;
        ui.label("裁去");
        for (side, axis, start) in [
            ("左", 0, true),
            ("上", 1, true),
            ("右", 0, false),
            ("下", 1, false),
        ] {
            let total = size[axis].round() as u32;
            let low = (self.crop.min[axis] * size[axis]).round() as u32;
            let high = (self.crop.max[axis] * size[axis]).round() as u32;
            let mut margin = if start { low } else { total - high };
            let limit = if start { high } else { total - low };
            ui.label(side);
            let response = ui.add(
                DragValue::new(&mut margin)
                    .speed(1.)
                    .range(0..=limit.saturating_sub(1)),
            );
            let hint = format!("{side}側裁去像素");
            keyboard::named(&response, &hint, "");
            editing |= response.has_focus() || response.lost_focus() || response.changed();
            if response.changed() {
                if start {
                    self.crop.min[axis] = margin as f32 / size[axis];
                } else {
                    self.crop.max[axis] = (total - margin) as f32 / size[axis];
                }
            }
            response.on_hover_text(hint);
        }
        editing
    }

    fn canvas(&mut self, ui: &mut Ui, size: Vec2, colors: Palette) {
        let sense = if self.draft.replacing {
            Sense::hover()
        } else {
            Sense::drag()
        };
        let (area, response) = ui.allocate_exact_size(size, sense);
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 5., colors.workspace);
        let frame = scale_to(area.shrink(13.), self.draft.frame_size);
        let image = if self.draft.replacing {
            scale_to(frame, self.draft.dimensions())
        } else {
            frame
        };
        // A small checkerboard distinguishes transparent pixels from white
        // pixels, independently of the active application theme.
        let check = painter.with_clip_rect(painter.clip_rect().intersect(frame));
        let tile = 12.;
        check.rect_filled(frame, 0., Color32::from_gray(232));
        for y in 0..(frame.height() / tile).ceil() as usize {
            for x in (y % 2..(frame.width() / tile).ceil() as usize).step_by(2) {
                let at = frame.min + vec2(x as f32, y as f32) * tile;
                check.rect_filled(
                    Rect::from_min_size(at, Vec2::splat(tile)),
                    0.,
                    Color32::from_gray(210),
                );
            }
        }
        painter.image(self.texture.id(), image, FULL, Color32::WHITE);
        if self.draft.replacing {
            painter.rect_stroke(
                frame,
                0.,
                Stroke::new(1.5f32, colors.action),
                StrokeKind::Outside,
            );
            return;
        }
        self.interact(ui, &response, image);
        paint_crop(&painter, image, annotation_pixels(image, self.crop));
    }

    fn interact(&mut self, ui: &Ui, response: &Response, image: Rect) {
        let hit = |p| handle_at(p, annotation_pixels(image, self.crop), self.crop == FULL);
        let normalize = |p: Pos2| {
            ((p - image.min) / image.size())
                .clamp(Vec2::ZERO, Vec2::splat(1.))
                .to_pos2()
        };
        if response.drag_started_by(PointerButton::Primary)
            && let Some(start) = ui
                .input(|i| i.pointer.press_origin())
                .filter(|p| image.expand(10.).contains(*p))
        {
            self.drag = Some(CropDrag {
                start: normalize(start),
                before: self.crop,
                handle: hit(start),
            });
        }
        if let Some(drag) = &self.drag {
            ui.ctx().set_cursor_icon(drag.handle.cursor());
            if let Some(at) = response.interact_pointer_pos() {
                let raw = drag.update(normalize(at), Vec2::splat(1.) / self.draft.dimensions());
                if let Some(crop) = self.draft.snapped(raw) {
                    self.crop = crop;
                }
            }
            if response.drag_stopped_by(PointerButton::Primary)
                || ui.input(|i| !i.focused || !i.pointer.primary_down())
            {
                self.drag = None;
            }
        } else if let Some(at) = response
            .hover_pos()
            .filter(|p| image.expand(10.).contains(*p))
        {
            ui.ctx().set_cursor_icon(hit(at).cursor());
        }
    }
}

fn paint_crop(painter: &Painter, image: Rect, rect: Rect) {
    let shade = Color32::from_black_alpha(158);
    for outside in [
        Rect::from_min_max(image.min, pos2(image.right(), rect.top())),
        Rect::from_min_max(pos2(image.left(), rect.bottom()), image.max),
        Rect::from_min_max(pos2(image.left(), rect.top()), rect.left_bottom()),
        Rect::from_min_max(rect.right_top(), pos2(image.right(), rect.bottom())),
    ] {
        painter.rect_filled(outside, 0., shade);
    }
    let accent = Color32::from_rgb(24, 85, 203);
    painter.rect_stroke(
        rect,
        0.,
        Stroke::new(4f32, Color32::WHITE),
        StrokeKind::Outside,
    );
    painter.rect_stroke(rect, 0., Stroke::new(2f32, accent), StrokeKind::Outside);
    for y in [0., 0.5, 1.] {
        for x in [0., 0.5, 1.] {
            if x == 0.5 && y == 0.5 {
                continue;
            }
            let center = rect.min + rect.size() * vec2(x, y);
            let handle = Rect::from_center_size(center, Vec2::splat(10.));
            painter.rect_filled(handle, 2., Color32::WHITE);
            painter.rect_stroke(handle, 2., Stroke::new(2f32, accent), StrokeKind::Inside);
        }
    }
}
