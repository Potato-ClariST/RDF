use std::ops::Range;

use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};

pub const POINT_SCALE: f32 = 96. / 72.;

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Fit {
    #[default]
    Page,
    Width,
    // Positions saved through alpha.15 used a factor relative to Fit Page.
    Manual,
    Percent,
}

const MARGIN: f32 = 20.0;
const GUTTER: f32 = 12.;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facing {
    pub enabled: bool,
    pub cover: bool,
}

impl Facing {
    /// Page indices always refer to the original document. An independent
    /// cover and an unpaired final sheet never introduce a blank page.
    pub fn row(self, page: usize, count: usize) -> Range<usize> {
        let first_pair = usize::from(self.cover);
        if !self.enabled || page < first_pair {
            return page..(page + 1).min(count);
        }
        let first = page - (page - first_pair) % 2;
        first..(first + 2).min(count)
    }

    pub fn layout(self, continuous: bool, page: usize, count: usize) -> PageLayout {
        PageLayout {
            facing: self,
            pages: if continuous {
                0..count
            } else {
                self.row(page, count)
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageLayout {
    facing: Facing,
    pages: Range<usize>,
}

impl PageLayout {
    fn rows(&self) -> impl Iterator<Item = Range<usize>> {
        let mut next = self.pages.start;
        std::iter::from_fn(move || {
            if next >= self.pages.end {
                return None;
            }
            let row = self.facing.row(next, self.pages.end);
            next = row.end;
            Some(row)
        })
    }
}

pub struct PageStrip {
    layout: PageLayout,
    pages: Vec<Rect>,
    viewport: Vec2,
    zoom: f32,
    fit: Fit,
    pub size: Vec2,
}

impl PageStrip {
    #[cfg(test)]
    pub fn new(sizes: &[Vec2], viewport: Vec2, zoom: f32) -> Self {
        let layout = Facing::default().layout(true, 0, sizes.len());
        Self::for_view(sizes, viewport, Fit::Manual, zoom, layout)
    }

    pub fn for_view(
        sizes: &[Vec2],
        viewport: Vec2,
        fit: Fit,
        zoom: f32,
        layout: PageLayout,
    ) -> Self {
        let available = (viewport - Vec2::splat(2.0 * MARGIN)).max(Vec2::splat(80.0));
        let mut single = 0.0_f32;
        let mut paired = 0.0_f32;
        let mut height = 1.0_f32;
        for row in layout.rows() {
            let first = sizes[row.start];
            height = height.max(first.y);
            if row.len() == 2 {
                let second = sizes[row.start + 1];
                paired = paired.max(first.x + second.x);
                height = height.max(second.y);
            } else {
                single = single.max(first.x);
            }
        }
        let fitting = (available.x / single.max(1.))
            .min(if paired > 0. {
                (available.x - GUTTER) / paired
            } else {
                f32::INFINITY
            })
            .min(available.y / height);
        let scale = match fit {
            Fit::Page | Fit::Width => fitting,
            Fit::Manual => fitting * zoom,
            Fit::Percent => POINT_SCALE * zoom,
        };
        let width = if fit == Fit::Width {
            viewport.x
        } else {
            let widest = (single * scale).max(paired * scale + GUTTER);
            (widest + 2.0 * MARGIN).max(viewport.x)
        };
        let mut y = MARGIN;
        // A non-continuous spread only allocates rectangles for its own row.
        let mut pages = Vec::with_capacity(layout.pages.len());
        for row in layout.rows() {
            let gutter = if row.len() == 2 { GUTTER } else { 0. };
            let group = &sizes[row];
            let row_width: f32 = group.iter().map(|p| p.x).sum();
            let scale = if fit == Fit::Width {
                (available.x - gutter) / row_width.max(1.)
            } else {
                scale
            };
            let mut x = (width - row_width * scale - gutter) * 0.5;
            let mut bottom = y;
            for size in group {
                let page = Rect::from_min_size(pos2(x, y), *size * scale);
                x = page.right() + gutter;
                bottom = bottom.max(page.bottom());
                pages.push(page);
            }
            y = bottom + MARGIN;
        }
        Self {
            layout,
            pages,
            viewport,
            zoom,
            fit,
            size: vec2(width, y),
        }
    }

    // Reader drops the strip whenever the document or its page sizes change.
    pub fn matches(&self, layout: &PageLayout, viewport: Vec2, fit: Fit, zoom: f32) -> bool {
        self.layout == *layout && self.viewport == viewport && self.fit == fit && self.zoom == zoom
    }

    pub fn page(&self, index: usize) -> Rect {
        self.pages[index - self.layout.pages.start]
    }

    // Page tops are monotonic, unlike the bottoms of mixed-size pairs.
    fn row_above(&self, y: f32) -> Range<usize> {
        let last = self
            .pages
            .partition_point(|p| p.top() <= y)
            .saturating_sub(1);
        self.layout
            .facing
            .row(last + self.layout.pages.start, self.layout.pages.end)
    }

    fn bottom(&self, row: &Range<usize>) -> f32 {
        self.page(row.start)
            .bottom()
            .max(self.page(row.end - 1).bottom())
    }

    pub fn page_at(&self, y: f32) -> usize {
        let row = self.row_above(y);
        if row.end < self.layout.pages.end && self.bottom(&row) + MARGIN * 0.5 < y {
            row.end
        } else {
            row.start
        }
    }

    pub fn hit(&self, point: Pos2) -> usize {
        let first = self.page_at(point.y);
        let row = self.layout.facing.row(first, self.layout.pages.end);
        if row.len() == 2 && point.x > self.page(first).right() + GUTTER * 0.5 {
            first + 1
        } else {
            first
        }
    }

    /// Keep a clicked right-hand page active while its row stays in view.
    pub fn reading_page(&self, viewport: Rect, current: usize) -> usize {
        let first = self.page_at(viewport.top() + viewport.height() * 0.25);
        let row = self.layout.facing.row(first, self.layout.pages.end);
        if row.contains(&current) && self.page(current).intersects(viewport) {
            current
        } else if row.len() == 2 && !self.page(first).intersects(viewport) {
            first + 1
        } else {
            first
        }
    }

    pub fn visible(&self, viewport: Rect) -> Range<usize> {
        if self.pages.is_empty() {
            return self.layout.pages.clone();
        }
        let row = self.row_above(viewport.top());
        let first = if self.bottom(&row) < viewport.top() {
            row.end
        } else {
            row.start
        };
        let end = self
            .pages
            .partition_point(|page| page.top() <= viewport.bottom())
            + self.layout.pages.start;
        first..end
    }

    pub fn anchored_offset(&self, previous: &Self, offset: Vec2, anchor: Vec2) -> Vec2 {
        let location = Pos2::ZERO + offset + anchor;
        let index = previous.hit(location);
        let old = previous.page(index);
        let page = self.page(index);
        let relative = (location - old.min) / old.size();
        (page.min.to_vec2() + relative * page.size() - anchor).max(Vec2::ZERO)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spreads(cover: bool) -> Facing {
        Facing {
            enabled: true,
            cover,
        }
    }

    #[test]
    fn spreads_cover_each_sheet_once_without_padding() {
        for n in 0..=18 {
            for enabled in [false, true] {
                for cover in [false, true] {
                    let mode = Facing { enabled, cover };
                    let rows: Vec<_> = mode.layout(true, 0, n).rows().collect();
                    assert!(rows.iter().cloned().flatten().eq(0..n));
                    for row in rows {
                        let standalone =
                            !enabled || (row.start == 0 && cover) || row.start + 1 == n;
                        assert_eq!(row.len(), if standalone { 1 } else { 2 });
                        for i in row.clone() {
                            assert_eq!(mode.row(i, n), row);
                            assert_eq!(mode.layout(false, i, n).pages, row);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn spreads_with_a_short_right_page_keep_both_columns_and_correct_row_boundaries() {
        let sizes = [
            vec2(450., 810.),
            vec2(600., 200.),
            vec2(910., 290.),
            vec2(390., 880.),
            vec2(720., 970.),
        ];
        let viewport = vec2(1080., 720.);
        let layout = spreads(false).layout(true, 1, sizes.len());
        for fit in [Fit::Page, Fit::Width, Fit::Percent, Fit::Manual] {
            let strip = PageStrip::for_view(&sizes, viewport, fit, 1.25, layout.clone());
            assert!(strip.matches(&layout, viewport, fit, 1.25));
            for other in [
                spreads(true).layout(true, 1, sizes.len()),
                spreads(false).layout(false, 1, sizes.len()),
                Facing::default().layout(true, 1, sizes.len()),
            ] {
                assert!(!strip.matches(&other, viewport, fit, 1.25));
            }
            for i in [0, 2] {
                let first = strip.page(i);
                let next = strip.page(i + 1);
                assert_eq!(first.top(), next.top());
                assert!((first.right() + GUTTER - next.left()).abs() < 0.01);
                assert!((first.width() / sizes[i].x - next.width() / sizes[i + 1].x).abs() < 0.001);
                assert_eq!(strip.hit(first.center()), i);
                assert_eq!(strip.hit(next.center()), i + 1);
                assert_eq!(strip.reading_page(next.shrink(1.), i), i + 1);
                assert_eq!(strip.reading_page(first.union(next), i + 1), i + 1);
                assert_eq!(strip.reading_page(first.shrink(1.), i + 1), i);
                let bottom = first.bottom().max(next.bottom());
                assert!((strip.page(i + 2).top() - bottom - MARGIN).abs() < 0.001);
                let slice = |y| Rect::from_min_size(pos2(0., y), vec2(strip.size.x, 1.));
                assert_eq!(strip.visible(slice(bottom - 2.)), i..i + 2);
                assert_eq!(strip.visible(slice(bottom + 4.)), i + 2..i + 2);
                assert_eq!(strip.page_at(bottom + 2.), i);
                assert_eq!(strip.page_at(bottom + MARGIN - 2.), i + 2);
                if fit == Fit::Width {
                    assert!((first.left() - MARGIN).abs() < 0.01);
                    assert!((next.right() + MARGIN - viewport.x).abs() < 0.01);
                }
            }
            assert!((strip.page(4).center().x - strip.size.x * 0.5).abs() < 0.01);
            assert_eq!(strip.visible(strip.page(4).shrink(1.)), 4..5);
        }
    }

    #[test]
    fn spreads_jump_by_global_page_number_and_only_allocate_the_current_row() {
        let sizes = vec![vec2(600., 800.); 10_000];
        let viewport = vec2(630., 410.);
        for cover in [true, false] {
            let mode = spreads(cover);
            for i in [0, 1, 2, 4_527, 9_998, 9_999] {
                let row = mode.row(i, sizes.len());
                let layout = mode.layout(false, i, sizes.len());
                let strip = PageStrip::for_view(&sizes, viewport, Fit::Page, 1., layout);
                assert_eq!(strip.pages.capacity(), row.len());
                assert_eq!(
                    strip.visible(Rect::from_min_size(Pos2::ZERO, viewport)),
                    row
                );
                assert_eq!(strip.hit(strip.page(i).center()), i);
                assert!(strip.size.x <= viewport.x + 0.01 && strip.size.y <= viewport.y + 0.01);
                assert!(strip.matches(
                    &mode.layout(false, row.start, sizes.len()),
                    viewport,
                    Fit::Page,
                    1.
                ));
                if row.end < sizes.len() {
                    assert!(!strip.matches(
                        &mode.layout(false, row.end, sizes.len()),
                        viewport,
                        Fit::Page,
                        1.
                    ));
                }
            }
        }
    }

    #[test]
    fn spreads_zoom_anchors_to_the_pointer_on_either_mixed_size_sheet() {
        let sizes = [vec2(760., 880.), vec2(615., 760.), vec2(920., 440.)];
        let viewport = vec2(1100., 770.);
        for continuous in [true, false] {
            let layout = spreads(true).layout(continuous, 1, 3);
            let before = PageStrip::for_view(&sizes, viewport, Fit::Width, 1., layout.clone());
            let after = PageStrip::for_view(&sizes, viewport, Fit::Percent, 2., layout);
            for i in [1, 2] {
                let relative = vec2(0.38, 0.57);
                let pointer = before.page(i).lerp_inside(relative);
                let offset = vec2(0., before.page(i).top() - MARGIN);
                let anchor = pointer.to_vec2() - offset;
                let adjusted = after.anchored_offset(&before, offset, anchor);
                let target = after.page(i).lerp_inside(relative);
                assert!((adjusted + anchor - target.to_vec2()).length() < 0.01);
            }
        }
    }

    #[test]
    fn mixed_sizes_keep_page_positions_and_zoom_anchor() {
        let sizes = [vec2(600.0, 800.0), vec2(900.0, 400.0), vec2(400.0, 400.0)];
        let viewport = vec2(900.0, 700.0);
        let before = PageStrip::new(&sizes, viewport, 1.0);
        let after = PageStrip::new(&sizes, viewport, 1.7);
        let layout = Facing::default().layout(true, 0, 3);
        assert!(before.matches(&layout, viewport, Fit::Manual, 1.0));
        assert!(!before.matches(&layout, viewport, Fit::Percent, 1.0));
        assert!(!before.matches(&layout, viewport, Fit::Manual, 1.7));
        assert!(!before.matches(&layout, viewport + vec2(1.0, 0.0), Fit::Manual, 1.0));
        assert!(!before.matches(
            &Facing::default().layout(true, 0, 2),
            viewport,
            Fit::Manual,
            1.0
        ));
        let page = before.page(1);
        assert_eq!(page.width() / page.height(), 2.25);
        assert_eq!(before.visible(page.shrink(4.0)), 1..2);
        let anchor = vec2(410.0, 130.0);
        let location = page.min + vec2(0.65, 0.4) * page.size();
        let offset = location.to_vec2() - anchor;
        let updated = after.anchored_offset(&before, offset, anchor);
        let new_page = after.page(1);
        let expected = new_page.min + vec2(0.65, 0.4) * new_page.size();
        assert!((updated + anchor - expected.to_vec2()).length() < 0.01);
    }
}
