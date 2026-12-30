//! Fill & Sign is page artwork. The certificate dialog remains independent.
use super::*;
use crate::marks::{
    Art, PAD, Placement, Symbol,
    local::{Slot, Store},
};
use crate::protection::Secret;
use anyhow::{Result, ensure};
use std::sync::Arc;

mod dialog;
#[cfg(test)]
mod tests;
use dialog::{Action, Dialog};

struct Pending {
    name: &'static str,
    width: f32,
    art: Arc<Art>,
    texture: TextureHandle,
}

fn texture(ctx: &Context, art: &Art) -> TextureHandle {
    ctx.load_texture("fill-sign", art.preview(), TextureOptions::LINEAR)
}

#[derive(Default)]
pub(super) struct Marks {
    store: Store,
    dialog: Option<Dialog>,
    pending: Option<Pending>,
}

impl Marks {
    pub(super) fn new(profile: Option<&Path>) -> Self {
        Self {
            store: Store::new(profile),
            ..Self::default()
        }
    }

    pub(super) fn showing(&self) -> bool {
        self.dialog.is_some()
    }

    pub(super) fn dismiss(&mut self) {
        self.dialog = None;
        self.pending = None;
    }

    pub(super) fn drop_pending(&mut self) {
        self.pending = None;
    }

    pub(super) fn contact_button(&mut self, ui: &mut Ui) -> bool {
        if ui
            .button("選用常用資料…")
            .on_hover_text("逐欄選擇，核對內容後按「套用」")
            .clicked()
        {
            self.dialog = Some(Dialog::new(ui.ctx(), &self.store, Some(Slot::Name), true));
            return true;
        }
        false
    }
}

impl Reader {
    pub(super) fn open_marks(&mut self, ctx: &Context) {
        if self.busy || self.redactions.is_some() {
            return;
        }
        let slot = if self.count() > 0 && self.access().edit {
            Slot::Signature
        } else {
            Slot::Name
        };
        self.set_tool(PageTool::Select);
        self.marks.dialog = Some(Dialog::new(ctx, &self.marks.store, Some(slot), false));
    }

    pub(super) fn mark_dialog(&mut self, ctx: &Context) {
        let allow_place =
            self.count() > 0 && self.access().edit && !self.busy && self.redactions.is_none();
        let allow_fill = !self.busy
            && self.access().fill
            && matches!(
                &self.draft,
                Some(TextDraft {
                    target: TextTarget::Form { .. },
                    ..
                })
            );
        let Some(mut dialog) = self.marks.dialog.take() else {
            return;
        };
        match dialog.show(ctx, &mut self.marks.store, allow_place, allow_fill) {
            Action::Keep => self.marks.dialog = Some(dialog),
            Action::Close => {}
            Action::Ready(mark) if allow_place => {
                self.editing = true;
                self.page_tools_open = false;
                self.set_tool(PageTool::Mark);
                self.marks.pending = Some(mark);
                self.status = "點擊頁面放置標記，按 Esc 取消".into();
                self.error = None;
            }
            Action::Contact(value) if allow_fill => {
                if let Some(draft) = &mut self.draft {
                    draft.value = value.to_string();
                    draft.focus = true;
                    self.error = None;
                }
            }
            Action::Stored(slot) => {
                self.status = format!("{}已更新，填表時可逐欄選用", slot.label())
            }
            _ => {}
        }
    }

    pub(super) fn mark_controls(&mut self, ui: &mut Ui, colors: Palette) {
        if let Some(mark) = &mut self.marks.pending {
            ui.label(RichText::new(mark.name).strong());
            ui.horizontal(|ui| {
                ui.label("寬度");
                ui.add(
                    DragValue::new(&mut mark.width)
                        .range(5.0..=500.0)
                        .suffix(" pt"),
                );
            });
            ui.label(
                RichText::new("點擊放置，拖曳角點調整大小。按 Esc 取消。").color(colors.muted),
            );
            if ui.button("取消放置").clicked() {
                self.set_tool(PageTool::Select);
                self.status.clear();
            }
        }
    }

    pub(super) fn mark_overlay(&self, ui: &Ui, page: i32, rect: Rect, point: Pos2) {
        let Some(mark) = &self.marks.pending else {
            return;
        };
        let Some(size) = self
            .page_sizes
            .get(page as usize)
            .copied()
            .or_else(|| self.page_text.get(&page)?.as_ref().map(|layer| layer.size))
        else {
            return;
        };
        if !size.is_finite() || size.min_elem() <= 0. {
            return;
        }
        let area = mark
            .art
            .bounds(size, normalized_position(rect, point), mark.width);
        let screen = annotation_pixels(rect, area);
        ui.painter().image(
            mark.texture.id(),
            screen,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::from_white_alpha(213),
        );
        ui.painter().rect_stroke(
            screen,
            1.,
            Stroke::new(1.0_f32, Palette::current(ui.ctx()).accent),
            StrokeKind::Outside,
        );
    }

    pub(super) fn place_mark(&mut self, center: Pos2) {
        if self.busy || !self.editing || !self.access().edit || self.tool != PageTool::Mark {
            return;
        }
        let Some(mark) = &self.marks.pending else {
            return;
        };
        let Some(size) = self.pdf_size() else {
            self.error = Some("正在讀取頁面尺寸，請稍後再試".into());
            return;
        };
        let bounds = mark.art.bounds(size, center, mark.width);
        self.request(Request::Edit(
            self.page,
            Edit::PlaceMark(Placement {
                bounds,
                art: mark.art.clone(),
            }),
        ));
    }

    pub(super) fn placed_mark(&mut self, page: i32, item: crate::page_objects::Item) {
        if self.editing && self.page == page && self.access().edit {
            self.set_tool(PageTool::Object);
            self.object_tool.select_image(item);
        }
        self.status = "已加入頁面標記 · Ctrl+Z 復原".into();
    }
}
