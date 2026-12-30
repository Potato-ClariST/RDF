//! PDF glyphs are indexed inclusively. A keyboard cursor sits between glyphs.
use super::*;
use egui::text::{CCursor, CCursorRange};
use unicode_segmentation::UnicodeSegmentation;
mod passages;

pub(in crate::app) struct Caret {
    anchor: usize,
    head: usize,
    reveal: bool,
    reveal_thumbnail: bool,
    pub(super) by_character: bool,
    passage: Option<passages::Passage>,
    arrival: Option<passages::Edge>,
}

impl Default for Caret {
    fn default() -> Self {
        Self {
            anchor: 0,
            head: 0,
            reveal: true,
            reveal_thumbnail: true,
            by_character: false,
            passage: None,
            arrival: None,
        }
    }
}

struct Text {
    body: String,
    glyphs: Vec<usize>,
    lines: Vec<usize>,
}

impl Text {
    fn from(layer: &PageText) -> Self {
        let mut body = String::with_capacity(layer.glyphs.len());
        let mut glyphs = Vec::with_capacity(layer.glyphs.len());
        let mut lines = vec![0];
        for (index, g) in layer.glyphs.iter().enumerate() {
            let c = match g.text {
                '\n' if index > 0 && layer.glyphs[index - 1].text == '\r' => continue,
                '\r' | '\n' => '\n',
                '\t' => ' ',
                c if !c.is_control() => c,
                _ => continue,
            };
            glyphs.push(index);
            body.push(c);
            if c == '\n' {
                lines.push(glyphs.len());
            }
        }
        Self {
            body,
            glyphs,
            lines,
        }
    }
    fn line_end(&self, line: usize) -> usize {
        self.lines
            .get(line + 1)
            .map_or(self.glyphs.len(), |i| i - 1)
    }
    fn requested_caret(&self, ui: &Ui, id: Id) -> Option<Caret> {
        let selection = ui.input(|input| {
            input
                .accesskit_action_requests(id, accesskit::Action::SetTextSelection)
                .filter_map(|request| match &request.data {
                    Some(accesskit::ActionData::SetTextSelection(range)) => Some(*range),
                    _ => None,
                })
                .last()
        })?;
        // The text widget helper uses id.with(row) for its text runs. Ignore
        // stale requests that no longer describe this page or this line.
        let offset = |point: accesskit::TextPosition| {
            let row = (0..self.lines.len())
                .find(|&i| accesskit::NodeId::from(id.with(i).value()) == point.node)?;
            let end = self
                .lines
                .get(row + 1)
                .copied()
                .unwrap_or(self.glyphs.len());
            self.lines[row]
                .checked_add(point.character_index)
                .filter(|i| *i <= end)
        };
        Some(Caret {
            anchor: offset(selection.anchor)?,
            head: offset(selection.focus)?,
            reveal: true,
            reveal_thumbnail: false,
            ..Default::default()
        })
    }
    fn adjacent(&self, head: usize, forward: bool, word: bool) -> usize {
        let mut last = 0;
        let mut count = 0;
        let mut boundaries = |part: &str| {
            let boundary = count;
            count += part.chars().count();
            if forward {
                (boundary > head && (!word || !part.trim().is_empty())).then_some(boundary)
            } else if boundary >= head {
                Some(last)
            } else {
                if !word || !part.trim().is_empty() {
                    last = boundary;
                }
                None
            }
        };
        if word {
            self.body.split_word_bounds().find_map(&mut boundaries)
        } else {
            self.body.graphemes(true).find_map(&mut boundaries)
        }
        .unwrap_or(if forward { self.glyphs.len() } else { last })
    }
    fn position(&self, layer: &PageText, index: usize, page: Rect) -> Option<Rect> {
        let bounds = |&i: &usize| layer.glyphs[i].bounds;
        let next = self.glyphs.get(index..)?.iter().find_map(bounds);
        let previous = || self.glyphs[..index].iter().rev().find_map(bounds);
        let after = self
            .glyphs
            .get(index)
            .is_none_or(|&i| matches!(layer.glyphs[i].text, '\r' | '\n'));
        let area = if after {
            previous().or(next)?
        } else {
            next.or_else(previous)?
        };
        let area = annotation_pixels(page, area);
        let x = if after { area.right() } else { area.left() };
        Some(Rect::from_center_size(
            pos2(x, area.center().y),
            vec2(2., area.height().max(10.)),
        ))
    }
}

impl Caret {
    pub(super) fn reset_position(&mut self) {
        *self = Self {
            by_character: self.by_character,
            ..Default::default()
        };
    }

    fn move_to(&mut self, text: &Text, key: Key, command: bool, shift: bool) {
        self.arrival = None;
        self.passage = None;
        let head = self.head.min(text.glyphs.len());
        let row = text
            .lines
            .partition_point(|&start| start <= head)
            .saturating_sub(1);
        let column = head - text.lines[row];
        self.head = match key {
            Key::A if command => {
                self.anchor = 0;
                text.glyphs.len()
            }
            Key::ArrowLeft if !shift && head != self.anchor => head.min(self.anchor),
            Key::ArrowRight if !shift && head != self.anchor => head.max(self.anchor),
            Key::ArrowLeft | Key::ArrowRight => {
                text.adjacent(head, key == Key::ArrowRight, command)
            }
            Key::Home => text.lines[row],
            Key::End => text.line_end(row),
            Key::ArrowUp if row > 0 => (text.lines[row - 1] + column).min(text.line_end(row - 1)),
            Key::ArrowDown if row + 1 < text.lines.len() => {
                (text.lines[row + 1] + column).min(text.line_end(row + 1))
            }
            Key::ArrowUp => 0,
            Key::ArrowDown => text.glyphs.len(),
            _ => head,
        }
        .min(text.glyphs.len());
        if !shift && key != Key::A {
            self.anchor = self.head;
        }
        self.reveal = true;
    }

    fn selection(&self, text: &Text, page: i32) -> Option<TextSpan> {
        if self.anchor == self.head {
            return None;
        }
        let start = self.head.min(self.anchor);
        let end = self.head.max(self.anchor) - 1;
        Some(TextSpan::single(
            page,
            Selection {
                anchor: *text.glyphs.get(start)?,
                end: *text.glyphs.get(end)?,
            },
        ))
    }
}

impl Keyboard {
    // F7 entry and page changes create a fresh caret. Follow each once,
    // leaving manual thumbnail scrolling alone as passages or text arrive.
    pub(in crate::app) fn take_thumbnail_reveal(&mut self) -> bool {
        self.caret
            .as_mut()
            .is_some_and(|caret| std::mem::take(&mut caret.reveal_thumbnail))
    }
}

impl Reader {
    pub(super) fn switch_reading_unit(&mut self) {
        if self.keyboard.caret.is_none() {
            self.toggle_caret();
        }
        if let Some(caret) = &mut self.keyboard.caret {
            caret.by_character = !caret.by_character;
            caret.arrival = None;
            caret.passage = None;
            caret.reveal = true;
            self.keyboard.wanted = Some(Target::Page);
            self.status = if caret.by_character {
                "逐字移動 · Shift 選字 · Shift+F7 逐段 · Esc 離開"
            } else {
                "方向鍵逐段跨頁 · Shift+F7 逐字 · Esc 離開"
            }
            .into();
        }
    }

    pub(super) fn toggle_caret(&mut self) {
        if self.keyboard.caret.take().is_some() {
            self.keyboard.wanted = Some(Target::Page);
            self.status = "已關閉鍵盤閱讀".into();
            return;
        }
        self.keyboard.wanted = Some(Target::Page);
        if !self.access().copy {
            self.status = "此文件不允許複製文字，可按 Ctrl+Shift+R 進入單欄閱讀".into();
            return;
        }
        self.selection = None;
        self.set_tool(PageTool::Select);
        self.keyboard.caret = Some(Caret::default());
        self.status = "方向鍵逐段跨頁 · Shift+F7 逐字 · Esc 離開".into();
    }

    pub(super) fn caret_keys(&mut self, ctx: &Context, current: Option<Target>) -> bool {
        if self.keyboard.caret.is_some() && take(ctx, Key::Escape, false, false) {
            self.toggle_caret();
            self.selection = None;
            return true;
        }
        if current != Some(Target::Page) || self.reading.single_column() {
            return false;
        }
        if take(ctx, Key::Enter, false, false) {
            self.toggle_caret();
            return true;
        }
        let Some(caret) = &mut self.keyboard.caret else {
            for (key, delta) in [
                (Key::ArrowLeft, vec2(-48., 0.)),
                (Key::ArrowRight, vec2(48., 0.)),
                (Key::ArrowUp, vec2(0., -48.)),
                (Key::ArrowDown, vec2(0., 48.)),
            ] {
                if take(ctx, key, false, false) {
                    self.restored_scroll = Some((self.scroll_offset + delta).max(Vec2::ZERO));
                    return true;
                }
            }
            return false;
        };
        if !caret.by_character {
            for (key, delta) in [(Key::PageDown, 1), (Key::PageUp, -1)] {
                if take(ctx, key, false, false) {
                    self.turn_passage(delta, passages::Edge::First);
                    return true;
                }
            }
        }
        let moves: Vec<_> = ctx.input_mut(|i| {
            let mut moves = Vec::new();
            i.events.retain(|e| {
                if let Event::Key {
                    pressed: true,
                    key,
                    modifiers: m,
                    ..
                } = e
                    && !m.alt
                {
                    let command = m.command || m.ctrl;
                    if matches!(
                        key,
                        Key::ArrowUp
                            | Key::ArrowDown
                            | Key::ArrowLeft
                            | Key::ArrowRight
                            | Key::Home
                            | Key::End
                    ) || (*key == Key::A && command && !m.shift)
                    {
                        moves.push((*key, command, m.shift));
                        return false;
                    }
                }
                true
            });
            moves
        });
        if moves.is_empty() {
            return false;
        }
        ctx.memory_mut(|m| m.move_focus(FocusDirection::None));
        // Incoming pages may still be queued behind an earlier render.
        // Never count repeated key-down events as turns through unloaded pages.
        let Some(layer) = self.page_text.get(&self.page) else {
            return true;
        };
        let text = layer.as_ref().map(Text::from);
        for (key, command, shift) in moves {
            let paragraph = !caret.by_character
                && !shift
                && !command
                && caret.anchor == caret.head
                && matches!(
                    key,
                    Key::ArrowLeft | Key::ArrowRight | Key::ArrowDown | Key::ArrowUp
                );
            if paragraph {
                let forward = matches!(key, Key::ArrowRight | Key::ArrowDown);
                if let (Some(text), Some(layer)) = (&text, layer)
                    && caret.read(text, layer, forward)
                {
                    continue;
                }
                if forward {
                    self.turn_passage(1, passages::Edge::First);
                } else {
                    self.turn_passage(-1, passages::Edge::Last);
                }
                // Announce the landing once, even with key repeat.
                return true;
            }
            if let Some(text) = &text {
                if caret.passage.is_some() {
                    self.keyboard.wanted = Some(Target::Page);
                }
                caret.move_to(text, key, command, shift);
            }
        }
        self.selection = text
            .as_ref()
            .and_then(|text| caret.selection(text, self.page));
        true
    }

    fn turn_passage(&mut self, delta: i32, edge: passages::Edge) {
        let target = self.page + delta;
        if (0..self.count()).contains(&target) {
            self.navigate(target);
            if let Some(caret) = &mut self.keyboard.caret {
                caret.arrival = Some(edge);
            }
        }
    }

    fn empty_reading_page(&mut self, ui: &Ui, id: Id) {
        if let Some(caret) = &mut self.keyboard.caret {
            let show = caret.reveal || caret.arrival.is_some();
            caret.arrival = None;
            caret.reveal = false;
            if caret.by_character {
                self.keyboard.caret = None;
            }
            if show {
                self.report_no_text();
            }
        }
        ui.ctx().accesskit_node_builder(id, |node| {
            node.set_description("本頁沒有可讀取的文字");
        });
    }

    pub(in crate::app) fn keyboard_page(
        &mut self,
        ui: &Ui,
        response: &Response,
        page: i32,
        rect: Rect,
    ) {
        if self.redactions.is_some() {
            return;
        }
        let active = page == self.page;
        let accessible = ui
            .ctx()
            .accesskit_node_builder(response.id, |node| {
                node.set_role(accesskit::Role::Document);
                node.set_read_only();
                node.set_label(format!("PDF 第 {} 頁，共 {} 頁", page + 1, self.count()));
                node.set_description(
                    "F7 方向鍵逐段跨頁閱讀 · Shift+F7 逐字移動 · Ctrl+Shift+R 單欄閱讀",
                );
            })
            .is_some();
        if !active {
            return;
        }
        let reading = !self.editing && !self.busy && self.tool == PageTool::Select;
        let allow_selection = reading && self.access().copy;
        if response.is_pointer_button_down_on() || !allow_selection {
            self.keyboard.caret = None;
        }
        self.keyboard.track(response, Target::Page);
        let focused = ui.memory(|m| m.has_focus(response.id));
        if focused {
            let focus = rect.intersect(ui.clip_rect()).shrink(2.);
            if focus.is_positive() {
                ui.painter().rect_stroke(
                    focus,
                    0.,
                    Stroke::new(2_f32, Palette::current(ui.ctx()).accent),
                    StrokeKind::Inside,
                );
            }
        }
        let Some(layer) = self.page_text.get(&page) else {
            return;
        };
        let Some(layer) = layer.as_ref() else {
            self.empty_reading_page(ui, response.id);
            return;
        };
        if accessible || self.keyboard.caret.is_some() {
            let text = Text::from(layer);
            if text.body.trim().is_empty() {
                if reading && let Some(link) = page_links(ui, response.id, rect, layer) {
                    self.pending_link = Some(link);
                }
                self.empty_reading_page(ui, response.id);
                return;
            }
            if accessible && allow_selection {
                ui.ctx().accesskit_node_builder(response.id, |node| {
                    node.add_action(accesskit::Action::SetTextSelection);
                });
                if let Some(request) = text.requested_caret(ui, response.id) {
                    self.selection = request.selection(&text, page);
                    self.keyboard.caret = Some(request);
                    response.request_focus();
                    self.keyboard.track(response, Target::Page);
                    ui.ctx().request_repaint();
                }
            }
            self.keyboard
                .show_passage(ui, response.id, page, rect, &text, layer);
            let caret = self
                .keyboard
                .caret
                .as_mut()
                .filter(|_| ui.memory(|m| m.has_focus(response.id)));
            if accessible {
                text.accessible(ui, response.id, rect, layer, caret.as_deref());
            }
            if let Some(caret) = caret
                && let Some(cursor) = text.position(layer, caret.head, rect)
            {
                if std::mem::take(&mut caret.reveal) {
                    ui.scroll_to_rect(cursor.expand(18.), None);
                }
                ui.painter()
                    .rect_filled(cursor.expand(1.), 0., Color32::WHITE);
                ui.painter().rect_filled(cursor, 0., Color32::BLACK);
            }
        }
        if reading && let Some(link) = page_links(ui, response.id, rect, layer) {
            self.pending_link = Some(link);
        }
    }
}

fn page_links(ui: &Ui, page: Id, rect: Rect, layer: &PageText) -> Option<LinkTarget> {
    for (n, link) in layer.links.iter().enumerate() {
        if matches!(link.target, LinkTarget::Unsupported) {
            continue;
        }
        let bounds = annotation_pixels(rect, link.bounds);
        let id = page.with(("page-link", n));
        let focus = ui.interact(bounds, id, Sense::focusable_noninteractive());
        ui.ctx().accesskit_node_builder(id, |node| {
            node.set_role(accesskit::Role::Link);
            node.set_label(match &link.target {
                LinkTarget::Page { page, .. } => format!("前往第 {} 頁", page + 1),
                LinkTarget::Web(url) => {
                    format!("檢視連結 · {}", url.origin().ascii_serialization())
                }
                LinkTarget::Unsupported => unreachable!(),
            });
            node.add_action(accesskit::Action::Click);
        });
        if focus.gained_focus() {
            focus.scroll_to_me(None)
        }
        let focused = ui.memory(|m| m.has_focus(id));
        if focused {
            ui.painter().rect_stroke(
                bounds.expand(1.),
                2.,
                Stroke::new(2_f32, Palette::current(ui.ctx()).accent),
                StrokeKind::Outside,
            );
        }
        if (focused
            && (take(ui.ctx(), Key::Enter, false, false)
                || take(ui.ctx(), Key::Space, false, false)))
            || ui.input(|i| i.has_accesskit_action_request(id, accesskit::Action::Click))
        {
            return Some(link.target.clone());
        }
    }
    None
}

impl Text {
    fn accessible(&self, ui: &Ui, id: Id, page: Rect, layer: &PageText, caret: Option<&Caret>) {
        // Let egui create the native text runs and selection, then align each
        // run to the actual PDF glyph boxes instead of the UI font metrics.
        let galley = ui.painter().layout_no_wrap(
            self.body.clone(),
            FontId::proportional(14.),
            Color32::WHITE,
        );
        let range = caret.map(|c| CCursorRange {
            primary: CCursor::new(c.head),
            secondary: CCursor::new(c.anchor),
            ..Default::default()
        });
        egui::text_selection::accesskit_text::update_accesskit_for_text_widget(
            ui.ctx(),
            id,
            range,
            accesskit::Role::Document,
            emath::TSTransform::from_translation(page.min.to_vec2()),
            &galley,
        );
        for (row_index, row) in galley.rows.iter().enumerate() {
            let Some(&start) = self.lines.get(row_index) else {
                break;
            };
            let end = self.line_end(row_index);
            let glyphs = &self.glyphs[start..end];
            let bounds = |&i: &usize| layer.glyphs[i].bounds.map(|b| annotation_pixels(page, b));
            let Some(area) = glyphs.iter().filter_map(bounds).reduce(Rect::union) else {
                continue;
            };
            ui.ctx().accesskit_node_builder(id.with(row_index), |node| {
                // AccessKit stores each word length as one byte. Long runs
                // without spaces (notably CJK) must still cover the full row.
                let chars = glyphs.len() + usize::from(row.ends_with_newline);
                if chars > usize::from(u8::MAX) {
                    let mut lengths = Vec::new();
                    let mut remaining = chars;
                    while remaining > 0 {
                        let chunk = remaining.min(usize::from(u8::MAX));
                        lengths.push(chunk as u8);
                        remaining -= chunk;
                    }
                    node.set_word_lengths(lengths);
                }
                node.set_bounds(accesskit::Rect {
                    x0: area.left() as f64,
                    y0: area.top() as f64,
                    x1: area.right() as f64,
                    y1: area.bottom() as f64,
                });
                if glyphs.len() != row.glyphs.len() {
                    return;
                }
                let mut positions = Vec::with_capacity(glyphs.len() + 1);
                let mut widths = Vec::with_capacity(glyphs.len() + 1);
                let mut previous = 0.;
                for glyph in glyphs {
                    let (start, width) = bounds(glyph)
                        .map_or((previous, 0.), |r| (r.left() - area.left(), r.width()));
                    positions.push(start);
                    widths.push(width);
                    previous = start + width;
                }
                if row.ends_with_newline {
                    positions.push(previous);
                    widths.push(0.);
                }
                node.set_character_positions(positions);
                node.set_character_widths(widths);
            });
        }
    }
}
