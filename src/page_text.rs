use std::ops::RangeInclusive;

use eframe::egui::{Pos2, Rect, Vec2};

pub(crate) mod search;

pub struct Glyph {
    pub text: char,
    pub bounds: Option<Rect>,
}

pub struct TextRun {
    pub layout: Option<crate::placed_text::paragraph::Line>,
    pub object: usize,
    pub text: String,
    pub bounds: Rect,
}

pub struct AnnotationMark {
    pub color: Option<crate::review::Rgb>,
    pub highlight: bool,
    pub index: usize,
    pub bounds: Rect,
    pub note: Option<String>,
    pub quads: Vec<Rect>,
    pub editable: bool,
    pub movable: bool,
    pub geometry: Option<AnnotationGeometry>,
}

pub enum AnnotationGeometry {
    Ink(Vec<Vec<Pos2>>),
    Rectangle,
    Ellipse,
}

impl AnnotationMark {
    pub fn hits_geometry(&self, point: Pos2, page_size: Vec2) -> bool {
        if let Some(AnnotationGeometry::Ink(strokes)) = &self.geometry
            && !strokes.is_empty()
        {
            let pointer = point.to_vec2() * page_size;
            return strokes.iter().any(|stroke| {
                let screen = |point: Pos2| point.to_vec2() * page_size;
                if let [dot] = stroke.as_slice() {
                    return (pointer - screen(*dot)).length_sq() <= 64.0;
                }
                stroke.windows(2).any(|points| {
                    let start = screen(points[0]);
                    let delta = screen(points[1]) - start;
                    let t = ((pointer - start).dot(delta) / delta.length_sq().max(0.001))
                        .clamp(0.0, 1.0);
                    (pointer - start - delta * t).length_sq() <= 64.0
                })
            });
        }
        self.contains(point)
    }

    fn contains(&self, point: Pos2) -> bool {
        if self.quads.is_empty() {
            self.bounds.contains(point)
        } else {
            self.quads.iter().any(|area| area.contains(point))
        }
    }
}

pub struct FormField {
    pub index: usize,
    pub required: bool,
    pub description: String,
    pub name: String,
    pub bounds: Rect,
    pub value: FormValue,
}

impl FormField {
    pub fn label(&self) -> String {
        let mut title = if self.name.is_empty() {
            "表單欄位".to_owned()
        } else {
            self.name.clone()
        };
        if !self.description.is_empty() && self.description != self.name {
            title.push_str(" · ");
            title.push_str(&self.description);
        }
        if self.required {
            title.push_str("（必填）");
        }
        title
    }
}

#[derive(PartialEq)]
pub enum FormValue {
    Text { value: String, multiline: bool },
    Checkbox(bool),
    Radio(bool),
    Choice(ChoiceField),
}

#[derive(Clone, Copy, PartialEq)]
pub enum ChoiceKind {
    Dropdown,
    EditableDropdown,
    List,
    MultiList,
}

#[derive(Clone, PartialEq)]
pub enum ChoiceSelection {
    Options(Vec<usize>),
    Custom(String),
}

#[derive(Clone, PartialEq)]
pub struct ChoiceField {
    pub kind: ChoiceKind,
    pub labels: Vec<String>,
    pub selection: ChoiceSelection,
}

pub enum TextHighlight {
    Straight(Rect),
    Tilted([Pos2; 4]),
}

/// Visible portion of a top-level image in displayed page coordinates.
/// Cropped and OCR-backed images can be copied without being movable.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picture {
    pub index: usize,
    pub bounds: Rect,
}

pub struct PageText {
    pub links: Vec<crate::pdf::links::Link>,
    pub pictures: Vec<Picture>,
    pub size: Vec2,
    pub glyphs: Vec<Glyph>,
    // Sorted by glyph index. Corners are the upper pair then the lower pair.
    pub tilted: Vec<(usize, [Pos2; 4])>,
    pub runs: Vec<TextRun>,
    pub objects: Vec<crate::page_objects::Item>,
    pub annotations: Vec<AnnotationMark>,
    pub fields: Vec<FormField>,
}

#[derive(Clone, Copy)]
pub struct Selection {
    pub anchor: usize,
    pub end: usize,
}

impl Selection {
    pub(crate) fn range(self) -> RangeInclusive<usize> {
        self.anchor.min(self.end)..=self.anchor.max(self.end)
    }
}

/// Endpoints use the same glyph order as search and PDF markup. Keeping just
/// two positions lets the page cache evict the middle of a long selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextSpan {
    pub anchor: (i32, usize),
    pub end: (i32, usize),
}

impl TextSpan {
    pub fn single(page: i32, selection: Selection) -> Self {
        Self {
            anchor: (page, selection.anchor),
            end: (page, selection.end),
        }
    }

    pub fn pages(self) -> RangeInclusive<i32> {
        self.anchor.0.min(self.end.0)..=self.anchor.0.max(self.end.0)
    }

    pub fn selected_text(self, page: i32, layer: &PageText) -> String {
        // A keyboard selection can start on a ligature or end on a combining
        // mark with no individual box. Only trim to drawable glyphs when the
        // selection has no explicit start or end on this page.
        if self.anchor.0 == page && self.end.0 == page {
            layer.copied_text(Selection {
                anchor: self.anchor.1,
                end: self.end.1,
            })
        } else {
            self.on_page(page, layer)
                .map(|range| layer.copied_text(range))
                .unwrap_or_default()
        }
    }

    pub fn on_page(self, page: i32, layer: &PageText) -> Option<Selection> {
        let (start, end) = (self.anchor.min(self.end), self.anchor.max(self.end));
        if !(start.0..=end.0).contains(&page) {
            return None;
        }
        let lo = if page == start.0 { start.1 } else { 0 };
        let hi = if page == end.0 { end.1 } else { usize::MAX };
        let slice = layer
            .glyphs
            .get(lo..=hi.min(layer.glyphs.len().checked_sub(1)?))?;
        let visible = |g: &Glyph| g.bounds.is_some();
        Some(Selection {
            anchor: lo + slice.iter().position(visible)?,
            end: lo + slice.iter().rposition(visible)?,
        })
    }
}

impl PageText {
    pub fn picture_at(&self, point: Pos2) -> Option<Picture> {
        self.pictures
            .iter()
            .rev()
            .find(|picture| picture.bounds.contains(point))
            .copied()
    }

    pub fn image_only(&self) -> bool {
        !self.pictures.is_empty()
            && !self
                .glyphs
                .iter()
                .any(|g| g.bounds.is_some() && !g.text.is_whitespace())
    }

    pub fn find(&self, term: &search::Term) -> Vec<Selection> {
        term.matches_in(self.glyphs.iter().map(|glyph| glyph.text))
    }

    #[cfg(test)]
    pub fn matches(&self, query: &str) -> Vec<Selection> {
        self.find(&search::SearchOptions::default().term(query))
    }

    pub fn nearest(&self, point: Pos2, display: Vec2, max_distance: f32) -> Option<usize> {
        self.glyphs
            .iter()
            .enumerate()
            .filter_map(|(index, glyph)| {
                let bounds = glyph.bounds?;
                let dx = (bounds.left() - point.x)
                    .max(point.x - bounds.right())
                    .max(0.0)
                    * display.x;
                let dy = (bounds.top() - point.y)
                    .max(point.y - bounds.bottom())
                    .max(0.0)
                    * display.y;
                if dx > max_distance || dy > max_distance {
                    return None;
                }
                let distance = dx * dx + dy * dy;
                (distance <= max_distance * max_distance).then_some((
                    index,
                    distance,
                    (bounds.center() - point).length_sq(),
                ))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)))
            .map(|(index, _, _)| index)
    }

    pub fn word(&self, index: usize) -> Selection {
        if !self.glyphs[index].text.is_alphanumeric() {
            return Selection {
                anchor: index,
                end: index,
            };
        }
        let anchor = self.glyphs[..index]
            .iter()
            .rposition(|glyph| !glyph.text.is_alphanumeric())
            .map_or(0, |previous| previous + 1);
        let end = self.glyphs[index..]
            .iter()
            .position(|glyph| !glyph.text.is_alphanumeric())
            .map_or(self.glyphs.len() - 1, |offset| index + offset - 1);
        Selection { anchor, end }
    }

    pub fn copied_text(&self, selection: Selection) -> String {
        self.glyphs
            .get(selection.range())
            .unwrap_or_default()
            .iter()
            .map(|glyph| glyph.text)
            .collect::<String>()
            .replace("\r\n", "\n")
            .replace('\r', "\n")
    }

    pub fn highlights(&self, selection: Selection) -> impl Iterator<Item = Rect> + '_ {
        self.glyphs
            .get(selection.range())
            .unwrap_or_default()
            .iter()
            .filter_map(|glyph| glyph.bounds)
    }

    // Adjacent axis-aligned letter boxes overlap on a slanted line. Draw
    // each contiguous span just once to avoid dark seams between letters.
    pub fn highlight_shapes(
        &self,
        selection: Selection,
    ) -> impl Iterator<Item = TextHighlight> + '_ {
        let range = selection.range();
        let mut next = *range.start();
        let end = *range.end();
        let mut tilted = self.tilted.partition_point(|&(i, _)| i < next);
        let nearby = |a: Pos2, b: Pos2| ((a - b) * self.size).length_sq() < 0.25;
        std::iter::from_fn(move || {
            while next <= end {
                let bounds = self.glyphs.get(next)?.bounds;
                let index = next;
                next += 1;
                if let Some(&(i, mut quad)) = self.tilted.get(tilted)
                    && i == index
                {
                    tilted += 1;
                    while let Some(&(i, other)) = self.tilted.get(tilted)
                        && i == next
                        && i <= end
                        && nearby(quad[1], other[0])
                        && nearby(quad[3], other[2])
                    {
                        quad[1] = other[1];
                        quad[3] = other[3];
                        tilted += 1;
                        next += 1;
                    }
                    return Some(TextHighlight::Tilted(quad));
                }
                if let Some(rect) = bounds {
                    return Some(TextHighlight::Straight(rect));
                }
            }
            None
        })
    }

    pub fn run_at(&self, point: Pos2) -> Option<&TextRun> {
        self.runs
            .iter()
            .filter(|run| run.bounds.contains(point))
            .min_by(|a, b| a.bounds.area().total_cmp(&b.bounds.area()))
    }

    pub fn annotation_at(&self, point: Pos2) -> Option<&AnnotationMark> {
        self.annotations
            .iter()
            .rev()
            .find(|annotation| annotation.contains(point))
    }
}
