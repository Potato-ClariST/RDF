//! A drag belongs to the canvas even after the page that started it scrolls away.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Drag {
    Tracking,
    Released { page: i32, point: Pos2, size: Vec2 },
}

impl Reader {
    pub(super) fn begin_selection(&mut self, point: Option<Pos2>, size: Vec2) {
        self.selection = self
            .active_text()
            .zip(point)
            .and_then(|(layer, point)| layer.nearest(point, size, 20.0))
            .map(|i| TextSpan {
                anchor: (self.page, i),
                end: (self.page, i),
            });
        self.selecting = self.selection.map(|_| Drag::Tracking);
        if self
            .active_text()
            .is_some_and(|layer| layer.glyphs.iter().all(|glyph| glyph.bounds.is_none()))
        {
            self.report_no_text();
        }
    }

    pub(super) fn track_selection(
        &mut self,
        ui: &Ui,
        viewport: Rect,
        canvas: Rect,
        strip: Option<&PageStrip>,
    ) {
        let Some(drag) = self.selecting.take() else {
            return;
        };
        let Some(mut span) = self.selection else {
            return;
        };
        let (page, point, size, done) = match drag {
            Drag::Released { page, point, size } => (page, point, size, true),
            Drag::Tracking => {
                let (pos, down, released, dt) = ui.input(|i| {
                    (
                        i.pointer.interact_pos(),
                        i.pointer.primary_down(),
                        i.pointer.button_released(PointerButton::Primary),
                        i.stable_dt,
                    )
                });
                let Some(pos) = pos.filter(|_| down || released) else {
                    self.selection = None;
                    return;
                };
                if down {
                    let delta = edge_delta(viewport, pos, dt);
                    if delta != Vec2::ZERO {
                        ui.scroll_with_delta(delta);
                        ui.ctx().request_repaint();
                    }
                }
                let point = viewport.clamp(pos);
                let (page, rect) = if let Some(strip) = strip {
                    let index = strip.page_at(point.y - canvas.top());
                    (
                        index as i32,
                        strip.page(index).translate(canvas.min.to_vec2()),
                    )
                } else {
                    (self.page, canvas)
                };
                (
                    page,
                    normalized_position(rect, point),
                    rect.size(),
                    released,
                )
            }
        };
        if !done {
            self.selecting = Some(Drag::Tracking);
        }
        let Some(layer) = self.page_text.get(&page) else {
            // A fast drag can beat the worker. Keep the release coordinates fixed.
            if done {
                self.selecting = Some(Drag::Released { page, point, size });
            }
            self.queue_text(page);
            return;
        };
        let Some(layer) = layer.as_ref() else {
            self.selection = None;
            self.selecting = None;
            self.error = Some("無法讀取所選頁面的文字".into());
            return;
        };
        let end = layer.nearest(point, size, f32::INFINITY).unwrap_or(0);
        if span.end != (page, end) || done {
            span.end = (page, end);
            self.selection = Some(span);
            ui.ctx().request_repaint();
        }
        if done {
            self.focus_page(page);
            if let PageTool::Markup(kind) = self.tool {
                self.mark_selection(kind);
            }
        }
    }

    pub(super) fn copy_selection(&mut self, ctx: &Context) {
        if !self.access().copy {
            self.error = Some("此文件禁止複製內容".into());
            return;
        }
        let Some(span) = self.selection else { return };
        if span.anchor.0 != span.end.0 {
            // The worker can load evicted middle pages sequentially.
            self.request(Request::CopySpan(span));
        } else if let Some(layer) = self.active_text()
            && let Some(range) = span.on_page(self.page, layer)
        {
            self.copy_result(ctx, layer.copied_text(range));
        }
    }

    pub(super) fn copy_result(&mut self, ctx: &Context, text: String) {
        if text.is_empty() {
            self.status = "所選範圍沒有可複製的文字".into();
        } else {
            ctx.copy_text(text);
            self.status = "已複製所選文字".into();
        }
    }

    pub(super) fn mark_selection(&mut self, kind: Markup) {
        if !self.access().edit || self.busy {
            return;
        }
        let Some(span) = self.selection else { return };
        let color = self.paint.markup(kind);
        let edit = if span.anchor.0 != span.end.0 {
            Edit::MarkAcross(span, kind, color)
        } else {
            let Some(range) = self.active_text().and_then(|l| span.on_page(self.page, l)) else {
                return;
            };
            Edit::Review(Review::Text(kind, range), color)
        };
        if !matches!(self.tool, PageTool::Markup(_)) {
            self.set_tool(PageTool::Select);
        }
        if self.request(Request::Edit(self.page, edit)) {
            self.selection = None;
        }
    }
}

fn edge_delta(viewport: Rect, pointer: Pos2, seconds: f32) -> Vec2 {
    let speed = |distance: f32| ((36.0 - distance) / 36.0).clamp(0., 1.).powi(2);
    let start = pointer - viewport.min;
    let end = viewport.max - pointer;
    vec2(speed(start.x) - speed(end.x), speed(start.y) - speed(end.y))
        * 900.0
        * seconds.clamp(1. / 240., 0.05)
}
