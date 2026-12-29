use std::ops::Range;

use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};

const MARGIN: f32 = 20.0;

pub struct PageStrip {
    pages: Vec<Rect>,
    viewport: Vec2,
    zoom: f32,
    pub fit_width: bool,
    pub fitting: f32,
    pub size: Vec2,
}

impl PageStrip {
    pub fn new(sizes: &[Vec2], viewport: Vec2, zoom: f32) -> Self {
        Self::for_view(sizes, viewport, zoom, false)
    }

    pub fn for_view(sizes: &[Vec2], viewport: Vec2, zoom: f32, fit_width: bool) -> Self {
        let largest = sizes.iter().copied().fold(Vec2::splat(1.0), Vec2::max);
        let available = (viewport - Vec2::splat(2.0 * MARGIN)).max(Vec2::splat(80.0));
        let fitting = (available.x / largest.x).min(available.y / largest.y);
        let scale = fitting * zoom;
        let width = if fit_width {
            viewport.x
        } else {
            (largest.x * scale + 2.0 * MARGIN).max(viewport.x)
        };
        let mut y = MARGIN;
        let pages = sizes
            .iter()
            .map(|size| {
                let size = *size
                    * if fit_width {
                        available.x / size.x.max(1.)
                    } else {
                        scale
                    };
                let page = Rect::from_min_size(pos2((width - size.x) / 2.0, y), size);
                y = page.bottom() + MARGIN;
                page
            })
            .collect();
        Self {
            pages,
            viewport,
            zoom,
            fitting,
            fit_width,
            size: vec2(width, y),
        }
    }

    // Reader drops the strip whenever the document or its page sizes change.
    pub fn matches(&self, count: usize, viewport: Vec2, zoom: f32) -> bool {
        self.pages.len() == count && self.viewport == viewport && self.zoom == zoom
    }

    pub fn page(&self, index: usize) -> Rect {
        self.pages[index]
    }

    pub fn page_at(&self, y: f32) -> usize {
        self.pages
            .partition_point(|page| page.bottom() + MARGIN / 2.0 < y)
            .min(self.pages.len().saturating_sub(1))
    }

    pub fn visible(&self, viewport: Rect) -> Range<usize> {
        let first = self
            .pages
            .partition_point(|page| page.bottom() < viewport.top());
        let end = self
            .pages
            .partition_point(|page| page.top() <= viewport.bottom());
        first..end
    }

    pub fn anchored_offset(&self, previous: &Self, offset: Vec2, anchor: Vec2) -> Vec2 {
        let location = Pos2::ZERO + offset + anchor;
        let index = previous.page_at(location.y);
        let old = previous.page(index);
        let page = self.page(index);
        let relative = (location - old.min) / old.size();
        (page.min.to_vec2() + relative * page.size() - anchor).max(Vec2::ZERO)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_sizes_keep_page_positions_and_zoom_anchor() {
        let sizes = [vec2(600.0, 800.0), vec2(900.0, 400.0), vec2(400.0, 400.0)];
        let viewport = vec2(900.0, 700.0);
        let before = PageStrip::new(&sizes, viewport, 1.0);
        let after = PageStrip::new(&sizes, viewport, 1.7);
        assert!(before.matches(3, viewport, 1.0));
        assert!(!before.matches(3, viewport, 1.7));
        assert!(!before.matches(3, viewport + vec2(1.0, 0.0), 1.0));
        assert!(!before.matches(2, viewport, 1.0));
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
