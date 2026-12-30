use super::*;
use crate::{job::Job, page_objects::Kind};

impl Reader {
    pub(super) fn selected_picture(&self) -> Option<Picture> {
        match self.tool {
            PageTool::Object => {
                let item = self.selected_object()?;
                (item.kind == Kind::Image).then_some(Picture {
                    index: item.index,
                    bounds: item.bounds,
                })
            }
            PageTool::Select => self.picture,
            _ => None,
        }
    }

    pub(super) fn request_image(&mut self, source: ImageSource) {
        if !self.access().copy || self.redactions.is_some() {
            self.error = Some("此文件禁止複製內容".into());
            return;
        }
        let job = Job::default();
        if self.request(Request::CopyImage(self.page, source, job.clone())) {
            let label = match source {
                ImageSource::Picture(_) => "複製圖片",
                ImageSource::Snapshot(_) => "複製快照",
            };
            self.tools.job = Some((job, label, self.page + 1, self.page + 1));
        }
    }

    pub(super) fn copy_picture_button(&mut self, ui: &mut Ui) -> bool {
        let Some(picture) = self.selected_picture() else {
            return false;
        };
        if ui
            .add_enabled(
                !self.busy && self.access().copy && self.redactions.is_none(),
                button("複製圖片"),
            )
            .on_hover_text("複製可見的圖片，不包括重疊文字 · 最長邊 4096 像素 · Ctrl+C")
            .on_disabled_hover_text(if self.access().copy {
                "目前無法複製圖片"
            } else {
                "此文件禁止複製內容"
            })
            .clicked()
        {
            self.request_image(ImageSource::Picture(picture));
            return true;
        }
        false
    }

    pub(super) fn image_menu(&mut self, ui: &mut Ui) {
        if self.copy_picture_button(ui) {
            ui.close();
        }
        let enabled = !self.busy && self.access().copy && self.redactions.is_none();
        if ui
            .add_enabled(
                enabled,
                Button::selectable(self.tool == PageTool::Snapshot, "框選快照"),
            )
            .on_hover_text(
                "拖曳框選單頁內容，放開即複製 · 最高 300 dpi，最長邊 4096 像素 · Ctrl+Shift+C",
            )
            .on_disabled_hover_text(if self.access().copy {
                "目前無法複製快照"
            } else {
                "此文件禁止複製內容"
            })
            .clicked()
        {
            self.toggle_snapshot();
            ui.close();
        }
    }

    pub(super) fn toggle_snapshot(&mut self) {
        if self.tool == PageTool::Snapshot {
            self.cancel_snapshot();
        } else if self.access().copy && self.redactions.is_none() {
            self.set_tool(PageTool::Snapshot);
            self.error = None;
            self.status.clear();
        } else {
            self.error = Some("此文件禁止複製內容".into());
        }
    }

    pub(super) fn cancel_snapshot(&mut self) {
        self.set_tool(PageTool::Select);
        self.error = None;
        self.status = "已取消快照，剪貼簿未變更".into();
    }

    pub(super) fn snapshot_input(&mut self, ui: &Ui, rect: Rect, response: &Response) {
        if response.secondary_clicked() || !ui.input(|i| i.focused) {
            self.cancel_snapshot();
            return;
        }
        if response.drag_started_by(PointerButton::Primary) {
            self.snapshot_start = ui
                .input(|i| i.pointer.press_origin())
                .map(|pos| normalized_position(rect, rect.clamp(pos)));
            self.error = None;
        }
        let done = response.drag_stopped_by(PointerButton::Primary);
        if !done && !response.dragged_by(PointerButton::Primary) {
            if response.clicked() {
                self.error = Some("請按住滑鼠拖曳，框選要複製的內容".into());
            }
            return;
        }
        let Some(start) = self.snapshot_start else {
            return;
        };
        if let Some(end) = ui.input(|i| i.pointer.interact_pos()) {
            self.drag_box = Some(Rect::from_two_pos(
                start,
                normalized_position(rect, rect.clamp(end)),
            ));
        }
        if done {
            self.snapshot_start = None;
            if let Some(area) = self
                .drag_box
                .take()
                .filter(|area| (area.size() * rect.size()).min_elem() >= 4.)
            {
                self.set_tool(PageTool::Select);
                self.request_image(ImageSource::Snapshot(area));
            } else {
                self.error = Some("範圍太小，請重新框選，或按 Esc 取消".into());
            }
        }
    }
}
