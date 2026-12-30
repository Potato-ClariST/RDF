//! Merge sources are identified by stable IDs, independent of row position.
//! The host owns the document handles and applies moves and removals.
use crate::appearance::Palette;
use eframe::egui::{self, *};
use std::{collections::BTreeMap, ops::Range};

#[derive(Clone, Debug)]
pub struct Source {
    pub id: usize,
    pub name: String,
    pub page_count: usize,
    pub current: bool,
    pub range: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// Original list gap in 0..=sources.len(), before removing the item.
    Move {
        id: usize,
        before: usize,
    },
    Remove(usize),
    /// The text of the source with this ID has already been updated.
    Range(usize),
}

/// Accept one-based page numbers and inclusive ranges. Return zero-based,
/// half-open spans in the requested order without expanding them into pages.
pub fn parse_ranges(text: &str, count: usize) -> Result<Vec<Range<usize>>, String> {
    if count == 0 {
        return Err("文件沒有頁面".into());
    }
    if text.trim().is_empty() {
        return Ok(std::iter::once(0..count).collect());
    }
    let number = |text: &str| {
        let mut value = 0usize;
        let text = text.trim();
        if text.is_empty() {
            return Err("請填寫完整頁碼".to_owned());
        }
        for ch in text.chars() {
            let n = match ch {
                '0'..='9' => ch as usize - '0' as usize,
                '０'..='９' => ch as usize - '０' as usize,
                _ => return Err("格式應為 1-3, 5".to_owned()),
            };
            value = value
                .checked_mul(10)
                .and_then(|v| v.checked_add(n))
                .ok_or_else(|| "頁碼過大".to_owned())?;
        }
        if value == 0 || value > count {
            return Err(format!("頁碼限 1 至 {count}"));
        }
        Ok(value)
    };
    let mut seen = BTreeMap::new();
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for part in text.split([',', '，', '、']) {
        let (first, last) = if let Some((a, b)) = part.split_once(['-', '－', '–', '—', '~', '～'])
        {
            (number(a)?, number(b)?)
        } else {
            let n = number(part)?;
            (n, n)
        };
        if first > last {
            return Err("範圍須由小到大".into());
        }
        // Successful intervals are disjoint. Only the rightmost interval
        // starting on or before 'last' could disprove disjointness.
        if let Some((&start, &end)) = seen.range(..=last).next_back()
            && end >= first
        {
            return Err(format!("第 {} 頁重複", first.max(start)));
        }
        seen.insert(first, last);
        if let Some(prior) = ranges.last_mut()
            && prior.end == first - 1
        {
            prior.end = last;
        } else {
            ranges.push(first - 1..last);
        }
    }
    Ok(ranges)
}

const HEIGHT: f32 = 104.;
const STEP: f32 = HEIGHT + 10.;

fn card(bounds: Rect, index: usize) -> Rect {
    Rect::from_min_size(
        bounds.min + vec2(4., index as f32 * STEP + 5.),
        vec2((bounds.width() - 8.).max(0.), HEIGHT),
    )
}

fn drop_slot(bounds: Rect, y: f32, count: usize) -> usize {
    (((y - bounds.top()) / STEP).round().max(0.) as usize).min(count)
}

#[derive(Default)]
pub struct SourceList {
    selected: Option<usize>,
    drag: Option<usize>,
    reveal: bool,
}

impl SourceList {
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn select(&mut self, id: usize) {
        self.selected = Some(id);
        self.reveal = true;
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn show(&mut self, ui: &mut Ui, sources: &mut [Source]) -> Option<Action> {
        let count = sources.len();
        if count == 0 {
            *self = Self::default();
            ui.centered_and_justified(|ui| ui.label("請新增要合併的 PDF"));
            return None;
        }
        if !sources.iter().any(|s| Some(s.id) == self.selected) {
            self.select(sources[0].id);
        }
        let enabled = ui.is_enabled() && ui.input(|i| i.focused) && !Popup::is_any_open(ui.ctx());
        if self.dragging()
            && (!enabled
                || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
                || !sources.iter().any(|s| Some(s.id) == self.drag))
        {
            self.drag = None;
        }
        let colors = Palette::current(ui.ctx());
        let base = ui.make_persistent_id("merge-sources");
        ScrollArea::vertical()
            .id_salt(base)
            .auto_shrink([false; 2])
            .animated(false)
            .scroll_source(egui::scroll_area::ScrollSource {
                drag: false,
                ..Default::default()
            })
            .show_viewport(ui, |ui, visible| {
                let size = vec2(visible.width(), visible.height().max(count as f32 * STEP));
                let (_, bounds) = ui.allocate_space(size);
                let viewport = visible
                    .translate(bounds.min.to_vec2())
                    .intersect(ui.clip_rect());
                let mut action = None;
                // Keep the tab order complete even for rows beyond the clip rect.
                for index in 0..count {
                    let row = Row {
                        rect: card(bounds, index),
                        key: base.with(sources[index].id),
                        index,
                        count,
                        colors,
                    };
                    let id = sources[index].id;
                    if self.reveal && self.selected == Some(id) {
                        ui.scroll_to_rect(row.rect, None);
                        self.reveal = false;
                    }
                    let head = row.header(ui, &sources[index], self.selected() == Some(id));
                    if enabled && (head.clicked() || head.is_pointer_button_down_on()) {
                        head.request_focus();
                        self.selected = Some(id);
                    }
                    if enabled && count > 1 && head.drag_started_by(PointerButton::Primary) {
                        self.drag = Some(id);
                    }
                    if !self.dragging() && enabled && head.has_focus() {
                        if head.gained_focus() {
                            self.selected = Some(id);
                            ui.scroll_to_rect(row.rect, None);
                        }
                        if let Some(event) = row.keys(ui, id) {
                            match event {
                                Intent::Navigate(to) => {
                                    let target = sources[to].id;
                                    self.select(target);
                                    ui.memory_mut(|m| m.request_focus(base.with(target)));
                                }
                                Intent::Edit => {
                                    ui.memory_mut(|m| m.request_focus(row.key.with("range")))
                                }
                                Intent::Action(a) => action = Some(a),
                            }
                        }
                    }
                    let field = row.range(ui, &mut sources[index]);
                    if field.gained_focus() {
                        self.selected = Some(id);
                        ui.scroll_to_rect(row.rect, None);
                    }
                    if field.changed() {
                        self.selected = Some(id);
                        action = Some(Action::Range(id));
                    }
                    for control in [Control::Up, Control::Down, Control::Remove] {
                        let button = row.button(ui, control);
                        if enabled && button.gained_focus() {
                            self.selected = Some(id);
                            ui.scroll_to_rect(row.rect, None);
                        }
                        if enabled && button.clicked() {
                            self.selected = Some(id);
                            action = Some(row.action(control, id));
                        }
                    }
                }
                if let Some(id) = self.drag {
                    let from = sources.iter().position(|s| s.id == id)?;
                    action = self.drop_target(ui, bounds, viewport, from, count, colors);
                }
                match action {
                    Some(Action::Move { id, .. }) => {
                        self.select(id);
                        ui.memory_mut(|m| m.request_focus(base.with(id)));
                    }
                    Some(Action::Remove(id)) if count > 1 => {
                        let from = sources.iter().position(|s| s.id == id)?;
                        let to = if from + 1 < count { from + 1 } else { from - 1 };
                        self.select(sources[to].id);
                        ui.memory_mut(|m| m.request_focus(base.with(sources[to].id)));
                    }
                    _ => {}
                }
                action
            })
            .inner
    }

    fn drop_target(
        &mut self,
        ui: &Ui,
        bounds: Rect,
        viewport: Rect,
        from: usize,
        count: usize,
        colors: Palette,
    ) -> Option<Action> {
        let id = self.drag?;
        let (pos, pressed, released) = ui.input(|i| {
            (
                i.pointer.interact_pos(),
                i.pointer.primary_down(),
                i.pointer.button_released(PointerButton::Primary),
            )
        });
        if !pressed || released {
            self.drag = None;
        }
        let pos = pos.filter(|p| viewport.expand(12.).contains(*p))?;
        let y = viewport.clamp(pos).y;
        let before = drop_slot(bounds, y, count);
        let changed = before != from && before != from + 1;
        if released {
            return changed.then_some(Action::Move { id, before });
        }
        if !pressed {
            return None;
        }
        let speed = |d: f32| (1. - d / 36.).clamp(0., 1.).powi(2);
        let dir = speed(y - viewport.top()) - speed(viewport.bottom() - y);
        if (dir > 0. && bounds.top() < viewport.top() - 0.5)
            || (dir < 0. && bounds.bottom() > viewport.bottom() + 0.5)
        {
            let dt = ui.input(|i| i.stable_dt.clamp(1. / 240., 0.05));
            ui.scroll_with_delta(vec2(0., dir * 660. * dt));
            ui.ctx().request_repaint();
        }
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        if changed {
            let at = (bounds.top() + STEP * before as f32)
                .clamp(bounds.top() + 2., bounds.bottom() - 2.);
            let start = pos2(bounds.left() + 5., at);
            let end = pos2(bounds.right() - 5., at);
            ui.painter().line_segment([start, end], (3., colors.accent));
            ui.painter().circle_filled(start, 3., colors.accent);
        }
        None
    }
}

enum Intent {
    Navigate(usize),
    Edit,
    Action(Action),
}

#[derive(Clone, Copy, Hash)]
enum Control {
    Up,
    Down,
    Remove,
}

struct Row {
    rect: Rect,
    key: Id,
    index: usize,
    count: usize,
    colors: Palette,
}

impl Row {
    fn action(&self, control: Control, id: usize) -> Action {
        match control {
            Control::Up => Action::Move {
                id,
                before: self.index.saturating_sub(1),
            },
            Control::Down => Action::Move {
                id,
                before: self.index + 2,
            },
            Control::Remove => Action::Remove(id),
        }
    }

    fn keys(&self, ui: &Ui, id: usize) -> Option<Intent> {
        let (key, mods, repeat) = ui.input(|i| {
            i.events.iter().find_map(|event| match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    repeat,
                    ..
                } => Some((*key, *modifiers, *repeat)),
                _ => None,
            })
        })?;
        let last = self.count - 1;
        let target = match key {
            Key::Home => 0,
            Key::End => last,
            Key::ArrowUp => self.index.saturating_sub(1),
            Key::ArrowDown => (self.index + 1).min(last),
            Key::Delete | Key::F2 | Key::Enter if mods.is_none() => self.index,
            _ => return None,
        };
        ui.input_mut(|i| i.consume_key(mods, key));
        // egui queues arrow-key focus navigation before widgets run.
        // Cancel the second move even on the first frame after changing rows.
        if matches!(key, Key::ArrowUp | Key::ArrowDown) {
            ui.memory_mut(|m| m.move_focus(FocusDirection::None));
        }
        match key {
            Key::Delete if repeat => None,
            Key::Delete => Some(Intent::Action(Action::Remove(id))),
            Key::Enter | Key::F2 => Some(Intent::Edit),
            _ if target == self.index => None,
            _ if mods.alt => Some(Intent::Action(Action::Move {
                id,
                before: if target < self.index {
                    target
                } else {
                    target + 1
                },
            })),
            _ => Some(Intent::Navigate(target)),
        }
    }

    fn header(&self, ui: &Ui, source: &Source, selected: bool) -> Response {
        let c = self.colors;
        let header = Rect::from_min_size(self.rect.min, vec2(self.rect.width(), 33.));
        let head = ui.interact(header, self.key, Sense::click_and_drag());
        let title = format!("{}. {}", self.index + 1, source.name);
        head.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &title));
        if ui.is_rect_visible(self.rect) {
            let p = ui.painter().with_clip_rect(self.rect);
            let fill = if selected {
                c.selection
            } else if head.hovered() {
                c.sidebar
            } else {
                c.surface
            };
            let border = if head.has_focus() {
                (2., c.accent)
            } else if selected {
                (1.3, c.accent)
            } else {
                (1., c.border)
            };
            p.rect(self.rect, 8., fill, border, StrokeKind::Inside);
            if self.count > 1 {
                for x in [11., 16.] {
                    for y in [-5., 0., 5.] {
                        p.circle_filled(header.left_center() + vec2(x, y), 1.25, c.muted);
                    }
                }
            }
            let left = if self.count > 1 { 24. } else { 10. };
            let right = if source.current { 46. } else { 10. };
            draw_label(
                ui,
                &p,
                &title,
                header.left_center() + vec2(left, 0.),
                header.width() - left - right,
                14.,
                c.text,
            );
            if source.current {
                p.text(
                    header.right_center() - vec2(10., 0.),
                    Align2::RIGHT_CENTER,
                    "目前",
                    FontId::proportional(12.),
                    c.accent,
                );
            }
        }
        let hint = if self.count > 1 {
            "拖曳排序 · Alt + ↑ / ↓ 移動 · Enter 編輯頁碼"
        } else {
            "按 Enter 編輯頁碼"
        };
        let icon = if self.count > 1 {
            CursorIcon::Grab
        } else {
            CursorIcon::PointingHand
        };
        head.on_hover_cursor(icon)
            .on_hover_text(format!("{}\n{hint}", source.name))
    }

    fn range(&self, ui: &mut Ui, source: &mut Source) -> Response {
        let c = self.colors;
        let rect = Rect::from_min_max(
            self.rect.min + vec2(45., 35.),
            pos2(self.rect.right() - 9., self.rect.top() + 65.),
        );
        let count = source.page_count;
        let hint = match count {
            0 => "沒有頁面".to_owned(),
            1 => "全部（1）".to_owned(),
            _ => format!("全部（1–{count}）"),
        };
        let label_rect = Rect::from_min_max(self.rect.min + vec2(9., 35.), rect.left_bottom());
        let label = ui.place(
            label_rect,
            Label::new(RichText::new("頁碼").size(13.).color(c.muted)).selectable(false),
        );
        let field = ui
            .place(
                rect,
                TextEdit::singleline(&mut source.range)
                    .id(self.key.with("range"))
                    .margin(Margin::symmetric(6, 4))
                    .clip_text(true)
                    .font(FontId::proportional(13.))
                    .vertical_align(Align::Center)
                    .hint_text(hint),
            )
            .labelled_by(label.id);
        if !ui.is_rect_visible(self.rect) {
            return field;
        }
        let (text, color) = match parse_ranges(&source.range, count) {
            Ok(parts) => {
                let included: usize = parts.iter().map(Range::len).sum();
                let text = if included == count {
                    format!("共 {count} 頁")
                } else {
                    format!("已選 {included} / {count} 頁")
                };
                (text, c.muted)
            }
            Err(error) => {
                ui.painter()
                    .rect_stroke(field.rect, 4., (1.5, c.error), StrokeKind::Inside);
                (error, c.error)
            }
        };
        let status =
            Rect::from_min_max(self.rect.min + vec2(9., 70.), self.rect.max - vec2(99., 5.));
        draw_label(
            ui,
            ui.painter(),
            &text,
            status.left_center(),
            status.width(),
            12.,
            color,
        );
        ui.interact(status, self.key.with("status"), Sense::hover())
            .on_hover_text(&text);
        field.on_hover_text(format!(
            "{} · {text}\n留空使用全部頁面。可輸入 1-3, 5 或 5, 1-3。",
            source.name
        ))
    }

    fn button(&self, ui: &Ui, control: Control) -> Response {
        let (distance, label, enabled) = match control {
            Control::Up => (80., "上移來源", self.index > 0),
            Control::Down => (50., "下移來源", self.index + 1 < self.count),
            Control::Remove => (20., "從合併清單移除", true),
        };
        let center = self.rect.max - vec2(distance, 19.);
        let rect = Rect::from_center_size(center, Vec2::splat(28.));
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let response = ui.interact(rect, self.key.with(control), sense);
        response.widget_info(|| {
            WidgetInfo::labeled(WidgetType::Button, enabled && ui.is_enabled(), label)
        });
        if ui.is_rect_visible(rect) {
            let c = self.colors;
            let hovered = enabled && (response.hovered() || response.has_focus());
            let color = if !enabled {
                c.border
            } else if !hovered {
                c.muted
            } else if matches!(control, Control::Remove) {
                c.error
            } else {
                c.accent
            };
            let p = ui.painter();
            if hovered {
                p.rect_filled(rect, 5., c.workspace);
            }
            if response.has_focus() {
                p.rect_stroke(rect, 5., (1.5, c.accent), StrokeKind::Inside);
            }
            let stroke = Stroke::new(1.6_f32, color);
            match control {
                Control::Up | Control::Down => {
                    let sign = if matches!(control, Control::Up) {
                        -1.
                    } else {
                        1.
                    };
                    p.line_segment(
                        [center - vec2(0., sign * 6.), center + vec2(0., sign * 6.)],
                        stroke,
                    );
                    p.add(Shape::line(
                        vec![
                            center + vec2(-5., sign),
                            center + vec2(0., sign * 6.),
                            center + vec2(5., sign),
                        ],
                        stroke,
                    ));
                }
                Control::Remove => {
                    for offset in [vec2(5., 5.), vec2(-5., 5.)] {
                        p.line_segment([center - offset, center + offset], stroke);
                    }
                }
            }
        }
        if enabled {
            response
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(label)
        } else {
            response
        }
    }
}

fn draw_label(ui: &Ui, p: &Painter, text: &str, at: Pos2, width: f32, size: f32, color: Color32) {
    let galley = WidgetText::from(RichText::new(text).size(size).color(color)).into_galley(
        ui,
        Some(TextWrapMode::Truncate),
        width.max(1.),
        TextStyle::Body,
    );
    p.galley(at - vec2(0., galley.size().y / 2.), galley, color);
}

#[cfg(test)]
mod interaction_tests {
    use super::*;
    use egui::Event;

    struct View {
        ctx: Context,
        list: SourceList,
        sources: Vec<Source>,
        labels: Vec<(String, Rect)>,
        size: Vec2,
        time: f64,
    }

    impl View {
        fn new(count: usize) -> Self {
            let mut view = Self {
                ctx: Context::default(),
                list: SourceList::default(),
                sources: (0..count)
                    .map(|i| Source {
                        id: 100 + i,
                        name: format!("會議紀錄及相關補充資料整理範例-{i}.pdf"),
                        page_count: 12,
                        current: i == 0,
                        range: String::new(),
                    })
                    .collect(),
                labels: vec![],
                size: vec2(238., 365.),
                time: 0.,
            };
            crate::appearance::configure(&view.ctx);
            view.frame(vec![]);
            view
        }

        fn frame(&mut self, events: Vec<Event>) -> Option<Action> {
            self.time += 1. / 60.;
            let mut action = None;
            let modifiers = events
                .iter()
                .find_map(|e| match e {
                    Event::Key { modifiers, .. } => Some(*modifiers),
                    _ => None,
                })
                .unwrap_or_default();
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                time: Some(self.time),
                modifiers,
                events,
                ..Default::default()
            };
            let output = self.ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    let next = self.list.show(ui, &mut self.sources);
                    if next.is_some() {
                        action = next;
                    }
                });
            });
            self.labels.clear();
            for shape in output.shapes {
                if let Shape::Text(text) = shape.shape {
                    let rect = Rect::from_min_size(text.pos, text.galley.size());
                    if shape.clip_rect.intersects(rect) {
                        self.labels.push((text.galley.text().to_owned(), rect));
                    }
                }
            }
            action
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) -> Option<Action> {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }])
        }

        fn pointer(&mut self, pos: Pos2, pressed: bool) -> Option<Action> {
            self.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ])
        }

        fn click(&mut self, pos: Pos2) -> Option<Action> {
            self.pointer(pos, true);
            self.pointer(pos, false)
        }

        fn row(&self, index: usize) -> Rect {
            card(Rect::from_min_size(Pos2::ZERO, self.size), index)
        }

        fn contains(&self, text: &str) -> bool {
            self.labels.iter().any(|(label, _)| label.contains(text))
        }
    }

    #[test]
    fn controls_respect_boundaries_and_return_stable_ids() {
        let mut v = View::new(3);
        assert_eq!(v.list.selected(), Some(100));
        assert_eq!(v.click(v.row(0).max - vec2(80., 19.)), None);
        assert_eq!(v.click(v.row(2).max - vec2(50., 19.)), None);
        assert_eq!(
            v.click(v.row(1).max - vec2(80., 19.)),
            Some(Action::Move { id: 101, before: 0 })
        );
        assert_eq!(
            v.click(v.row(0).max - vec2(50., 19.)),
            Some(Action::Move { id: 100, before: 2 })
        );
        assert_eq!(
            v.click(v.row(1).max - vec2(20., 19.)),
            Some(Action::Remove(101))
        );
        v.sources.remove(1);
        v.frame(vec![]);
        assert_eq!(v.list.selected(), Some(102));
        v.sources.clear();
        v.frame(vec![]);
        assert_eq!(v.list.selected(), None);
        assert!(v.contains("請新增"));
    }

    #[test]
    fn range_changes_are_live_and_delete_while_typing_never_removes_a_document() {
        let mut v = View::new(3);
        assert!(v.contains("全部（1–12）"));
        assert!(v.contains("目前"));
        v.click(v.row(1).center());
        assert_eq!(
            v.frame(vec![Event::Text("5, 1-3".into())]),
            Some(Action::Range(101))
        );
        assert_eq!(v.sources[1].range, "5, 1-3");
        assert!(v.contains("已選 4 / 12 頁"));
        assert_eq!(
            v.frame(vec![Event::Text(", 2".into())]),
            Some(Action::Range(101))
        );
        assert!(v.contains("第 2 頁重複"));
        v.key(Key::A, Modifiers::COMMAND);
        assert_eq!(
            v.key(Key::Delete, Modifiers::NONE),
            Some(Action::Range(101))
        );
        assert!(v.sources[1].range.is_empty());
        assert_eq!(v.list.selected(), Some(101));
    }

    #[test]
    fn keyboard_reorders_and_keeps_the_same_source_focused_after_move() {
        let mut v = View::new(3);
        v.click(v.row(0).min + vec2(95., 15.));
        v.key(Key::ArrowDown, Modifiers::NONE);
        assert_eq!(v.list.selected(), Some(101));
        assert_eq!(
            v.key(Key::ArrowDown, Modifiers::ALT),
            Some(Action::Move { id: 101, before: 3 })
        );
        v.sources.swap(1, 2);
        v.frame(vec![]);
        assert_eq!(v.list.selected(), Some(101));
        assert_eq!(
            v.key(Key::Home, Modifiers::ALT),
            Some(Action::Move { id: 101, before: 0 })
        );
        assert_eq!(
            v.key(Key::Delete, Modifiers::NONE),
            Some(Action::Remove(101))
        );
    }

    #[test]
    fn editing_from_the_header_and_repeated_delete_are_safe() {
        let mut v = View::new(3);
        let header = v.row(1).min + vec2(95., 15.);
        v.click(header);
        v.key(Key::Enter, Modifiers::NONE);
        assert_eq!(
            v.frame(vec![Event::Text("6".into())]),
            Some(Action::Range(101))
        );
        assert_eq!(v.sources[1].range, "6");
        v.click(header);
        assert_eq!(
            v.key(Key::Delete, Modifiers::NONE),
            Some(Action::Remove(101))
        );
        v.sources.remove(1);
        v.frame(vec![]);
        assert_eq!(v.list.selected(), Some(102));
        assert_eq!(
            v.frame(vec![Event::Key {
                key: Key::Delete,
                physical_key: None,
                pressed: true,
                repeat: true,
                modifiers: Modifiers::NONE
            }]),
            None
        );
    }

    #[test]
    fn reverse_drop_and_releasing_outside_the_panel_preserve_source_identity() {
        let mut v = View::new(3);
        let header = v.row(2).min + vec2(95., 15.);
        for (end, expected) in [
            (pos2(110., 18.), Some(Action::Move { id: 102, before: 0 })),
            (pos2(480., 20.), None),
            (pos2(110., 342.), None),
        ] {
            v.pointer(header, true);
            v.frame(vec![Event::PointerMoved(end)]);
            assert_eq!(v.pointer(end, false), expected);
            assert!(!v.list.dragging());
            assert_eq!(v.list.selected(), Some(102));
        }
    }

    #[test]
    fn tab_reaches_each_range_and_scrolls_even_beyond_the_initial_viewport() {
        let mut v = View::new(8);
        v.click(v.row(0).min + vec2(95., 15.));
        v.key(Key::Tab, Modifiers::NONE);
        assert_eq!(
            v.frame(vec![Event::Text("5".into())]),
            Some(Action::Range(100))
        );
        for i in 1..8 {
            for _ in 0..5 {
                v.key(Key::Tab, Modifiers::NONE);
                if v.list.selected() == Some(100 + i) {
                    break;
                }
            }
            assert_eq!(v.list.selected(), Some(100 + i));
            v.key(Key::Tab, Modifiers::NONE);
            assert_eq!(
                v.frame(vec![Event::Text("3".into())]),
                Some(Action::Range(100 + i))
            );
            assert_eq!(v.sources[i].range, "3");
            assert!(v.contains(&format!("範例-{i}.pdf")));
        }
    }

    #[test]
    fn drag_scrolls_to_later_sources_accepts_one_drop_and_escape_cancels() {
        let mut v = View::new(16);
        let start = v.row(0).min + vec2(90., 16.);
        let target = pos2(100., 361.);
        v.pointer(start, true);
        v.frame(vec![Event::PointerMoved(target)]);
        assert!(v.list.dragging());
        v.key(Key::Escape, Modifiers::NONE);
        assert!(!v.list.dragging());
        assert_eq!(v.pointer(target, false), None);
        v.pointer(start, true);
        v.frame(vec![Event::PointerMoved(target)]);
        for _ in 0..45 {
            v.frame(vec![]);
        }
        assert!(matches!(v.pointer(target,false),Some(Action::Move{id:100,before}) if before>4));
        assert_eq!(v.frame(vec![]), None);
        assert!(!v.list.dragging());
    }

    #[test]
    fn long_names_and_errors_fit_the_panel_in_both_themes() {
        let mut v = View::new(3);
        v.sources[1].range = "1-9, 8".into();
        for theme in [Theme::Light, Theme::Dark] {
            v.ctx.set_theme(theme);
            for width in [202., 238., 320.] {
                v.size.x = width;
                v.frame(vec![]);
                let title = v
                    .labels
                    .iter()
                    .find(|(s, _)| s.starts_with("1. "))
                    .unwrap()
                    .1;
                let badge = v.labels.iter().find(|(s, _)| s == "目前").unwrap().1;
                let error = v.labels.iter().find(|(s, _)| s.contains("重複")).unwrap().1;
                assert!(title.right() < badge.left(), "{title:?} {badge:?}");
                assert!(error.right() < v.row(1).right() - 94.);
                for (_, rect) in &v.labels {
                    assert!(rect.left() >= 0. && rect.right() <= width, "{rect:?}");
                }
            }
        }
    }
}

#[cfg(test)]
mod range_tests {
    use super::parse_ranges;

    #[test]
    fn preserves_requested_order_and_coalesces_only_successive_spans() {
        let parts = parse_ranges(" 5, 6 - 7， １－３、4 , 9", 9).unwrap();
        assert_eq!(parts, [4..7, 0..4, 8..9]);
        assert_eq!(
            parts.into_iter().flatten().collect::<Vec<_>>(),
            [4, 5, 6, 0, 1, 2, 3, 8]
        );
        assert_eq!(
            parse_ranges("　", 4).unwrap().into_iter().flatten().count(),
            4
        );
        assert_eq!(
            parse_ranges("1–1", 1).unwrap().into_iter().flatten().next(),
            Some(0)
        );
        let huge = parse_ranges(&format!("1-{}", usize::MAX), usize::MAX).unwrap();
        assert_eq!(huge.len(), 1);
        assert_eq!(huge[0], 0..usize::MAX);
    }

    #[test]
    fn empty_inputs_bad_syntax_and_invalid_pages_never_silently_omit_sheets() {
        assert!(parse_ranges("", 0).is_err());
        for invalid in [
            "0",
            "6",
            "-2",
            "2-",
            "5-3",
            "1-2-3",
            "1 2",
            "1-6",
            "1,",
            "1,,3",
            "1，、3",
            "+２",
            "1.5",
            "二",
            "2x",
            "100000000000000000000000000000",
        ] {
            assert!(parse_ranges(invalid, 5).is_err(), "{invalid}");
        }
        for repeated in ["2,2", "2,1-3", "1-3,3", "4-5,2-4", "5,3-4,1-3", "2-4,1-5"] {
            assert!(
                parse_ranges(repeated, 5).unwrap_err().contains("重複"),
                "{repeated}"
            );
        }
    }

    #[test]
    fn all_pairs_of_short_ranges_obey_disjointness_even_when_reordered() {
        for first in 1..=8 {
            for last in first..=8 {
                for start in 1..=8 {
                    for end in start..=8 {
                        let r = parse_ranges(&format!("{first}-{last},{start}-{end}"), 8);
                        assert_eq!(r.is_ok(), last < start || end < first);
                        if let Ok(ranges) = r {
                            let requested = (first..=last).chain(start..=end);
                            assert!(ranges.into_iter().flatten().map(|i| i + 1).eq(requested));
                        }
                    }
                }
            }
        }
    }
}
