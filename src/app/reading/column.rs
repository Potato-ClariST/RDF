//! A reflowable plain text view. It owns no PDF zoom or scroll state.
use super::*;
use egui::text::{CCursor, CCursorRange};

#[cfg(test)]
mod tests;

const SIZE_KEY: &str = "rdf.column_font_size";
const DEFAULT_SIZE: f32 = 20.;
const MIN_SIZE: f32 = 14.;
const MAX_SIZE: f32 = 44.;

pub(super) struct Column {
    active: bool,
    size: f32,
    changed: bool,
    page: Option<Sheet>,
}

impl Default for Column {
    fn default() -> Self {
        Self {
            active: false,
            size: DEFAULT_SIZE,
            changed: false,
            page: None,
        }
    }
}

struct Sheet {
    body: String,
    selection: Option<CCursorRange>,
    anchor: Option<Anchor>,
}

struct Anchor {
    width: f32,
    size: f32,
    cursor: CCursor,
    offset: f32,
}

fn text_id() -> Id {
    Id::new("column-body")
}

impl Column {
    pub(super) fn load(&mut self, storage: Option<&dyn eframe::Storage>) {
        self.size = storage
            .and_then(|s| s.get_string(SIZE_KEY))
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|v| (MIN_SIZE..=MAX_SIZE).contains(v))
            .unwrap_or(DEFAULT_SIZE);
    }

    pub(super) fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if std::mem::take(&mut self.changed) {
            storage.set_string(SIZE_KEY, self.size.round().to_string());
        }
    }

    fn resize(&mut self, size: f32) {
        if size.is_finite() {
            self.size = size.clamp(MIN_SIZE, MAX_SIZE);
            self.changed = true;
        }
    }

    fn selected(&self) -> Option<&str> {
        let page = self.page.as_ref()?;
        page.selection
            .filter(|range| !range.is_empty())
            .map(|range| range.slice_str(&page.body))
    }
}

impl Settings {
    #[cfg(windows)]
    pub(in crate::app) fn column_selection(&self) -> Option<&str> {
        self.column.selected()
    }

    #[cfg(windows)]
    pub(in crate::app) fn reading_text(layer: &PageText) -> String {
        page_text(layer)
    }

    pub(in crate::app) fn single_column(&self) -> bool {
        self.column.active
    }

    pub(in crate::app) fn refresh_column(&mut self) {
        self.column.page = None;
    }

    pub(in crate::app) fn leave_column(&mut self) {
        self.column.active = false;
        self.refresh_column();
    }
}

fn page_text(layer: &PageText) -> String {
    // Keep native reading order, including OCR. PDFium also returns synthetic
    // CR/LF, ligatures and combining marks without bounds. The PDF layer
    // already removes confirmed off-page glyphs.
    let mut text = String::with_capacity(layer.glyphs.len());
    let mut cr = false;
    for g in &layer.glyphs {
        match g.text {
            '\r' => text.push('\n'),
            '\n' if cr => (),
            '\n' | '\t' => text.push(g.text),
            c if !c.is_control() => text.push(c),
            _ => (),
        }
        cr = g.text == '\r';
    }
    text.truncate(text.trim_end().len());
    text
}

impl Reader {
    pub(in crate::app) fn enter_column(&mut self) {
        if self.busy || self.redactions.is_some() || self.info.is_none() {
            return;
        }
        self.editing = false;
        self.focused_field = None;
        self.focus_form = None;
        self.find.reveal = false;
        self.selection = None;
        self.set_tool(PageTool::Select);
        self.reading.refresh_column();
        self.reading.column.active = true;
        self.keyboard.caret = None;
        self.keyboard.wanted = Some(FocusTarget::Column);
    }

    pub(in crate::app) fn column_button(&mut self, ui: &mut Ui) {
        let response = ui
            .add_enabled(!self.busy && self.redactions.is_none(), button("單欄閱讀"))
            .on_hover_text("單欄閱讀 · Ctrl+Shift+R。圖片、表格及原始版面請返回原頁查看。");
        keyboard::named(&response, "單欄閱讀", "Ctrl+Shift+R");
        if response.clicked() {
            self.enter_column();
            ui.close();
        }
    }

    pub(in crate::app) fn column_size_controls(&mut self, ui: &mut Ui) {
        let col = &mut self.reading.column;
        let size = col.size.round();
        let less = ui
            .add_enabled(size > MIN_SIZE, button("A−"))
            .on_hover_text("縮小字級 · Ctrl+−");
        keyboard::named(&less, "縮小字級", "Ctrl+-");
        if less.clicked() {
            col.resize(size - 2.);
        }
        let reset = ui
            .button(format!("字級 {size:.0}"))
            .on_hover_text("還原字級 · Ctrl+0");
        keyboard::named(&reset, &format!("還原字級 · 目前 {size:.0}"), "Ctrl+0");
        if reset.clicked() {
            col.resize(DEFAULT_SIZE);
        }
        let more = ui
            .add_enabled(size < MAX_SIZE, button("A+"))
            .on_hover_text("放大字級 · Ctrl++");
        keyboard::named(&more, "放大字級", "Ctrl++");
        if more.clicked() {
            col.resize(size + 2.);
        }
    }

    pub(in crate::app) fn column_controls(&mut self, ui: &mut Ui) {
        self.column_size_controls(ui);
        let close = ui.button("返回原頁").on_hover_text("返回 PDF 版面 · Esc");
        keyboard::named(&close, "返回原頁", "Esc");
        if close.clicked() {
            self.reading.leave_column();
            self.keyboard.wanted = Some(FocusTarget::Page);
            return;
        }
        #[cfg(windows)]
        if ui.available_width() >= 54. {
            self.speech_button(ui, false);
        }
        if ui.available_width() >= 116. && self.access().copy {
            let text = if self.reading.column.selected().is_some() {
                "複製所選文字"
            } else {
                "複製本頁文字"
            };
            let ready = self
                .reading
                .column
                .page
                .as_ref()
                .is_some_and(|p| !p.body.is_empty());
            let response = ui.add_enabled(ready, button(text));
            keyboard::named(&response, text, "Ctrl+C");
            if response.clicked() {
                self.copy_column(ui.ctx());
            }
        }
    }

    fn copy_column(&mut self, ctx: &Context) {
        if !self.access().copy || self.redactions.is_some() {
            self.status = "此文件不允許複製文字".into();
            return;
        }
        let col = &self.reading.column;
        if let Some(text) = col.selected() {
            ctx.copy_text(text.to_owned());
            self.status = "已複製所選文字".into();
        } else if let Some(page) = &col.page
            && !page.body.is_empty()
        {
            ctx.copy_text(page.body.clone());
            self.status = "已複製目前頁面的文字".into();
        } else {
            self.report_no_text();
        }
    }

    pub(in crate::app) fn column_shortcuts(&mut self, ctx: &Context, typing: bool) {
        if Popup::is_any_open(ctx) || (typing && !ctx.memory(|m| m.has_focus(text_id()))) {
            return;
        }
        let key = |modifiers, key| ctx.input_mut(|input| input.consume_key(modifiers, key));
        let command = |k| key(Modifiers::COMMAND, k);
        if key(Modifiers::NONE, Key::Escape) {
            ctx.memory_mut(|m| m.surrender_focus(text_id()));
            self.reading.leave_column();
            self.keyboard.wanted = Some(FocusTarget::Page);
        } else if key(Modifiers::NONE, Key::PageDown) {
            self.navigate(self.page + 1);
            self.keyboard.wanted = Some(FocusTarget::Column);
        } else if key(Modifiers::NONE, Key::PageUp) {
            self.navigate(self.page - 1);
            self.keyboard.wanted = Some(FocusTarget::Column);
        } else if command(Key::Plus) || command(Key::Equals) {
            self.reading
                .column
                .resize(self.reading.column.size.round() + 2.);
        } else if command(Key::Minus) {
            self.reading
                .column
                .resize(self.reading.column.size.round() - 2.);
        } else if command(Key::Num0) || command(Key::Num1) {
            self.reading.column.resize(DEFAULT_SIZE);
        } else if command(Key::Num2) {
            self.reading.leave_column();
            self.fit_width();
        } else if command(Key::A) {
            if self.access().copy
                && let Some(page) = &mut self.reading.column.page
                && !page.body.is_empty()
            {
                let range =
                    CCursorRange::two(CCursor::default(), CCursor::new(page.body.chars().count()));
                let mut state = TextEdit::load_state(ctx, text_id()).unwrap_or_default();
                state.cursor.set_char_range(Some(range));
                state.store(ctx, text_id());
                page.selection = Some(range);
                ctx.memory_mut(|m| m.request_focus(text_id()));
            }
        } else if ctx.input_mut(|input| {
            let before = input.events.len();
            input.events.retain(|event| !matches!(event, Event::Copy));
            before > input.events.len()
        }) || command(Key::C)
        {
            self.copy_column(ctx);
        } else {
            self.navigation_keys(ctx);
        }
    }

    pub(in crate::app) fn column_canvas(&mut self, ui: &mut Ui) {
        let viewport = ui.available_rect_before_wrap();
        let (zoom, _) = self.canvas_gesture(ui.ctx(), viewport);
        if zoom != 1. {
            self.reading.column.resize(self.reading.column.size * zoom);
        }
        // Continuous PDF mode normally evicts text at paint time. This view
        // bypasses its paint loop, so keep only nearby text layers ourselves.
        self.page_text
            .retain(|page, _| page.abs_diff(self.page) <= 2);
        self.queue_text(self.page);
        let copy = self.access().copy;
        let paper = self.reading.paper;
        let selection = self.reading.selection();
        let size = self.reading.column.size.round();
        let fresh = self.reading.column.page.is_none();
        let mut area = ScrollArea::vertical()
            .animated(false)
            .auto_shrink([false, false])
            .id_salt("column");
        if fresh {
            area = area.vertical_scroll_offset(0.);
            ui.ctx()
                .data_mut(|d| d.remove::<egui::text_edit::TextEditState>(text_id()));
            if let Some(layer) = self.active_text() {
                self.reading.column.page = Some(Sheet {
                    body: page_text(layer),
                    selection: None,
                    anchor: None,
                });
            }
        }
        let count = self.count();
        let scan = self.active_text().is_some_and(PageText::image_only);
        let failed = matches!(self.page_text.get(&self.page), Some(None));
        let blocked = self.canvas_blocked(ui.ctx());
        let mut next = false;
        area.show(ui, |ui| {
            let width = (ui.available_width() - 24.).clamp(80., (size * 37.).clamp(560., 860.));
            let inset = if width < 460. { 16 } else { 32 };
            let left = ((ui.available_width() - width) / 2.).max(0.);
            let rect = Rect::from_min_size(ui.cursor().min + vec2(left, 12.), vec2(width, 0.));
            ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
                Frame::new().fill(paper.paper()).corner_radius(8).inner_margin(inset).show(ui, |ui| {
                    ui.set_width(width - 2. * inset as f32);
                    ui.set_min_height((viewport.height() - 24. - 2. * inset as f32).max(0.));
                    let ink = paper.ink();
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(RichText::new("單欄閱讀").color(ink));
                        ui.label(RichText::new(format!("第 {} / {} 頁", self.page + 1, count)).color(ink));
                        if !copy {
                            ui.small(RichText::new("此文件不允許複製文字").color(ink));
                        }
                    });
                    ui.add_space(6.);
                    ui.separator();
                    ui.add_space(10.);
                    let mut cursor = PageCursor::Arrow;
                    if let Some(sheet) = &mut self.reading.column.page && !sheet.body.is_empty() {
                        let response = sheet.show(ui, size, ink, selection, copy);
                        self.keyboard.track(&response, FocusTarget::Column);
                        if !copy && response.has_focus() {
                            let line=size*1.5;
                            if keyboard::take(ui.ctx(),Key::ArrowDown,false,false) {
                                ui.scroll_with_delta(vec2(0.,-line));
                            } else if keyboard::take(ui.ctx(),Key::ArrowUp,false,false){
                                ui.scroll_with_delta(vec2(0.,line));
                            }
                        }
                        if copy && response.hovered() {
                            cursor = PageCursor::Text;
                        }
                    } else if self.reading.column.page.is_some() || failed {
                        let message = if failed {
                            "未能讀取本頁文字，請返回原頁查看。"
                        } else if scan {
                            "這是掃描或圖片頁，目前沒有可讀取的文字。請返回原頁查看，或先使用文字辨識。"
                        } else {
                            "本頁沒有可讀取的文字，請返回原頁查看。"
                        };
                        let response=ui.add(Label::new(RichText::new(message).size(size).color(ink))
                            .selectable(false).sense(Sense::focusable_noninteractive()));
                        keyboard::named(&response,message,"");
                        self.keyboard.track(&response,FocusTarget::Column);
                    } else {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new("正在讀取文字…").color(ink));
                        });
                    }
                    ui.add_space(20.);
                    if self.page + 1 < count {
                        let turn=ui.button("閱讀下一頁");
                        keyboard::named(&turn,"閱讀下一頁","Page Down");
                        next = turn.clicked();
                    } else {
                        ui.small(RichText::new("文件結尾").color(ink));
                    }
                    if !blocked && let Some(point) = ui.ctx().pointer_hover_pos()
                        && ui.rect_contains_pointer(ui.min_rect()) {
                        let painter = ui.ctx().layer_painter(LayerId::new(Order::Foreground, Id::new("pdf-page-cursor")));
                        paint_cursor(&painter, point, cursor);
                        ui.ctx().set_cursor_icon(CursorIcon::None);
                    }
                });
            });
            ui.add_space(12.);
        });
        if next {
            self.navigate(self.page + 1);
            self.keyboard.wanted = Some(FocusTarget::Column);
        }
    }
}

impl Sheet {
    fn show(
        &mut self,
        ui: &mut Ui,
        size: f32,
        ink: Color32,
        tint: Color32,
        copy: bool,
    ) -> Response {
        let width = ui.available_width();
        ui.visuals_mut().selection.bg_fill = tint;
        ui.visuals_mut().selection.stroke.color = ink;
        ui.visuals_mut().text_cursor.stroke.color = ink;
        let mut body = self.body.as_str();
        let (pos, galley, response) = if copy {
            let mut out = TextEdit::multiline(&mut body)
                .id(text_id())
                .desired_width(width)
                .desired_rows(1)
                .margin(Margin::ZERO)
                .font(FontId::proportional(size))
                .text_color(ink)
                .cursor_at_end(false)
                .frame(false)
                .show(ui);
            ui.ctx().accesskit_node_builder(text_id(), |node| {
                node.set_read_only();
                node.set_label("單欄閱讀正文");
            });
            // The immutable TextBuffer cannot change. Do not leave old page
            // text in the generic editor's undo history after file changes.
            out.state.clear_undoer();
            self.selection = out.state.cursor.char_range();
            (out.galley_pos, out.galley, out.response)
        } else {
            self.selection = None;
            let (pos, galley, response) = Label::new(RichText::new(body).size(size).color(ink))
                .wrap()
                .selectable(false)
                .sense(Sense::focusable_noninteractive())
                .layout_in_ui(ui);
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, ui.is_enabled(), body));
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_read_only();
                node.set_label("單欄閱讀正文");
                node.set_description("此文件不允許複製文字");
                node.set_value(body);
            });
            ui.painter().galley(pos, galley.clone(), ink);
            (pos, galley, response)
        };
        let top = ui.clip_rect().top();
        if let Some(previous) = &self.anchor
            && (previous.width != width || previous.size != size)
        {
            let row = galley.pos_from_cursor(previous.cursor);
            let delta = top + previous.offset - (pos.y + row.min.y);
            ui.scroll_with_delta(vec2(0., delta));
            self.anchor = Some(Anchor {
                width,
                size,
                ..*previous
            });
        } else if pos.y < top {
            let cursor = galley.cursor_from_pos(vec2(0., top - pos.y));
            let offset = galley.pos_from_cursor(cursor).min.y + pos.y - top;
            self.anchor = Some(Anchor {
                width,
                size,
                cursor,
                offset,
            });
        } else {
            self.anchor = None;
        }
        response
    }
}
