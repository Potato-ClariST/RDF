//! Virtual page organizer. All positions are zero-based in the displayed
//! sequence. A gap is named after the page on its right; count means append.
use crate::appearance::Palette;
use eframe::egui::{self, *};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy)]
pub enum Mode<'a> {
    Reorder,
    Split(&'a [usize]),
    /// Review the document order without editable split points.
    Inspect,
    /// Show the output order and each sheet's source in a merge preview.
    Preview,
}

pub struct Tile<'a> {
    pub source: &'a str,
    pub page: i32,
    pub texture: Option<(TextureId, Vec2)>,
}

impl Tile<'_> {
    fn labels(&self, mode: Mode<'_>, position: usize) -> (String, std::borrow::Cow<'_, str>) {
        // Only a merge preview has a separate, stable source page number.
        if matches!(mode, Mode::Preview) {
            (
                format!("輸出第 {} 頁", position + 1),
                format!("原第 {} 頁 · {}", i64::from(self.page) + 1, self.source).into(),
            )
        } else {
            (format!("第 {} 頁", position + 1), self.source.into())
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// The insertion gap refers to the original sequence, before removal.
    Move {
        pages: Vec<usize>,
        before: usize,
    },
    Split(usize),
    Open(usize),
}

#[derive(Clone)]
struct Selection {
    active: usize,
    anchor: usize,
    pages: Vec<usize>,
}

impl Selection {
    fn only(page: usize) -> Self {
        Self {
            active: page,
            anchor: page,
            pages: vec![page],
        }
    }

    fn contains(&self, page: usize) -> bool {
        self.pages.binary_search(&page).is_ok()
    }

    fn select(&mut self, page: usize, extend: bool, additive: bool) {
        self.active = page;
        if extend {
            let range = self.anchor.min(page)..=self.anchor.max(page);
            if additive {
                self.pages.extend(range);
                self.pages.sort_unstable();
                self.pages.dedup();
            } else {
                self.pages = range.collect();
            }
        } else if additive {
            self.anchor = page;
            match self.pages.binary_search(&page) {
                Ok(i) => {
                    self.pages.remove(i);
                }
                Err(i) => self.pages.insert(i, page),
            }
        } else {
            *self = Self::only(page);
        }
    }

    fn movement(&self, before: usize) -> Option<Action> {
        let first = *self.pages.first()?;
        let last = *self.pages.last()?;
        if last - first + 1 == self.pages.len() && (first..=last + 1).contains(&before) {
            return None;
        }
        Some(Action::Move {
            pages: self.pages.clone(),
            before,
        })
    }
}

struct Drag {
    original: Selection,
    // An origin in content coordinates stays fixed while the view scrolls.
    marquee: Option<(Vec2, Modifiers)>,
}

pub struct GridState {
    selection: Selection,
    drag: Option<Drag>,
    last_page_click: Option<usize>,
    zoom: f32,
    reveal: bool,
    columns: usize,
    count: usize,
}

impl Default for GridState {
    fn default() -> Self {
        Self::new(0)
    }
}

impl GridState {
    pub fn new(active: usize) -> Self {
        Self {
            selection: Selection::only(active),
            drag: None,
            last_page_click: None,
            zoom: 1.,
            reveal: true,
            columns: 0,
            count: 0,
        }
    }
    pub fn active(&self) -> usize {
        self.selection.active
    }
    pub fn selected(&self) -> &[usize] {
        &self.selection.pages
    }
    /// The toolbar may send this every frame. Reflow only on a real change.
    pub fn set_zoom(&mut self, zoom: f32) {
        if !zoom.is_finite() {
            return;
        }
        let zoom = zoom.clamp(0.85, 1.65);
        if self.zoom != zoom {
            self.cancel();
            self.last_page_click = None;
            self.zoom = zoom;
            self.reveal = true;
        }
    }
    pub fn set_selection(&mut self, active: usize, mut pages: Vec<usize>) {
        pages.sort_unstable();
        pages.dedup();
        self.selection = Selection {
            active,
            anchor: active,
            pages,
        };
        self.drag = None;
        self.last_page_click = None;
        self.reveal = true;
    }

    #[cfg(test)]
    fn apply_move(&mut self, count: usize, before: usize) {
        let selected: Vec<_> = self.selected().iter().map(|&i| i as i32).collect();
        let plan =
            crate::pdf::organize::MovePlan::new(count as i32, &selected, before as i32).unwrap();
        self.set_selection(
            plan.map_page(self.active() as i32).unwrap() as usize,
            plan.selection().map(|i| i as usize).collect(),
        );
    }

    fn cancel(&mut self) {
        if let Some(drag) = self.drag.take() {
            self.selection = drag.original;
        }
    }
}

const PAD: f32 = 16.;
const HEIGHT: f32 = 216.;

struct Layout {
    bounds: Rect,
    count: usize,
    cols: usize,
    left: f32,
    width: f32,
    height: f32,
    step: f32,
    gap: f32,
}

#[derive(Clone, Copy)]
struct Slot {
    before: usize,
    center: Pos2,
    height: f32,
}

impl Layout {
    fn new(width: f32, height: f32, count: usize, split: bool, zoom: f32) -> Self {
        let gap = if split { 34. } else { 20. };
        // A wrapped cut is repeated at either side of the canvas. Reserve
        // the entire 15-point hit radius, including at the largest zoom.
        let margin = gap * 0.5 + if split { 16. } else { 8. };
        let cols = ((width - 2. * margin + gap) / (148. * zoom + gap))
            .floor()
            .max(1.) as usize;
        let w = ((width - 2. * margin + gap) / cols as f32 - gap).clamp(1., 184. * zoom);
        let h = (HEIGHT * zoom).round();
        let step = h + PAD;
        let left = (width - ((w + gap) * cols as f32 - gap)) * 0.5;
        let total = PAD + count.div_ceil(cols) as f32 * step;
        Self {
            bounds: Rect::from_min_size(Pos2::ZERO, vec2(width, total.max(height))),
            count,
            cols,
            left,
            width: w,
            height: h,
            step,
            gap,
        }
    }

    fn card(&self, index: usize) -> Rect {
        let col = (index % self.cols) as f32;
        let row = (index / self.cols) as f32;
        Rect::from_min_size(
            self.bounds.min
                + vec2(
                    self.left + col * (self.width + self.gap),
                    PAD + row * self.step,
                ),
            vec2(self.width, self.height),
        )
    }

    fn checkbox(&self, index: usize) -> Rect {
        Rect::from_min_size(self.card(index).min + vec2(7., 7.), Vec2::splat(22.))
    }

    fn visible(&self, screen: Rect) -> Range<usize> {
        let start = ((screen.top() - self.bounds.top() - PAD) / self.step)
            .floor()
            .max(0.) as usize;
        let end = ((screen.bottom() - self.bounds.top() - PAD) / self.step)
            .ceil()
            .max(0.) as usize;
        (start * self.cols).min(self.count)..(end * self.cols).min(self.count)
    }

    fn hit(&self, point: Pos2) -> Option<usize> {
        let local = point - self.bounds.min;
        let col = ((local.x - self.left) / (self.width + self.gap)).max(0.) as usize;
        let row = ((local.y - PAD) / self.step).max(0.) as usize;
        let i = row * self.cols + col;
        (i < self.count && self.card(i).contains(point)).then_some(i)
    }

    // At a row wrap the gap after the last tile and the gap before the
    // following tile denote the same insertion position.
    fn slot(&self, point: Pos2) -> Slot {
        let local = point - self.bounds.min;
        let row = ((local.y - PAD * 0.5) / self.step).max(0.) as usize;
        let first = row * self.cols;
        let col = ((local.x - self.left + self.gap * 0.5) / (self.width + self.gap))
            .round()
            .max(0.) as usize;
        let before = (first + col.min(self.cols)).min(self.count);
        let after = before == self.count || before == first + self.cols;
        let card = self.card(if after {
            before.saturating_sub(1)
        } else {
            before
        });
        let x = if after {
            card.right() + self.gap * 0.5
        } else {
            card.left() - self.gap * 0.5
        };
        Slot {
            before,
            center: pos2(x, card.center().y),
            height: self.height,
        }
    }

    fn divider(&self, point: Pos2) -> Option<usize> {
        let gap = self.slot(point);
        (gap.before > 0 && gap.before < self.count && gap.center.distance(point) < 15.)
            .then_some(gap.before)
    }

    fn boxed(&self, start: Pos2, end: Pos2, original: &Selection, mods: Modifiers) -> Selection {
        let area = Rect::from_two_pos(start, end);
        let mut pages = if mods.command || mods.ctrl || mods.shift {
            original.pages.clone()
        } else {
            Vec::new()
        };
        let mut active = original.active;
        let mut best = f32::INFINITY;
        for i in self.visible(area) {
            let card = self.card(i);
            if !area.intersects(card) {
                continue;
            }
            if (mods.command || mods.ctrl) && original.contains(i) {
                continue;
            }
            let distance = card.center().distance_sq(end);
            if distance < best {
                active = i;
                best = distance;
            }
            pages.push(i);
        }
        if mods.command || mods.ctrl {
            pages.retain(|i| !original.contains(*i) || !self.card(*i).intersects(area));
        }
        if mods.command || mods.ctrl || mods.shift {
            pages.sort_unstable();
            pages.dedup();
        }
        Selection {
            active,
            anchor: active,
            pages,
        }
    }
}

impl GridState {
    fn keyboard(
        &mut self,
        ui: &Ui,
        layout: &Layout,
        viewport: Rect,
        reorder: bool,
    ) -> Option<Action> {
        let (key, mods) = ui.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    ..
                } => Some((*key, *modifiers)),
                _ => None,
            })
        })?;
        let last = layout.count - 1;
        let skip = layout.cols * ((viewport.height() / layout.step).floor() as usize).max(1);
        let ctrl = mods.command || mods.ctrl;
        if mods.alt {
            if !reorder {
                return None;
            }
            let left = *self.selected().first()?;
            let right = *self.selected().last()? + 1;
            let before = match key {
                Key::ArrowLeft => left.saturating_sub(1),
                Key::ArrowRight => (right + 1).min(layout.count),
                Key::ArrowUp => left.saturating_sub(layout.cols),
                Key::ArrowDown => (right + layout.cols).min(layout.count),
                Key::Home => 0,
                Key::End => layout.count,
                _ => return None,
            };
            ui.input_mut(|i| i.consume_key(mods, key));
            return self.selection.movement(before);
        }
        let active = self.active();
        let target = match key {
            Key::ArrowLeft => active.saturating_sub(1),
            Key::ArrowRight => (active + 1).min(last),
            Key::ArrowUp => active.saturating_sub(layout.cols),
            Key::ArrowDown => (active + layout.cols).min(last),
            Key::Home => 0,
            Key::End => last,
            Key::PageUp => active.saturating_sub(skip),
            Key::PageDown => (active + skip).min(last),
            Key::Space | Key::Enter => active,
            Key::A if ctrl && reorder => active,
            _ => return None,
        };
        ui.input_mut(|i| i.consume_key(mods, key));
        match key {
            Key::Enter => return Some(Action::Open(active)),
            _ if !reorder => self.selection = Selection::only(target),
            Key::A => self.selection.pages = (0..layout.count).collect(),
            Key::Space => self
                .selection
                .select(active, mods.shift, !mods.shift || ctrl),
            _ if ctrl && !mods.shift => self.selection.active = target,
            _ => self.selection.select(target, mods.shift, ctrl),
        }
        self.reveal = true;
        None
    }

    fn click(
        &mut self,
        layout: &Layout,
        point: Pos2,
        mods: Modifiers,
        mode: Mode<'_>,
        double: bool,
    ) -> Option<Action> {
        // egui counts clicks on the entire canvas. A fast multi-selection
        // across different pages must not open the second page.
        let previous = self.last_page_click.take();
        let reorder = matches!(mode, Mode::Reorder);
        if matches!(mode, Mode::Split(_))
            && let Some(cut) = layout.divider(point)
        {
            return Some(Action::Split(cut));
        }
        let Some(i) = layout.hit(point) else {
            if reorder && !mods.command && !mods.ctrl && !mods.shift {
                self.selection.pages.clear();
            }
            return None;
        };
        let check = reorder && layout.checkbox(i).contains(point);
        if !check && mods.is_none() {
            if double && previous == Some(i) {
                self.selection = Selection::only(i);
                return Some(Action::Open(i));
            }
            self.last_page_click = Some(i);
        }
        self.selection.select(
            i,
            reorder && mods.shift,
            reorder && (mods.command || mods.ctrl || check),
        );
        None
    }

    fn begin_drag(&mut self, layout: &Layout, point: Pos2, mods: Modifiers) {
        self.last_page_click = None;
        let original = self.selection.clone();
        let marquee = if let Some(i) = layout.hit(point) {
            if !self.selection.contains(i) {
                self.selection
                    .select(i, mods.shift, mods.command || mods.ctrl);
            } else {
                self.selection.active = i;
            }
            None
        } else {
            Some((point - layout.bounds.min, mods))
        };
        self.drag = Some(Drag { original, marquee });
    }
}

impl GridState {
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Requests textures for visible cards only. The caller owns both the
    /// thumbnails and the order. Persist this state across frames.
    pub fn show<'a>(
        &mut self,
        ui: &mut Ui,
        count: usize,
        mode: Mode<'_>,
        mut tile: impl FnMut(usize) -> Tile<'a>,
    ) -> Option<Action> {
        let colors = Palette::current(ui.ctx());
        let reorder = matches!(mode, Mode::Reorder);
        let split = matches!(mode, Mode::Split(_));
        if count == 0 {
            self.cancel();
            self.set_selection(0, Vec::new());
            self.columns = 0;
            self.count = 0;
            ui.centered_and_justified(|ui| ui.label("尚未加入頁面"));
            return None;
        }
        if self.count != count {
            self.cancel();
            self.last_page_click = None;
            self.selection.pages.retain(|i| *i < count);
            self.selection.anchor = self.selection.anchor.min(count - 1);
            self.selection.active = self.active().min(count - 1);
            self.count = count;
        }
        if !reorder {
            self.cancel();
            if self.selected() != [self.active()] {
                self.selection = Selection::only(self.active());
            }
        }
        ScrollArea::vertical()
            .id_salt("organize-pages")
            .auto_shrink([false; 2])
            .animated(false)
            .scroll_source(egui::scroll_area::ScrollSource {
                drag: !reorder,
                ..Default::default()
            })
            .show_viewport(ui, |ui, visible| {
                let mut layout =
                    Layout::new(visible.width(), visible.height(), count, split, self.zoom);
                let sense = if reorder {
                    Sense::click_and_drag()
                } else {
                    Sense::click()
                };
                let (canvas, response) = ui.allocate_exact_size(layout.bounds.size(), sense);
                layout.bounds = canvas;
                let viewport = visible
                    .translate(canvas.min.to_vec2())
                    .intersect(ui.clip_rect());
                let enabled = ui.is_enabled() && !Popup::is_any_open(ui.ctx());
                if enabled && (self.columns == 0 || response.is_pointer_button_down_on()) {
                    response.request_focus();
                }
                if self.columns != layout.cols {
                    self.cancel();
                    self.reveal = true;
                    self.columns = layout.cols;
                }
                let focused = response.has_focus() && enabled;
                if focused {
                    ui.memory_mut(|m| {
                        m.set_focus_lock_filter(
                            response.id,
                            EventFilter {
                                horizontal_arrows: true,
                                vertical_arrows: true,
                                escape: true,
                                tab: false,
                            },
                        )
                    });
                }
                let mut action = None;
                let mut insertion = None;
                let mut marquee = None;
                let mods = ui.input(|i| i.modifiers);
                let hover = response.hover_pos().filter(|p| viewport.contains(*p));
                let pressed = ui.input(|i| i.pointer.primary_down());
                let released = ui.input(|i| i.pointer.button_released(PointerButton::Primary));
                let cancel_drag = self.dragging()
                    && ((!pressed && !released)
                        || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)));
                if !enabled || !ui.input(|i| i.focused) || cancel_drag {
                    self.cancel();
                } else {
                    if focused && !self.dragging() {
                        action = self.keyboard(ui, &layout, viewport, reorder);
                    }
                    if reorder
                        && response.drag_started_by(PointerButton::Primary)
                        && let Some(point) = ui.input(|i| i.pointer.press_origin())
                    {
                        self.begin_drag(&layout, point, mods);
                    }
                    if let Some(drag) = self.drag.as_ref() {
                        let pos = ui.input(|i| i.pointer.interact_pos());
                        if let Some(point) = pos.filter(|p| viewport.expand(16.).contains(*p)) {
                            let end = viewport.clamp(point);
                            if let Some((start, mods)) = drag.marquee {
                                let start = canvas.min + start;
                                self.selection = layout.boxed(start, end, &drag.original, mods);
                                marquee = Some(Rect::from_two_pos(start, end));
                            } else if reorder {
                                let slot = layout.slot(end);
                                if released {
                                    action = self.selection.movement(slot.before);
                                } else {
                                    insertion = Some((slot, end));
                                }
                            }
                            if released {
                                self.drag = None;
                                marquee = None;
                            } else {
                                edge_scroll(ui, viewport, canvas, end.y);
                            }
                        } else if released {
                            self.cancel();
                        }
                    } else if response.clicked_by(PointerButton::Primary)
                        && let Some(point) = response.interact_pointer_pos()
                    {
                        // A click elsewhere on the canvas just before a double
                        // click can make egui classify it as a triple click.
                        let repeated = response.double_clicked() || response.triple_clicked();
                        action = self.click(&layout, point, mods, mode, repeated);
                    }
                }
                if std::mem::take(&mut self.reveal) {
                    let target = layout.card(self.active()).expand(6.);
                    let align = (target.height() > viewport.height()).then_some(Align::Max);
                    ui.scroll_to_rect(target, align);
                }
                response.widget_info(|| {
                    WidgetInfo::labeled(
                        WidgetType::Other,
                        enabled,
                        if reorder {
                            format!(
                                "頁面整理，第 {} 頁，共 {} 頁，已選 {} 頁",
                                self.active() + 1,
                                count,
                                self.selected().len()
                            )
                        } else {
                            format!("頁面預覽，第 {} 頁，共 {count} 頁", self.active() + 1)
                        },
                    )
                });
                for index in layout.visible(viewport) {
                    let card = layout.card(index);
                    if !card.intersects(viewport) {
                        continue;
                    }
                    let item = tile(index);
                    let hovered = hover.is_some_and(|p| card.contains(p)) && !self.dragging();
                    let visual = Card {
                        mode,
                        selected: self.selection.contains(index),
                        active: index == self.active() && focused,
                        hovered,
                        position: index,
                        layout: &layout,
                        colors,
                    };
                    let (title, subtitle) = item.labels(mode, index);
                    visual.draw(ui, &item, &title, &subtitle);
                    if hovered && let Some(pos) = hover {
                        let check = reorder && layout.checkbox(index).contains(pos);
                        ui.ctx().set_cursor_icon(if check || !reorder {
                            CursorIcon::PointingHand
                        } else {
                            CursorIcon::Grab
                        });
                        let help = if check {
                            "切換選取"
                        } else if reorder {
                            "拖曳移動 · 雙擊開啟 · Shift 選取範圍"
                        } else if matches!(mode, Mode::Preview) {
                            "按一下定位 · 雙擊選取來源檔案"
                        } else {
                            "按一下定位 · 雙擊開啟"
                        };
                        response
                            .clone()
                            .on_hover_text(format!("{title} · {subtitle}\n{help}"));
                    }
                    if let Mode::Split(cuts) = mode {
                        if index + 1 < count {
                            let pos = card.right_center() + vec2(layout.gap * 0.5, 0.);
                            divider(ui, &response, layout.slot(pos), cuts, hover, colors);
                        }
                        if index > 0 && index % layout.cols == 0 {
                            let pos = card.left_center() - vec2(layout.gap * 0.5, 0.);
                            divider(ui, &response, layout.slot(pos), cuts, hover, colors);
                        }
                    }
                }
                if let Some(rect) = marquee {
                    ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                    ui.painter()
                        .rect_filled(rect, 1., colors.accent.gamma_multiply(0.14));
                    ui.painter()
                        .rect_stroke(rect, 1., (1.5, colors.accent), StrokeKind::Inside);
                }
                if let Some((slot, end)) = insertion {
                    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                    insertion_mark(
                        ui,
                        slot,
                        end,
                        viewport,
                        self.selected().len(),
                        count,
                        colors,
                    );
                }
                action
            })
            .inner
    }
}

fn edge_scroll(ui: &Ui, viewport: Rect, content: Rect, y: f32) {
    let speed = |distance: f32| (1. - distance / 48.).clamp(0., 1.).powi(2);
    let direction = speed(y - viewport.top()) - speed(viewport.bottom() - y);
    if (direction > 0. && content.top() < viewport.top() - 0.5)
        || (direction < 0. && content.bottom() > viewport.bottom() + 0.5)
    {
        let dt = ui.input(|i| i.stable_dt.clamp(1. / 240., 0.05));
        ui.scroll_with_delta(vec2(0., direction * 960. * dt));
        ui.ctx().request_repaint();
    }
}

struct Card<'a> {
    mode: Mode<'a>,
    position: usize,
    layout: &'a Layout,
    selected: bool,
    active: bool,
    hovered: bool,
    colors: Palette,
}

impl Card<'_> {
    fn draw(&self, ui: &Ui, tile: &Tile<'_>, title: &str, subtitle: &str) {
        let c = self.colors;
        let card = self.layout.card(self.position);
        let painter = ui.painter().with_clip_rect(card);
        let fill = if self.selected {
            c.selection
        } else if self.hovered {
            c.sidebar
        } else {
            c.surface
        };
        let stroke = if self.active {
            (2.5, c.accent)
        } else if self.selected || self.hovered {
            (1.5, c.accent)
        } else {
            (1., c.border)
        };
        painter.rect(card, 9., fill, stroke, StrokeKind::Inside);
        let label_width = (card.width() - 16.).max(1.);
        let label = |s: &str, width: f32| {
            WidgetText::from(RichText::new(s).size(12.).color(c.muted)).into_galley(
                ui,
                Some(TextWrapMode::Truncate),
                width.max(1.),
                TextStyle::Body,
            )
        };
        let details = label(subtitle, label_width);
        let tall = details.elided && matches!(self.mode, Mode::Preview);
        let caption = if tall { 70. } else { 54. };
        let area = Rect::from_min_max(card.min + vec2(13., 11.), card.max - vec2(13., caption));
        if let Some((id, size)) = tile
            .texture
            .filter(|(_, size)| size.is_finite() && size.min_elem() > 0.)
        {
            let fit = (area.size() / size).min_elem().max(0.);
            let page = Rect::from_center_size(area.center(), size * fit);
            painter.rect_filled(
                page.translate(vec2(0., 2.)).expand(1.),
                1.,
                Color32::from_black_alpha(27),
            );
            painter.image(
                id,
                page,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
            painter.rect_stroke(page, 1., (1., c.border), StrokeKind::Outside);
        } else {
            let page =
                Rect::from_center_size(area.center(), vec2(area.width().min(104.), area.height()));
            painter.rect_filled(page, 3., c.workspace);
            for (row, fraction) in [0.8, 0.55, 0.68].into_iter().enumerate() {
                let start = page.left_top() + vec2(12., 16. + row as f32 * 10.);
                painter.rect_filled(
                    Rect::from_min_size(start, vec2((page.width() - 24.) * fraction, 4.)),
                    2.,
                    c.border,
                );
            }
        }
        if matches!(self.mode, Mode::Reorder) {
            let check = self.layout.checkbox(self.position).shrink(2.);
            painter.rect(
                check,
                5.,
                if self.selected { c.action } else { c.surface },
                (1.2, if self.selected { c.action } else { c.muted }),
                StrokeKind::Inside,
            );
            if self.selected {
                painter.add(Shape::line(
                    vec![
                        check.center() + vec2(-4.5, 0.),
                        check.center() + vec2(-1., 3.5),
                        check.center() + vec2(5., -3.5),
                    ],
                    Stroke::new(2.0_f32, Color32::WHITE),
                ));
            }
        }
        let center = card.center().x;
        let title_color = if self.selected || self.active {
            c.accent
        } else {
            c.text
        };
        let width = painter
            .layout_no_wrap(title.to_owned(), FontId::proportional(14.), title_color)
            .size()
            .x;
        painter.text(
            pos2(center, card.bottom() - caption + 20.),
            Align2::CENTER_CENTER,
            title,
            FontId::proportional((14. * label_width / width).clamp(10., 14.)),
            title_color,
        );
        // Only merge previews need an extra line for a source page.
        let name = if tall {
            let original = label(
                &format!("原第 {} 頁", i64::from(tile.page) + 1),
                label_width,
            );
            painter.galley(
                pos2(center, card.bottom() - 31.) - original.size() * 0.5,
                original,
                c.muted,
            );
            label(tile.source, label_width)
        } else {
            details
        };
        // Preserve the identifying suffix of similar long file names.
        let at = pos2(center, card.bottom() - if tall { 14. } else { 16. });
        if name.elided
            && let Some((end, _)) = tile.source.grapheme_indices(true).rev().nth(6)
        {
            let tail = label(&tile.source[end..], label_width * 0.6);
            let head = label(&tile.source[..end], label_width - tail.size().x);
            let left = center - (head.size().x + tail.size().x) * 0.5;
            painter.galley(
                pos2(left + head.size().x, at.y - tail.size().y * 0.5),
                tail,
                c.muted,
            );
            painter.galley(pos2(left, at.y - head.size().y * 0.5), head, c.muted);
        } else {
            painter.galley(at - name.size() * 0.5, name, c.muted);
        }
    }
}

fn divider(
    ui: &Ui,
    response: &Response,
    slot: Slot,
    cuts: &[usize],
    hover: Option<Pos2>,
    colors: Palette,
) {
    let Slot {
        center: pos,
        before,
        height,
    } = slot;
    let selected = cuts.contains(&before);
    let hovered = hover.is_some_and(|p| p.distance(pos) < 15.);
    let p = ui.painter();
    let line = if selected || hovered {
        colors.accent
    } else {
        colors.border
    };
    if selected {
        p.vline(
            pos.x,
            pos.y - height * 0.46..=pos.y + height * 0.46,
            (2., line),
        );
    }
    p.circle(
        pos,
        12.,
        if selected {
            colors.action
        } else {
            colors.surface
        },
        (1., line),
    );
    let icon = if selected {
        Color32::WHITE
    } else {
        colors.accent
    };
    p.hline(pos.x - 5.0..=pos.x + 5., pos.y, (1.7, icon));
    if !selected {
        p.vline(pos.x, pos.y - 5.0..=pos.y + 5., (1.7, icon));
    }
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        let label = if selected { "取消分割" } else { "分割" };
        response
            .clone()
            .on_hover_text(format!("在第 {before} 頁後{label}"));
    }
}

fn insertion_mark(
    ui: &Ui,
    slot: Slot,
    pointer: Pos2,
    viewport: Rect,
    selected: usize,
    count: usize,
    c: Palette,
) {
    let p = ui.painter();
    let a = slot.center - vec2(0., slot.height * 0.48);
    let b = slot.center + vec2(0., slot.height * 0.48);
    p.line_segment([a, b], (3., c.accent));
    for end in [a, b] {
        p.circle_filled(end, 4., c.accent);
    }
    let location = if slot.before == count {
        "放到最後".to_owned()
    } else {
        format!("放到第 {} 頁前", slot.before + 1)
    };
    let text = format!("{selected} 頁 · {location}");
    let galley = p.layout_no_wrap(text, FontId::proportional(13.), Color32::WHITE);
    let size = galley.size() + vec2(20., 12.);
    let origin = (pointer + vec2(14., 14.))
        .min(viewport.max - size - vec2(6., 6.))
        .max(viewport.min);
    p.rect_filled(Rect::from_min_size(origin, size), 6., c.action);
    p.galley(origin + vec2(10., 6.), galley, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Event;

    struct View {
        ctx: Context,
        state: GridState,
        size: Vec2,
        mode: Mode<'static>,
        count: usize,
        visible: Vec<usize>,
        time: f64,
    }

    impl View {
        fn new(mode: Mode<'static>) -> Self {
            let mut view = Self {
                ctx: Context::default(),
                state: GridState::new(0),
                size: vec2(764., 514.),
                mode,
                count: 24,
                visible: vec![],
                time: 0.,
            };
            crate::appearance::configure(&view.ctx);
            view.frame(vec![], Modifiers::NONE);
            view
        }

        fn layout(&self) -> Layout {
            Layout::new(
                self.size.x,
                self.size.y,
                self.count,
                matches!(self.mode, Mode::Split(_)),
                self.state.zoom,
            )
        }

        fn frame(&mut self, events: Vec<Event>, modifiers: Modifiers) -> Option<Action> {
            self.time += 1. / 60.;
            let mut action = None;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                events,
                time: Some(self.time),
                modifiers,
                ..Default::default()
            };
            let _ = self.ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    self.visible.clear();
                    let result = self.state.show(ui, self.count, self.mode, |i| {
                        self.visible.push(i);
                        Tile {
                            source: "附錄及頁面整理測試檔案供展示省略文字.pdf",
                            page: i as i32,
                            texture: (i % 2 == 0).then_some((TextureId::User(2), vec2(600., 800.))),
                        }
                    });
                    if result.is_some() {
                        action = result;
                    }
                });
            });
            action
        }

        fn key(&mut self, key: Key, mods: Modifiers) -> Option<Action> {
            let event = Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: mods,
            };
            self.frame(vec![event], mods)
        }

        fn pointer(&mut self, pos: Pos2, pressed: bool, mods: Modifiers) -> Option<Action> {
            self.frame(
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: mods,
                    },
                ],
                mods,
            )
        }

        fn click(&mut self, pos: Pos2, mods: Modifiers) -> Option<Action> {
            self.time += 0.5;
            self.pointer(pos, true, mods);
            self.pointer(pos, false, mods)
        }

        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.pointer(from, true, Modifiers::NONE);
            self.frame(vec![Event::PointerMoved(to)], Modifiers::NONE);
            assert!(self.state.dragging());
        }
    }

    #[test]
    fn select_with_pointer_keyboard_and_checkboxes() {
        let mut view = View::new(Mode::Reorder);
        let grid = view.layout();
        let card = |i| grid.card(i).center();
        assert_eq!(grid.cols, 4);
        assert_eq!(view.click(card(1), Modifiers::NONE), None);
        view.click(card(3), Modifiers::SHIFT);
        assert_eq!(view.state.selected(), [1, 2, 3]);
        view.click(card(0), Modifiers::CTRL);
        assert_eq!(view.state.selected(), [0, 1, 2, 3]);
        view.click(grid.checkbox(2).center(), Modifiers::NONE);
        assert_eq!(view.state.selected(), [0, 1, 3]);
        view.key(Key::ArrowRight, Modifiers::NONE);
        view.key(Key::ArrowRight, Modifiers::SHIFT);
        assert_eq!(view.state.selected(), [3, 4]);
        view.key(Key::ArrowDown, Modifiers::COMMAND);
        assert_eq!(view.state.active(), 8);
        assert_eq!(view.state.selected(), [3, 4]);
        view.key(Key::Space, Modifiers::NONE);
        assert_eq!(view.state.selected(), [3, 4, 8]);
        assert_eq!(view.key(Key::Enter, Modifiers::NONE), Some(Action::Open(8)));
        view.key(Key::A, Modifiers::COMMAND);
        assert_eq!(view.state.selected().len(), 24);
    }

    #[test]
    fn only_an_unmodified_double_click_on_the_same_page_opens_it() {
        let mut view = View::new(Mode::Reorder);
        let grid = view.layout();
        let card = |i| grid.card(i).center();
        for (first, second, mods, expected) in [
            (card(0), card(1), Modifiers::NONE, None),
            (card(2), card(2), Modifiers::CTRL, None),
            (grid.checkbox(3).center(), card(3), Modifiers::NONE, None),
            (card(1), card(1), Modifiers::NONE, Some(Action::Open(1))),
        ] {
            view.click(first, Modifiers::NONE);
            view.pointer(second, true, mods);
            assert_eq!(view.pointer(second, false, mods), expected);
        }
    }

    #[test]
    fn a_cancelled_drop_and_a_shrinking_list_leave_no_invalid_selection() {
        let mut view = View::new(Mode::Reorder);
        view.state.set_selection(3, vec![1, 3, 5]);
        let grid = view.layout();
        view.drag(grid.card(2).center(), grid.card(7).center());
        assert_eq!(view.state.selected(), [2]);
        assert_eq!(view.pointer(pos2(-80., 180.), false, Modifiers::NONE), None);
        assert_eq!(view.state.selected(), [1, 3, 5]);
        view.count = 2;
        view.frame(vec![], Modifiers::NONE);
        assert_eq!(view.state.selected(), [1]);
        assert_eq!(view.state.active(), 1);
        view.count = 0;
        view.frame(vec![], Modifiers::NONE);
        assert!(view.state.selected().is_empty() && view.visible.is_empty());
    }

    #[test]
    fn ctrl_marquee_toggles_while_shift_marquee_extends_selection() {
        let mut view = View::new(Mode::Reorder);
        let grid = view.layout();
        let from = pos2(6., 8.);
        let end = grid.card(5).center();
        for (mods, expected) in [
            (Modifiers::CTRL, vec![0, 3, 4]),
            (Modifiers::SHIFT, vec![0, 1, 3, 4, 5]),
        ] {
            view.state.set_selection(1, vec![1, 3, 5]);
            view.pointer(from, true, mods);
            view.frame(vec![Event::PointerMoved(end)], mods);
            assert_eq!(view.pointer(end, false, mods), None);
            assert_eq!(view.state.selected(), expected);
        }
    }

    #[test]
    fn marquee_and_escape_restore_original_selection() {
        let mut view = View::new(Mode::Reorder);
        view.state.set_selection(3, vec![2, 3]);
        let from = pos2(5., 8.);
        let end = view.layout().card(5).center();
        view.drag(from, end);
        assert_eq!(view.state.selected(), [0, 1, 4, 5]);
        view.key(Key::Escape, Modifiers::NONE);
        view.pointer(end, false, Modifiers::NONE);
        assert_eq!(view.state.selected(), [2, 3]);
        assert_eq!(view.state.active(), 3);
        view.drag(from, end);
        view.pointer(end, false, Modifiers::NONE);
        assert_eq!(view.state.selected(), [0, 1, 4, 5]);
    }

    #[test]
    fn dragging_a_group_submits_one_move_and_undo_restores_focus() {
        let mut view = View::new(Mode::Reorder);
        let grid = view.layout();
        view.state.set_selection(3, vec![3, 1, 3]);
        let to = grid.card(7).left_center() + vec2(8., 0.);
        view.drag(grid.card(3).center(), to);
        assert_eq!(view.state.selected(), [1, 3]);
        assert_eq!(
            view.pointer(to, false, Modifiers::NONE),
            Some(Action::Move {
                pages: vec![1, 3],
                before: 7
            })
        );
        assert!(!view.state.dragging());
        view.state.apply_move(24, 7);
        assert_eq!(view.state.selected(), [5, 6]);
        assert_eq!(view.state.active(), 6);
        assert_eq!(view.frame(vec![], Modifiers::NONE), None);
        view.state.set_selection(3, vec![1, 3]);
        assert_eq!(
            view.key(Key::ArrowLeft, Modifiers::ALT),
            Some(Action::Move {
                pages: vec![1, 3],
                before: 0
            })
        );
        assert_eq!(
            view.key(Key::End, Modifiers::ALT),
            Some(Action::Move {
                pages: vec![1, 3],
                before: 24
            })
        );
    }

    #[test]
    fn split_works_on_both_sides_of_a_row_boundary_and_preview_never_moves() {
        let mut view = View::new(Mode::Split(&[1, 4]));
        let grid = view.layout();
        for (index, after, before) in [(0, true, 1), (3, true, 4), (4, false, 4)] {
            let card = grid.card(index);
            let pos = if after {
                card.right_center() + vec2(grid.gap / 2., 0.)
            } else {
                card.left_center() - vec2(grid.gap / 2., 0.)
            };
            assert_eq!(
                view.click(pos, Modifiers::NONE),
                Some(Action::Split(before))
            );
        }
        view.mode = Mode::Preview;
        let end = grid.card(2).center();
        view.pointer(grid.card(0).center(), true, Modifiers::NONE);
        view.frame(vec![Event::PointerMoved(end)], Modifiers::NONE);
        assert!(!view.state.dragging());
        assert_eq!(view.pointer(end, false, Modifiers::NONE), None);
        assert_eq!(view.key(Key::End, Modifiers::ALT), None);
    }

    #[test]
    fn virtualizes_and_scrolls_by_keyboard_resize_and_drag() {
        let mut view = View::new(Mode::Reorder);
        view.count = 10000;
        view.frame(vec![], Modifiers::NONE);
        assert!(view.visible.len() <= 12);
        view.key(Key::End, Modifiers::NONE);
        view.frame(vec![], Modifiers::NONE);
        assert!(view.visible.contains(&9999), "{:?}", view.visible);
        view.size = vec2(620., 470.);
        view.frame(vec![], Modifiers::NONE);
        view.frame(vec![], Modifiers::NONE);
        assert!(view.visible.contains(&9999));
        view.key(Key::Home, Modifiers::NONE);
        view.frame(vec![], Modifiers::NONE);
        assert_eq!(view.visible.first(), Some(&0));
        let to = pos2(170., 468.);
        view.drag(view.layout().card(0).center(), to);
        for _ in 0..50 {
            view.frame(vec![], Modifiers::NONE);
        }
        assert!(view.visible[0] > 0);
        let result = view.pointer(to, false, Modifiers::NONE);
        assert!(matches!(result,Some(Action::Move {before,..}) if before>6));
    }

    #[test]
    fn read_only_previews_have_one_focus_and_no_multi_selection_shortcuts() {
        for mode in [Mode::Preview, Mode::Inspect, Mode::Split(&[2])] {
            let mut view = View::new(mode);
            let layout = view.layout();
            view.state.set_selection(2, vec![0, 1, 2]);
            view.frame(vec![], Modifiers::NONE);
            assert_eq!(view.state.selected(), [2]);
            view.click(layout.checkbox(1).center(), Modifiers::CTRL);
            assert_eq!(view.state.selected(), [1]);
            view.click(layout.card(3).center(), Modifiers::SHIFT);
            assert_eq!(view.state.selected(), [3]);
            view.key(Key::ArrowLeft, Modifiers::SHIFT);
            assert_eq!(view.state.selected(), [2]);
            view.key(Key::A, Modifiers::COMMAND);
            view.key(Key::Space, Modifiers::NONE);
            view.click(pos2(6., 8.), Modifiers::NONE);
            assert_eq!(view.state.selected(), [2]);
            assert_eq!(view.key(Key::Enter, Modifiers::NONE), Some(Action::Open(2)));
            let p = layout.card(1).center();
            view.click(p, Modifiers::NONE);
            view.pointer(p, true, Modifiers::NONE);
            assert_eq!(
                view.pointer(p, false, Modifiers::NONE),
                Some(Action::Open(1))
            );
            view.pointer(p, true, Modifiers::NONE);
            view.frame(
                vec![Event::PointerMoved(layout.card(3).center())],
                Modifiers::NONE,
            );
            assert!(!view.state.dragging());
            view.pointer(layout.card(3).center(), false, Modifiers::NONE);
            assert_eq!(view.state.selected(), [1]);
        }
    }

    #[test]
    fn checkboxes_only_appear_in_reorder_and_preview_distinguishes_source_pages() {
        for mode in [
            Mode::Reorder,
            Mode::Preview,
            Mode::Inspect,
            Mode::Split(&[]),
        ] {
            let ctx = Context::default();
            crate::appearance::configure(&ctx);
            let mut state = GridState::new(1);
            let out = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(764., 514.))),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        state.show(ui, 3, mode, |i| Tile {
                            source: if i == 2 {
                                "資料整理測試文件含重複的前綴供確認檔名-03.pdf"
                            } else {
                                "A.pdf"
                            },
                            page: if i == 2 { 0 } else { i as i32 },
                            texture: None,
                        });
                    });
                },
            );
            let checkboxes = out
                .shapes
                .iter()
                .filter(|s| matches!(&s.shape,Shape::Rect(r) if r.rect.size()==Vec2::splat(18.)))
                .count();
            assert_eq!(
                checkboxes,
                if matches!(mode, Mode::Reorder) { 3 } else { 0 }
            );
            let labels: Vec<_> = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Text(t) => Some(t.galley.text()),
                    _ => None,
                })
                .collect();
            assert!(labels.contains(&"-03.pdf"));
            if matches!(mode, Mode::Preview) {
                assert!(labels.contains(&"原第 2 頁 · A.pdf"), "{labels:?}");
                assert!(labels.contains(&"原第 1 頁"));
                assert!(labels.contains(&"輸出第 3 頁"));
            } else {
                assert!(labels.contains(&"A.pdf"));
                assert!(labels.contains(&"第 3 頁"));
                assert!(
                    !labels
                        .iter()
                        .any(|line| line.contains("原第") || line.contains("輸出第"))
                );
            }
            if matches!(mode, Mode::Inspect) {
                assert!(
                    !out.shapes
                        .iter()
                        .any(|s| matches!(&s.shape, Shape::Circle(_)))
                );
            }
        }
    }

    #[test]
    fn moved_page_tooltip_only_claims_an_original_number_for_a_merge() {
        for mode in [
            Mode::Reorder,
            Mode::Inspect,
            Mode::Split(&[]),
            Mode::Preview,
        ] {
            let ctx = Context::default();
            crate::appearance::configure(&ctx);
            ctx.style_mut(|style| style.interaction.tooltip_delay = 0.);
            let size = vec2(1180., 580.);
            let grid = Layout::new(size.x, size.y, 6, matches!(mode, Mode::Split(_)), 1.);
            let at = grid.card(5).center();
            let mut state = GridState::new(5);
            let mut draw = |events| {
                ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                            state.show(ui, 6, mode, |i| Tile {
                                source: "Strand-A.pdf",
                                page: if i == 5 { 1 } else { i as i32 },
                                texture: None,
                            });
                        });
                    },
                )
            };
            draw(vec![]);
            draw(vec![Event::PointerMoved(at)]);
            for _ in 0..5 {
                draw(vec![]);
            }
            let out = draw(vec![]);
            let text = out
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text().contains("雙擊") => Some(t.galley.text()),
                    _ => None,
                })
                .expect("hover help");
            let expected = if matches!(mode, Mode::Preview) {
                "輸出第 6 頁 · 原第 2 頁 · Strand-A.pdf"
            } else {
                "第 6 頁 · Strand-A.pdf"
            };
            assert_eq!(text.lines().next(), Some(expected));
        }
    }

    #[test]
    fn zoom_reflows_cards_but_keeps_the_active_page_in_a_narrow_viewport() {
        let mut view = View::new(Mode::Preview);
        view.size = vec2(382., 320.);
        view.count = 1000;
        view.state.set_selection(773, vec![773]);
        for (input, expected) in [
            (1., 1.),
            (0.3, 0.85),
            (1.28, 1.28),
            (2., 1.65),
            (f32::NAN, 1.65),
            (1., 1.),
        ] {
            view.state.set_zoom(input);
            view.frame(vec![], Modifiers::NONE);
            view.frame(vec![], Modifiers::NONE);
            assert_eq!(view.state.zoom, expected);
            assert!(view.visible.contains(&773), "{input} {:?}", view.visible);
            let layout = view.layout();
            assert_eq!(layout.height, (216. * expected).round());
            assert!(layout.card(0).left() >= 0.);
            assert!(layout.card(layout.cols - 1).right() <= view.size.x);
            assert_eq!(layout.hit(layout.card(773).center()), Some(773));
            assert!(layout.visible(layout.card(773).shrink(1.)).contains(&773));
            view.state.set_zoom(expected);
            assert!(!view.state.reveal);
        }
        view.state.set_zoom(1.65);
        view.key(Key::End, Modifiers::NONE);
        view.frame(vec![], Modifiers::NONE);
        assert!(view.visible.contains(&999));
    }

    #[test]
    fn zoomed_split_buttons_at_wrapped_boundaries_emit_the_same_gap() {
        for width in [230., 382., 764.] {
            for zoom in [0.85, 1., 1.25, 1.65] {
                let mut view = View::new(Mode::Split(&[1]));
                view.size = vec2(width, 840.);
                view.state.set_zoom(zoom);
                view.frame(vec![], Modifiers::NONE);
                let grid = view.layout();
                let boundary = grid.cols;
                let half = vec2(grid.gap * 0.5, 0.);
                let right = grid.card(boundary - 1).right_center() + half;
                let left = grid.card(boundary).left_center() - half;
                for pos in [right, left] {
                    assert!(pos.x >= 15. && pos.x <= width - 15.);
                    assert_eq!(grid.divider(pos), Some(boundary));
                    assert_eq!(
                        view.click(pos, Modifiers::NONE),
                        Some(Action::Split(boundary))
                    );
                }
            }
        }
    }

    #[test]
    fn zoom_preserves_reorder_drag_drop_and_cancels_a_stale_drag() {
        let mut view = View::new(Mode::Reorder);
        view.size = vec2(940., 830.);
        view.state.set_zoom(1.55);
        view.frame(vec![], Modifiers::NONE);
        let grid = view.layout();
        view.state.set_selection(1, vec![0, 1]);
        let end = grid.card(grid.cols + 1).right_center() - vec2(2., 0.);
        view.drag(grid.card(1).center(), end);
        assert_eq!(
            view.pointer(end, false, Modifiers::NONE),
            Some(Action::Move {
                pages: vec![0, 1],
                before: grid.cols + 2
            })
        );
        view.drag(grid.card(2).center(), end);
        view.state.set_zoom(0.85);
        assert!(!view.state.dragging());
        assert_eq!(view.state.selected(), [0, 1]);
        assert_eq!(view.pointer(end, false, Modifiers::NONE), None);
    }

    #[test]
    fn every_small_permutation_keeps_selected_sheets_and_active_sheet() {
        for count in 1..=7 {
            for mask in 1..1 << count {
                let chosen = |i: &usize| mask & (1 << i) != 0;
                let pages: Vec<_> = (0..count).filter(chosen).collect();
                for before in 0..=count {
                    let mut order: Vec<_> = (0..before).filter(|i| !chosen(i)).collect();
                    order.extend(pages.iter().copied());
                    order.extend((before..count).filter(|i| !chosen(i)));
                    for active in 0..count {
                        let mut state = GridState::new(active);
                        state.set_selection(active, pages.clone());
                        assert_eq!(
                            state.selection.movement(before).is_none(),
                            order.iter().copied().eq(0..count)
                        );
                        state.apply_move(count, before);
                        assert_eq!(order[state.active()], active);
                        assert!(
                            state
                                .selected()
                                .iter()
                                .map(|&i| order[i])
                                .eq(pages.iter().copied())
                        );
                    }
                }
            }
        }
    }
}
