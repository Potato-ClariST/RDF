//! Jumps have a history. A wheel movement only changes the current view.
use super::*;
use serde::{Deserialize, Serialize};

/// Content coordinates survive a different window size, DPI or sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Place {
    pub page: i32,
    pub continuous: bool,
    #[serde(default)]
    pub facing: Facing,
    pub fit: Fit,
    pub zoom: f32,
    // Centre x and top y of the viewport relative to the current sheet.
    pub x: f32,
    pub y: f32,
}

impl Place {
    pub fn valid(self) -> bool {
        self.page >= 0
            && match self.fit {
                Fit::Percent => (0.1..=8.).contains(&self.zoom),
                _ => (0.25..=8.).contains(&self.zoom),
            }
            && self.x.is_finite()
            && self.y.is_finite()
            && self.x.abs() < 100.
            && self.y.abs() < 100.
    }

    pub fn offset(self, bounds: Rect, viewport: Vec2) -> Vec2 {
        let p = bounds.min + vec2(self.x, self.y) * bounds.size();
        (p.to_vec2() - vec2(viewport.x * 0.5, self.margin())).max(Vec2::ZERO)
    }

    fn margin(self) -> f32 {
        if self.continuous || self.facing.enabled {
            20.
        } else {
            19.
        }
    }
}

#[derive(Default)]
pub(super) struct History {
    back: VecDeque<Place>,
    forward: VecDeque<Place>,
}

impl History {
    fn push(stack: &mut VecDeque<Place>, view: Place) {
        if stack.back() != Some(&view) {
            if stack.len() == 100 {
                stack.pop_front();
            }
            stack.push_back(view);
        }
    }
}

impl Reader {
    pub(super) fn includes_page(&self, page: i32) -> bool {
        (0..self.count()).contains(&page)
            && (self.continuous
                || self
                    .facing
                    .row(self.page as usize, self.count() as usize)
                    .contains(&(page as usize)))
    }

    pub(super) fn visible_layout(&self) -> Facing {
        if self.reading.single_column() {
            Facing::default()
        } else {
            self.facing
        }
    }

    pub(super) fn turn_row(&mut self, forward: bool) {
        let count = self.count() as usize;
        let row = self.visible_layout().row(self.page as usize, count);
        let target = if forward {
            (row.end < count).then_some(row.end)
        } else {
            row.start
                .checked_sub(1)
                .map(|i| self.visible_layout().row(i, count).start)
        };
        if let Some(page) = target {
            self.navigate(page as i32);
        }
    }

    fn set_reading_mode(&mut self, continuous: bool, facing: Facing) {
        if (self.continuous, self.facing) == (continuous, facing) {
            return;
        }
        self.continuous = continuous;
        self.facing = facing;
        self.strip = None;
        self.reset_scroll =
            self.fit == Fit::Page || self.page_view.is_none_or(|v| v.index != self.page);
        // Fixed and scrolling spreads have separate ScrollAreas. Their first
        // row can have exactly the same geometry, so the normal resize logic
        // alone would leave the destination at an unrelated saved offset.
        self.restored_scroll =
            (!self.reset_scroll).then_some(self.restored_scroll.unwrap_or(self.scroll_offset));
        if let Some(p) = &mut self.pending_place {
            p.continuous = continuous;
            p.facing = facing;
        }
    }

    pub(super) fn reading_menu(&mut self, ui: &mut Ui) {
        // Two short rows leave room for fit and history commands on small screens.
        for (enabled, single, scrolling) in
            [(false, "單頁", "連續捲動"), (true, "對頁", "連續對頁")]
        {
            ui.horizontal(|ui| {
                for (continuous, title) in [(false, single), (true, scrolling)] {
                    let selected = self.continuous == continuous && self.facing.enabled == enabled;
                    if ui
                        .add_sized([80., 25.], Button::selectable(selected, title))
                        .clicked()
                    {
                        self.set_reading_mode(
                            continuous,
                            Facing {
                                enabled,
                                ..self.facing
                            },
                        );
                        ui.close();
                    }
                }
            });
        }
        let mut facing = self.facing;
        if ui
            .add_enabled(
                facing.enabled,
                Checkbox::new(&mut facing.cover, "封面獨立顯示"),
            )
            .on_hover_text("首頁單獨成行，其後從第 2、3 頁開始配對")
            .on_disabled_hover_text("請先選擇對頁或連續對頁")
            .changed()
        {
            self.set_reading_mode(self.continuous, facing);
            ui.close();
        }
    }

    pub(super) fn current_place(&self) -> Place {
        if let Some(p) = self.pending_place {
            return p;
        }
        let mut place = Place {
            page: self.page,
            continuous: self.continuous,
            facing: self.facing,
            fit: self.fit,
            zoom: self.zoom,
            x: 0.5,
            y: 0.,
        };
        if !self.reset_scroll
            && let Some(view) = self.page_view.filter(|v| v.index == self.page)
        {
            let pos = self.restored_scroll.unwrap_or(self.scroll_offset)
                + vec2(view.viewport.x * 0.5, place.margin());
            let rel = (pos - view.bounds.min.to_vec2()) / view.bounds.size();
            place.x = rel.x;
            place.y = rel.y;
        }
        place
    }

    pub(super) fn restore_place(&mut self, mut place: Place) {
        if !place.valid() || self.count() == 0 {
            return;
        }
        if place.page >= self.count() {
            place.page = self.count() - 1;
            place.y = 0.;
        }
        self.find.reveal = false;
        self.selection = None;
        self.set_tool(PageTool::Select);
        self.continuous = place.continuous;
        self.facing = place.facing;
        self.fit = place.fit;
        self.zoom = place.zoom;
        self.zoom_controls = Default::default();
        self.restored_scroll = None;
        self.focus_page(place.page);
        self.pending_place = Some(place);
        self.reset_scroll = false;
    }

    pub(super) fn remember_jump(&mut self) {
        if self.redactions.is_some() || self.count() == 0 {
            return;
        }
        let place = self.current_place();
        History::push(&mut self.history.back, place);
        self.history.forward.clear();
    }

    pub(super) fn travel(&mut self, back: bool) {
        if self.busy || self.redactions.is_some() {
            return;
        }
        let place = self.current_place();
        let history = &mut self.history;
        let (from, to) = if back {
            (&mut history.back, &mut history.forward)
        } else {
            (&mut history.forward, &mut history.back)
        };
        while let Some(next) = from.pop_back() {
            if next != place && next.page < self.info.as_ref().map_or(0, |i| i.pages) {
                History::push(to, place);
                self.restore_place(next);
                let action = if back { "已返回" } else { "已前往" };
                let shortcut = if back {
                    "Alt+→ 前進"
                } else {
                    "Alt+← 返回"
                };
                self.status = format!("{action}第 {} 頁 · {shortcut}", next.page + 1);
                return;
            }
        }
    }

    pub(super) fn travel_buttons(&mut self, ui: &mut Ui, menu: bool) {
        for (back, label, key) in [(true, "返回", "Alt+←"), (false, "前進", "Alt+→")] {
            let enabled = if back {
                !self.history.back.is_empty()
            } else {
                !self.history.forward.is_empty()
            };
            let name = match (menu, back) {
                (false, _) => label,
                (true, true) => "返回上一個位置",
                (true, false) => "前進下一個位置",
            };
            if ui
                .add_enabled(enabled && !self.busy, button(name))
                .on_hover_text(format!("{label}閱讀位置 · {key}"))
                .clicked()
            {
                self.travel(back);
                if menu {
                    ui.close();
                }
            }
        }
    }

    pub(super) fn navigation_keys(&mut self, ctx: &Context) -> bool {
        for (back, arrow, mouse) in [
            (true, Key::ArrowLeft, PointerButton::Extra1),
            (false, Key::ArrowRight, PointerButton::Extra2),
        ] {
            if ctx.input_mut(|i| {
                i.consume_key(Modifiers::ALT, arrow) || i.pointer.button_clicked(mouse)
            }) {
                self.travel(back);
                return true;
            }
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Num2)) {
            self.fit_width();
            return true;
        }
        false
    }

    pub(super) fn fit_width(&mut self) {
        self.fit = Fit::Width;
        self.zoom = 1.;
        self.zoom_controls = Default::default();
        self.pending_place = None;
        self.restored_scroll = None;
    }

    pub(super) fn link_at(&self, pos: Pos2) -> Option<&Link> {
        let layer = self.active_text()?;
        if layer.fields.iter().any(|field| field.bounds.contains(pos)) {
            return None;
        }
        layer.links.iter().find(|link| link.hit(pos))
    }

    pub(super) fn follow_link(&mut self, target: LinkTarget) {
        match target {
            LinkTarget::Page { page, view, top } => {
                if !(0..self.count()).contains(&page) {
                    return;
                }
                self.remember_jump();
                let (fit, zoom) = match view {
                    DestinationView::Current => (self.fit, self.zoom),
                    DestinationView::Page => (Fit::Page, 1.),
                    DestinationView::Width => (Fit::Width, 1.),
                };
                self.restore_place(Place {
                    page,
                    continuous: self.continuous,
                    facing: self.facing,
                    fit,
                    zoom,
                    x: 0.5,
                    y: top,
                });
                self.status = format!("已前往第 {} 頁 · Alt+← 返回", page + 1);
            }
            LinkTarget::Web(url) => self.website = Some(url),
            LinkTarget::Unsupported => {
                self.status = "未開啟連結 · 僅支援文件內頁面和 HTTP 或 HTTPS 網址".into()
            }
        }
    }

    pub(super) fn website_dialog(&mut self, ctx: &Context) {
        let Some(url) = self.website.as_ref() else {
            return;
        };
        let mut open = false;
        let mut cancel = false;
        let modal = Modal::new(Id::new("confirm_website")).show(ctx, |ui| {
            ui.set_width(410.0_f32.min(ctx.content_rect().width() - 60.));
            ui.heading("開啟外部網站？");
            ui.add_space(6.);
            ui.label("此連結來自 PDF。請先確認網址，再用預設瀏覽器開啟。");
            ui.add_space(8.);
            ui.add(Label::new(RichText::new(url.origin().ascii_serialization()).strong()).wrap());
            ScrollArea::vertical().max_height(105.).show(ui, |ui| {
                ui.add(Label::new(url.as_str()).wrap().selectable(true));
            });
            ui.add_space(12.);
            ui.horizontal(|ui| {
                cancel = ui.button("取消").clicked();
                open = ui
                    .add(primary("在瀏覽器開啟", Palette::current(ctx)))
                    .clicked();
            });
        });
        if cancel || modal.should_close() {
            self.website = None;
        } else if open && let Some(url) = self.website.take() {
            ctx.open_url(egui::OpenUrl::new_tab(url.to_string()));
        }
    }
}
