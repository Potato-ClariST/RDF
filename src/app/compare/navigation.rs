//! Navigation shares the pair order and normalised regions used by the report
//! and image panels. Filtering changes the stops, never the document scale.
use super::*;

#[cfg(test)]
mod tests;

const MAP_WIDTH: f32 = 30.;
const TRACK_WIDTH: f32 = 16.;
const GAP: f32 = 6.;
pub(super) const WIDTH: f32 = 2. * (MAP_WIDTH + GAP) + TRACK_WIDTH;

#[derive(Default)]
pub(super) struct State {
    grab_offset: f32,
    zoom_before_drag: Option<Pos2>,
    wheel: f32,
    cancelled: bool,
}

pub(super) struct Guide<'a> {
    pub rows: &'a [Row],
    pub items: &'a [usize],
    pub position: usize,
    pub verified: &'a HashSet<PairId>,
}

#[derive(Clone, Copy)]
struct Tracks {
    page: Rect,
    document: Rect,
    scroll: Rect,
}

impl Tracks {
    fn new(start: Pos2, height: f32) -> Self {
        let page = Rect::from_min_size(start, vec2(MAP_WIDTH, height));
        let document = page.translate(vec2(MAP_WIDTH + GAP, 0.));
        let scroll = Rect::from_min_size(
            document.right_top() + vec2(GAP, 0.),
            vec2(TRACK_WIDTH, height),
        );
        Self {
            page,
            document,
            scroll,
        }
    }

    fn thumb(self, row: usize, count: usize) -> Rect {
        let height = (self.scroll.height() / count as f32).max(20.);
        let t = row as f32 / (count - 1).max(1) as f32;
        let y = self.scroll.top() + (self.scroll.height() - height) * t;
        Rect::from_min_size(pos2(self.scroll.left(), y), vec2(TRACK_WIDTH, height))
    }
}

impl Guide<'_> {
    fn current(&self) -> usize {
        self.items[self.position]
    }

    fn nearest(&self, row: f32) -> usize {
        self.items
            .iter()
            .copied()
            .min_by(|a, b| ((*a as f32 - row).abs()).total_cmp(&(*b as f32 - row).abs()))
            .unwrap_or(self.current())
    }

    fn map_index(&self, map: Rect, y: f32) -> usize {
        self.nearest((y - map.top()) / map.height() * self.rows.len() as f32 - 0.5)
    }

    fn thumb_index(&self, track: Rect, thumb: Rect, y: f32) -> usize {
        let height = (track.height() - thumb.height()).max(1.);
        self.nearest(
            (y - track.top() - thumb.height() * 0.5) / height * (self.rows.len() - 1) as f32,
        )
    }

    fn step(&self, forward: bool) -> usize {
        let pos = if forward {
            (self.position + 1).min(self.items.len() - 1)
        } else {
            self.position.saturating_sub(1)
        };
        self.items[pos]
    }

    fn describe(&self, i: usize) -> String {
        let row = &self.rows[i];
        let id = row.link.id;
        let page = |page: Option<usize>| page.map_or_else(|| "—".into(), |p| (p + 1).to_string());
        let review = if self.verified.contains(&id) {
            " · 已覆核"
        } else if row.link.confidence.uncertain() {
            " · 待覆核"
        } else {
            ""
        };
        format!(
            "原檔 {}  →  新檔 {}　{}{}",
            page(id.old),
            page(id.new),
            row.label(),
            review
        )
    }

    fn keyboard(&self, ctx: &Context, zoom: &mut Option<Pos2>) -> Option<usize> {
        let key = |key| keyboard::take(ctx, key, false, false);
        if key(Key::Home) {
            return self.items.first().copied();
        }
        if key(Key::End) {
            return self.items.last().copied();
        }
        if key(Key::PageUp) {
            return Some(self.step(false));
        }
        if key(Key::PageDown) {
            return Some(self.step(true));
        }
        let down = key(Key::ArrowDown);
        if down || key(Key::ArrowUp) {
            if let Some(point) = next_region(&self.rows[self.current()], *zoom, down) {
                *zoom = Some(point);
                ctx.request_repaint();
            } else {
                return Some(self.step(down));
            }
        }
        None
    }

    pub(super) fn show(
        &self,
        ui: &mut Ui,
        pages: Rect,
        zoom: &mut Option<Pos2>,
        state: &mut State,
    ) -> Option<usize> {
        let t = Tracks::new(
            pos2(ui.max_rect().right() - WIDTH, pages.top()),
            pages.height(),
        );
        let current = self.current();
        let row = &self.rows[current];
        let thumb = t.thumb(current, self.rows.len());
        let page = control(
            ui,
            "page",
            t.page,
            "本頁差異",
            if row.diff.areas.iter().all(Vec::is_empty) {
                "本頁沒有局部標記。按下同步放大頁面中央或還原。"
            } else {
                "按下同步放大下一處差異。上下鍵切換位置，按顯示全頁還原。"
            },
        );
        let document = control(
            ui,
            "document",
            t.document,
            "全文差異",
            &format!("{}。按下前往下一項，左右鍵換頁。", self.describe(current)),
        );
        let scroll = control(
            ui,
            "scroll",
            t.scroll,
            "比較捲軸",
            &format!(
                "第 {} 項，共 {} 項。按下前往下一項，Home 和 End 跳至首尾。",
                self.position + 1,
                self.items.len()
            ),
        );
        let mut target = None;
        let mut preview = None;
        let mut dragging = false;
        if ui.is_enabled() {
            let lost_focus = ui.input(|i| {
                !i.focused
                    || i.events
                        .iter()
                        .any(|e| matches!(e, Event::WindowFocused(false)))
            });
            let controls = [&page, &document, &scroll];
            dragging = controls.iter().any(|r| r.dragged() || r.drag_stopped());
            if page.drag_started_by(PointerButton::Primary) {
                state.zoom_before_drag = *zoom;
            }
            if controls.iter().any(|r| r.drag_started()) {
                state.cancelled = false;
            }
            // Escape stops egui's drag without a release. Cancel before the
            // enclosing modal sees it, and also discard a drag on Alt+Tab.
            if dragging
                && (keyboard::take(ui.ctx(), Key::Escape, false, false)
                    || lost_focus
                    || controls
                        .iter()
                        .any(|r| r.drag_stopped() && !r.drag_stopped_by(PointerButton::Primary)))
            {
                state.cancelled = true;
                if page.dragged() || page.drag_stopped() {
                    *zoom = state.zoom_before_drag;
                    ui.ctx().request_repaint();
                }
                if lost_focus {
                    ui.ctx().stop_dragging();
                }
            }
            if lost_focus {
                state.wheel = 0.;
            }
            if !dragging && invoked(&page) {
                *zoom = next_region(row, *zoom, true)
                    .or_else(|| zoom.is_none().then_some(pos2(0.5, 0.5)));
                ui.ctx().request_repaint();
            } else if !lost_focus
                && (page.clicked_by(PointerButton::Primary)
                    || (page.dragged_by(PointerButton::Primary) && !state.cancelled))
                && let Some(pos) = page.interact_pointer_pos()
            {
                *zoom = Some(local_point(row, t.page, pos, *zoom, page.clicked()));
                ui.ctx().request_repaint();
            }
            for response in [&document, &scroll] {
                let is_thumb = response.id == scroll.id;
                if !dragging && invoked(response) {
                    target = Some(self.items[(self.position + 1) % self.items.len()]);
                    continue;
                }
                if response.drag_started_by(PointerButton::Primary) {
                    state.grab_offset = ui
                        .input(|i| i.pointer.press_origin())
                        .filter(|p| is_thumb && thumb.contains(*p))
                        .map_or(0., |p| p.y - thumb.center().y);
                }
                let moving = response.dragged_by(PointerButton::Primary);
                let released = response.drag_stopped_by(PointerButton::Primary);
                let clicked = response.clicked_by(PointerButton::Primary);
                let point = if moving || released || clicked {
                    response.interact_pointer_pos()
                } else {
                    response.hover_pos()
                };
                if let Some(pos) = point {
                    let index = if !is_thumb {
                        self.map_index(t.document, pos.y)
                    } else if !dragging && thumb.contains(pos) {
                        current
                    } else {
                        self.thumb_index(
                            t.scroll,
                            thumb,
                            pos.y - if dragging { state.grab_offset } else { 0. },
                        )
                    };
                    if !lost_focus && (clicked || (released && !state.cancelled)) {
                        target = Some(index);
                    } else if moving && !state.cancelled {
                        preview = Some(index);
                    } else if response.hovered() && !dragging {
                        response.clone().on_hover_text(format!("{}\n左 − 原檔 · 右 + 新檔 · 實心菱形待覆核\n點按或拖曳換頁，Home / End 跳至首尾", self.describe(index)));
                    }
                }
            }
            if !dragging && !lost_focus {
                target = target.or_else(|| self.keyboard(ui.ctx(), zoom));
                if ui.rect_contains_pointer(pages.union(t.scroll))
                    && let Some(down) = state.scroll(ui.ctx())
                {
                    target.get_or_insert(self.step(down));
                }
            }
        }
        let colors = Palette::current(ui.ctx());
        let inks = if ui.ctx().theme() == Theme::Dark {
            [
                Color32::from_rgb(255, 119, 124),
                Color32::from_rgb(69, 218, 153),
            ]
        } else {
            [
                Color32::from_rgb(192, 36, 50),
                Color32::from_rgb(0, 120, 78),
            ]
        };
        let p = ui.painter();
        for (map, name, response) in [(t.page, "本頁", &page), (t.document, "全文", &document)]
        {
            paint_map(p, map, name, &colors, inks);
            if response.has_focus() {
                p.rect_stroke(
                    map.expand(2.),
                    3.,
                    Stroke::new(1.5_f32, colors.accent),
                    StrokeKind::Outside,
                );
            }
        }
        paint_local(p, t.page, row, *zoom, &colors, inks);
        self.paint_document(p, t.document, &colors, inks);
        p.rect_filled(t.scroll.shrink2(vec2(3., 0.)), 5., colors.workspace);
        let thumb = t.thumb(preview.unwrap_or(current), self.rows.len());
        let active = scroll.has_focus() || scroll.hovered() || preview.is_some();
        let thumb_color = if active {
            colors.accent
        } else if self.items.len() > 1 {
            colors.muted
        } else {
            colors.border
        };
        p.rect_filled(
            thumb.shrink2(vec2(if active { 2. } else { 3. }, 0.)),
            6.,
            thumb_color,
        );
        if let Some(index) = preview {
            let y = thumb
                .center()
                .y
                .clamp(t.page.top() + 14., t.page.bottom() - 14.);
            let label =
                p.layout_no_wrap(self.describe(index), FontId::proportional(13.), colors.text);
            let rect = Rect::from_min_size(
                pos2(
                    t.page.left() - 12. - label.size().x,
                    y - label.size().y * 0.5,
                ),
                label.size(),
            );
            p.rect(
                rect.expand(5.),
                4.,
                colors.surface,
                Stroke::new(1_f32, colors.accent),
                StrokeKind::Inside,
            );
            p.galley(rect.min, label, colors.text);
        }
        page.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("左 − 原檔，右 + 新檔。點選色帶同步放大，拖曳移動。↑ ↓ 切換本頁差異。");
        document.on_hover_cursor(CursorIcon::PointingHand);
        scroll.on_hover_cursor(if dragging {
            CursorIcon::Grabbing
        } else {
            CursorIcon::Grab
        });
        target.filter(|&i| i != current)
    }

    fn paint_document(&self, painter: &Painter, map: Rect, colors: &Palette, inks: [Color32; 2]) {
        let h = map.height() / self.rows.len() as f32;
        let center = |i: usize| map.top() + (i as f32 + 0.5) * h;
        let band = |i| span(map, center(i), (h * 0.72).clamp(1.5, 10.));
        let p = painter.with_clip_rect(map);
        for (i, row) in self.rows.iter().enumerate() {
            let id = row.link.id;
            let rect = band(i);
            if row.changed() || id.old.is_none() || id.new.is_none() {
                for (side, exists) in [id.old, id.new].into_iter().enumerate() {
                    if exists.is_some() {
                        p.rect_filled(lane(rect, side), 1., inks[side]);
                    }
                }
            } else if row.link.moved {
                p.rect_filled(rect.shrink2(vec2(5., 0.)), 1., colors.muted);
            }
            if row.link.confidence.uncertain() {
                let c = rect.center();
                let r = (h * 0.35).clamp(1.5, 4.);
                let checked = self.verified.contains(&id);
                p.add(Shape::convex_polygon(
                    vec![
                        c - vec2(r, 0.),
                        c - vec2(0., r),
                        c + vec2(r, 0.),
                        c + vec2(0., r),
                    ],
                    if checked { colors.surface } else { colors.text },
                    Stroke::new(
                        1_f32,
                        if checked {
                            colors.muted
                        } else {
                            colors.surface
                        },
                    ),
                ));
            }
        }
        let active = span(map, center(self.current()), (h * 0.72).clamp(2., 10.) + 5.);
        focus(painter, active, colors);
    }
}

impl State {
    fn scroll(&mut self, ctx: &Context) -> Option<bool> {
        let delta = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::MouseWheel {
                        unit,
                        delta,
                        modifiers,
                    } if modifiers.is_none() && delta.y.abs() > delta.x.abs() => Some(match unit {
                        MouseWheelUnit::Point => delta.y / 32.,
                        MouseWheelUnit::Line | MouseWheelUnit::Page => delta.y,
                    }),
                    _ => None,
                })
                .sum::<f32>()
        });
        if delta == 0. {
            return None;
        }
        if self.wheel.signum() != delta.signum() {
            self.wheel = 0.;
        }
        self.wheel += delta;
        if self.wheel.abs() < 1. {
            return None;
        }
        self.wheel = 0.;
        Some(delta < 0.)
    }
}

// Enter, Space and UIA Invoke are independent of the last pointer position.
fn invoked(response: &Response) -> bool {
    if !response.clicked() || response.clicked_by(PointerButton::Primary) {
        return false;
    }
    // A UIA click and Enter on an old focused button may share one pass.
    // Prefer the explicit click, otherwise check focus after all three controls.
    let explicit = response.ctx.input(|i| {
        i.events.iter().rev().find_map(|e| match e {
            Event::AccessKitActionRequest(r) if r.action == accesskit::Action::Click => {
                Some(r.target)
            }
            _ => None,
        })
    });
    explicit.map_or_else(
        || response.has_focus(),
        |id| id == accesskit::NodeId::from(response.id.value()),
    )
}

pub(super) fn is_rail(id: Id) -> bool {
    ["page", "document", "scroll"]
        .iter()
        .any(|key| Id::new(("compare-rail", key)) == id)
}

fn control(ui: &mut Ui, key: &str, rect: Rect, label: &str, description: &str) -> Response {
    let response = ui.interact(
        rect,
        Id::new(("compare-rail", key)),
        Sense::click_and_drag(),
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, response.enabled(), label));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label(label);
        node.set_description(description);
    });
    response
}

fn by_position(a: &Pos2, b: &Pos2) -> std::cmp::Ordering {
    a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x))
}

fn next_region(row: &Row, zoom: Option<Pos2>, down: bool) -> Option<Pos2> {
    let mut points: Vec<_> = row
        .diff
        .areas
        .iter()
        .flatten()
        .map(|r| r.center())
        .collect();
    points.sort_by(by_position);
    points.dedup();
    if !down {
        points.reverse();
    }
    points
        .iter()
        .copied()
        .find(|p| {
            zoom.is_none_or(|z| {
                if down {
                    by_position(p, &z).is_gt()
                } else {
                    by_position(p, &z).is_lt()
                }
            })
        })
        .or_else(|| points.first().copied())
}

fn local_point(row: &Row, map: Rect, pos: Pos2, zoom: Option<Pos2>, snap: bool) -> Pos2 {
    let y = ((pos.y - map.top()) / map.height()).clamp(0., 1.);
    let side = usize::from(pos.x >= map.center().x);
    if snap {
        // Resolve overlapping marks on one line by repeated clicks.
        let mut hits: Vec<_> = row.diff.areas[side]
            .iter()
            .filter(|r| y >= r.top() - 3. / map.height() && y <= r.bottom() + 3. / map.height())
            .map(|r| r.center())
            .collect();
        hits.sort_by(by_position);
        hits.dedup();
        if !hits.is_empty() {
            let i = hits
                .iter()
                .position(|p| Some(*p) == zoom)
                .map_or(0, |i| (i + 1) % hits.len());
            return hits[i];
        }
    }
    pos2(zoom.map_or(0.5, |p| p.x), y)
}

fn span(rect: Rect, center: f32, height: f32) -> Rect {
    let height = height.min(rect.height());
    let y = (center - height * 0.5).clamp(rect.top(), rect.bottom() - height);
    Rect::from_min_size(pos2(rect.left(), y), vec2(rect.width(), height))
}
fn lane(map: Rect, side: usize) -> Rect {
    let width = map.width() * 0.5 - 3.;
    let left = if side == 0 {
        map.left() + 2.
    } else {
        map.center().x + 1.
    };
    Rect::from_min_size(pos2(left, map.top()), vec2(width, map.height()))
}
fn focus(p: &Painter, area: Rect, colors: &Palette) {
    p.rect_stroke(
        area.expand(0.75),
        2.,
        Stroke::new(1.5_f32, colors.accent),
        StrokeKind::Inside,
    );
    let c = area.left_center();
    p.add(Shape::convex_polygon(
        vec![c - vec2(4., 4.), c + vec2(1., 0.), c - vec2(4., -4.)],
        colors.accent,
        Stroke::NONE,
    ));
}

fn paint_map(p: &Painter, map: Rect, name: &str, colors: &Palette, inks: [Color32; 2]) {
    p.text(
        map.center_top() - vec2(0., 12.),
        Align2::CENTER_CENTER,
        name,
        FontId::proportional(13.),
        colors.text,
    );
    p.rect_filled(map, 3., colors.workspace);
    p.line_segment(
        [map.center_top(), map.center_bottom()],
        Stroke::new(1_f32, colors.border),
    );
    for (side, ink) in inks.into_iter().enumerate() {
        let c = lane(map, side).center_bottom() + vec2(0., 11.);
        p.line_segment(
            [c - vec2(4., 0.), c + vec2(4., 0.)],
            Stroke::new(1.8_f32, ink),
        );
        if side == 1 {
            p.line_segment(
                [c - vec2(0., 4.), c + vec2(0., 4.)],
                Stroke::new(1.8_f32, ink),
            );
        }
    }
}

fn paint_local(
    p: &Painter,
    map: Rect,
    row: &Row,
    zoom: Option<Pos2>,
    colors: &Palette,
    inks: [Color32; 2],
) {
    let id = row.link.id;
    for (side, ink) in inks.into_iter().enumerate() {
        if [id.old, id.new][side].is_none() {
            continue;
        }
        let track = lane(map, side);
        if id.old.is_none() || id.new.is_none() || row.diff.geometry {
            p.rect_filled(track, 1., ink.gamma_multiply(0.18));
            p.rect_stroke(track, 1., Stroke::new(1.5_f32, ink), StrokeKind::Inside);
        }
        for region in &row.diff.areas[side] {
            let center = track.top() + region.center().y * track.height();
            let height = (region.height() * track.height()).max(3.);
            p.rect_filled(span(track, center, height), 1., ink);
        }
    }
    if let Some(point) = zoom {
        let center = map.top() + point.y * map.height();
        focus(p, span(map, center, 6.), colors);
    }
}
