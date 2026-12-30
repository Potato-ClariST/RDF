//! PDF text may contain hard breaks at the end of every printed line.
//! Use the existing character order, joining close, aligned continuations.
//! Keep character indexes independent from the whitespace spoken by Narrator.
use super::*;

pub(super) struct Passage {
    start: usize,
    end: usize,
    name: String,
}

impl Text {
    fn passages(&self, layer: &PageText) -> Vec<Passage> {
        let mut result: Vec<Passage> = Vec::new();
        let mut previous: Option<Rect> = None;
        for (row, line) in self.body.split('\n').enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                previous = None;
                continue;
            }
            let indent = line.chars().take_while(|c| c.is_whitespace()).count();
            let start = self.lines[row] + indent;
            let end = start + trimmed.chars().count();
            let bounds = self.glyphs[start..end]
                .iter()
                .filter_map(|&i| layer.glyphs[i].bounds)
                .map(|rect| {
                    Rect::from_min_max(
                        (rect.min.to_vec2() * layer.size).to_pos2(),
                        (rect.max.to_vec2() * layer.size).to_pos2(),
                    )
                })
                .reduce(Rect::union);
            if let Some(last) = result.last_mut()
                && let Some((before, after)) = previous.zip(bounds)
                && continues(last, before, trimmed, after)
            {
                if !last.name.ends_with(cjk) || !trimmed.starts_with(cjk) {
                    last.name.push(' ');
                }
                last.name.push_str(trimmed);
                last.end = end;
            } else {
                result.push(Passage {
                    start,
                    end,
                    name: trimmed.to_owned(),
                });
            }
            previous = bounds;
        }
        result
    }
}

fn cjk(c: char) -> bool {
    matches!(c, '\u{2e80}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}' |
        '\u{ff00}'..='\u{ffef}' | '\u{20000}'..='\u{323af}')
}

fn continues(last: &Passage, a: Rect, next: &str, b: Rect) -> bool {
    let h = a.height().max(b.height());
    // Favour a boundary over merging titles, list items, captions or columns.
    if h <= 0.0
        || a.height().min(b.height()) < 0.68 * h
        || b.top() <= a.center().y
        || b.top() - a.bottom() > h * 0.85
        || (a.left() - b.left()).abs() > h * 1.6
        || last.end - last.start > 1400
        || last
            .name
            .ends_with(['.', '?', '!', '。', '？', '！', ':', '：'])
        || next.starts_with(['•', '▪', '–', '●', '◆', '-', '*'])
        || next.starts_with(|c: char| c.is_ascii_digit())
    {
        return false;
    }
    next.starts_with(char::is_lowercase)
        || (next.starts_with(cjk) && a.width() >= 6.0 * h)
        || a.width() >= 22.0 * h
}

#[derive(Clone, Copy)]
pub(super) enum Edge {
    First,
    Last,
}

impl Caret {
    /// Return false only at the edge so the caller can advance one PDF page.
    pub(super) fn read(&mut self, text: &Text, layer: &PageText, forward: bool) -> bool {
        let blocks = text.passages(layer);
        if blocks.is_empty() {
            return false;
        }
        let i = if let Some(edge) = self.arrival.take() {
            match edge {
                Edge::First => 0,
                Edge::Last => blocks.len() - 1,
            }
        } else if let Some(current) = &self.passage {
            let here = blocks.partition_point(|b| b.start < current.start);
            if forward {
                here + 1
            } else if here > 0 {
                here - 1
            } else {
                return false;
            }
        } else {
            blocks
                .partition_point(|b| b.end <= self.head)
                .min(blocks.len() - 1)
        };
        let Some(block) = blocks.into_iter().nth(i) else {
            return false;
        };
        self.anchor = block.start;
        self.head = block.start;
        self.passage = Some(block);
        self.reveal = true;
        true
    }
}

impl Keyboard {
    pub(super) fn show_passage(
        &mut self,
        ui: &Ui,
        page: Id,
        page_number: i32,
        rect: Rect,
        text: &Text,
        layer: &PageText,
    ) {
        let Some(caret) = &mut self.caret else { return };
        if caret.arrival.is_some() {
            if ui.memory(|m| m.has_focus(page)) {
                caret.read(text, layer, true);
            } else {
                // Focus moved elsewhere while the page was being loaded.
                caret.arrival = None;
            }
        }
        let Some(block) = &caret.passage else { return };
        let Some(glyphs) = text.glyphs.get(block.start..block.end) else {
            caret.passage = None;
            return;
        };
        let bounds = glyphs
            .iter()
            .filter_map(|&i| layer.glyphs[i].bounds)
            .map(|area| annotation_pixels(rect, area))
            .reduce(Rect::union)
            .unwrap_or(rect);
        // A fresh text element per passage makes UIA focus announce the whole
        // string. Never replace the document's selectable TextPattern range.
        let id = page.with(("reading-passage", page_number, block.start));
        let response = ui.interact(bounds, id, Sense::focusable_noninteractive());
        ui.ctx().accesskit_node_builder(id, |node| {
            node.set_role(accesskit::Role::Label);
            // AccessKit derives a static Text control's UIA name from its
            // value. A label by itself leaves Windows Narrator silent.
            node.set_value(block.name.as_str());
            node.add_action(accesskit::Action::Focus);
        });
        if std::mem::take(&mut caret.reveal) {
            response.request_focus();
            // Only scroll when the passage is outside the viewport. Centering
            // the first line could make the previous page active again.
            ui.scroll_to_rect_animation(
                bounds.expand(10.),
                None,
                egui::style::ScrollAnimation::none(),
            );
        }
        self.track(&response, Target::Page);
        if ui.memory(|m| m.has_focus(id)) {
            let accent = Palette::current(ui.ctx()).accent;
            ui.painter().rect_stroke(
                bounds.expand(3.),
                3.,
                Stroke::new(2_f32, accent),
                StrokeKind::Outside,
            );
        }
    }
}
