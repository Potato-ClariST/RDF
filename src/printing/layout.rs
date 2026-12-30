//! Logical sheet coordinates are PDF points measured from the top left.
//! Source rectangles use normalized coordinates in the rotated page view.
use crate::{job::Job, paper::Paper};
use anyhow::{Result, ensure};
use eframe::egui::{Pos2, Rect, Vec2, vec2};

pub(super) const MM: f32 = 72. / 25.4;
pub(super) const UNIT: Rect = Rect {
    min: Pos2::ZERO,
    max: Pos2::new(1., 1.),
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sides {
    Both,
    Fronts,
    Backs,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Single,
    Multiple {
        per_sheet: u8,
        vertical: bool,
        reverse: bool,
    },
    Booklet {
        right_binding: bool,
        sides: Sides,
        flip_long_edge: bool,
    },
    Poster {
        scale_percent: u16,
        overlap_mm: f32,
    },
    Region {
        page: i32,
        area: Rect,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub first: i32,
    pub last: i32,
    pub paper: Paper,
    pub margin_mm: f32,
    pub auto_rotate: bool,
    pub mode: Mode,
}

impl Settings {
    pub fn all(count: i32) -> Self {
        Self {
            first: 0,
            last: count.saturating_sub(1),
            paper: Paper::default(),
            margin_mm: 10.,
            auto_rotate: true,
            mode: Mode::Single,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Piece {
    pub page: i32,
    pub area: Rect,
    pub dest: Rect,
    pub turns: u8,
}

#[derive(Default)]
pub(super) struct Side {
    pub items: Vec<Piece>,
    pub pages: Vec<Option<i32>>,
    pub description: String,
}

pub(super) struct Plan {
    pub sheet: Vec2,
    pub content: Rect,
    pub count: usize,
    pub mode: Mode,
    first: i32,
    pages: usize,
    auto_rotate: bool,
    posters: Vec<Poster>,
}

struct Poster {
    until: usize,
    size: Vec2,
    columns: usize,
    rows: usize,
}

impl Plan {
    /// Keep the legacy PrintDlg behavior. The printer's usable area is the
    /// whole sheet for this path, with no extra margin or auto rotation.
    pub fn ordinary(first: i32, last: i32, sheet: Vec2) -> Self {
        let pages = (last - first + 1) as usize;
        Self {
            sheet,
            content: Rect::from_min_size(Pos2::ZERO, sheet),
            count: pages,
            mode: Mode::Single,
            first,
            pages,
            auto_rotate: false,
            posters: Vec::new(),
        }
    }

    pub fn new(
        mut options: Settings,
        total: i32,
        job: &Job,
        mut size: impl FnMut(i32) -> Result<Vec2>,
    ) -> Result<Self> {
        job.check()?;
        options.paper.validate()?;
        if matches!(options.mode, Mode::Booklet { .. }) {
            options.paper.set_landscape(true);
        }
        let sheet = vec2(options.paper.width_mm, options.paper.height_mm) * MM;
        let margin = options.margin_mm * MM;
        ensure!(
            margin >= 0. && margin * 2. + MM <= sheet.min_elem(),
            "請縮小留白範圍"
        );
        let (first, last) = if let Mode::Region { page, area } = options.mode {
            ensure!(
                area.is_finite() && area.is_positive() && UNIT.contains_rect(area),
                "請在頁面內框選列印範圍"
            );
            (page, page)
        } else {
            (options.first, options.last)
        };
        ensure!(
            first >= 0 && last >= first && last < total,
            "列印頁碼範圍無效"
        );
        let mut plan = Self::ordinary(first, last, sheet);
        plan.content = plan.content.shrink(margin);
        plan.mode = options.mode;
        plan.auto_rotate = options.auto_rotate;
        plan.count = match options.mode {
            Mode::Single | Mode::Region { .. } => plan.pages,
            Mode::Multiple { per_sheet, .. } => {
                ensure!(
                    matches!(per_sheet, 2 | 4 | 6 | 9 | 16),
                    "每張紙可放 2、4、6、9 或 16 頁"
                );
                plan.pages.div_ceil(usize::from(per_sheet))
            }
            Mode::Booklet { sides, .. } => {
                plan.pages.div_ceil(4) * if sides == Sides::Both { 2 } else { 1 }
            }
            Mode::Poster {
                scale_percent,
                overlap_mm,
            } => {
                ensure!(
                    (10..=1000).contains(&scale_percent),
                    "海報比例須介於 10% 和 1000%"
                );
                let tile = plan.content.size();
                let overlap = overlap_mm * MM;
                ensure!(
                    overlap >= 0. && overlap + MM <= tile.min_elem(),
                    "重疊範圍必須小於可列印區域"
                );
                let mut until = 0;
                for page in first..=last {
                    job.check()?;
                    let size = valid_size(size(page)? * (f32::from(scale_percent) / 100.))?;
                    let columns = tile_count(size.x, tile.x, overlap);
                    let rows = tile_count(size.y, tile.y, overlap);
                    let tiles = columns.saturating_mul(rows);
                    ensure!(
                        tiles <= 10_000 - until,
                        "海報超過 10,000 張，請縮小比例或減少頁數"
                    );
                    until += tiles;
                    plan.posters.push(Poster {
                        until,
                        size,
                        columns,
                        rows,
                    });
                }
                until
            }
        };
        Ok(plan)
    }

    /// Compute a single side on demand. A preview of a long document never
    /// has to load the page bodies or bitmaps for any other side.
    pub fn side(&self, index: usize, mut size: impl FnMut(i32) -> Result<Vec2>) -> Result<Side> {
        ensure!(index < self.count, "找不到列印頁面");
        let mut side = Side::default();
        match self.mode {
            Mode::Single | Mode::Region { .. } => {
                let page = self.first + index as i32;
                let area = match self.mode {
                    Mode::Region { area, .. } => area,
                    _ => UNIT,
                };
                side.pages.push(Some(page));
                side.items.push(fit(
                    page,
                    size(page)?,
                    area,
                    self.content,
                    self.auto_rotate,
                )?);
                side.description = format!("第 {} 頁", page + 1);
            }
            Mode::Multiple {
                per_sheet,
                vertical,
                reverse,
            } => {
                let mut grid = match per_sheet {
                    2 => (1, 2),
                    4 => (2, 2),
                    6 => (2, 3),
                    9 => (3, 3),
                    16 => (4, 4),
                    _ => unreachable!(),
                };
                if self.sheet.x > self.sheet.y {
                    grid = (grid.1, grid.0);
                }
                let (columns, rows) = grid;
                let cell = self.content.size() / vec2(columns as f32, rows as f32);
                let inset = MM.min(cell.min_elem() / 8.);
                for row in 0..rows {
                    for col in 0..columns {
                        let x = if reverse { columns - col - 1 } else { col };
                        let slot = if vertical {
                            x * rows + row
                        } else {
                            row * columns + x
                        };
                        let number = index * usize::from(per_sheet) + slot;
                        let page = (number < self.pages).then(|| self.first + number as i32);
                        side.pages.push(page);
                        if let Some(page) = page {
                            let top = self.content.min + vec2(col as f32, row as f32) * cell;
                            let rect = Rect::from_min_size(top, cell).shrink(inset);
                            side.items
                                .push(fit(page, size(page)?, UNIT, rect, self.auto_rotate)?);
                        }
                    }
                }
                let first = self.first as usize + index * usize::from(per_sheet) + 1;
                side.description = format!("第 {first}–{} 頁", first + side.items.len() - 1);
            }
            Mode::Booklet {
                right_binding,
                sides,
                flip_long_edge,
            } => {
                let (sheet, back) = match sides {
                    Sides::Both => (index / 2, index % 2 == 1),
                    Sides::Fronts => (index, false),
                    Sides::Backs => (index, true),
                };
                let padded = self.pages.next_multiple_of(4);
                let near = 2 * sheet + usize::from(back);
                let mut pair = [padded - 1 - near, near];
                let flipped = back && flip_long_edge;
                if right_binding ^ back ^ flipped {
                    pair.swap(0, 1);
                }
                let cell = self.content.size() * vec2(0.5, 1.);
                for (column, n) in pair.into_iter().enumerate() {
                    let page = (n < self.pages).then(|| self.first + n as i32);
                    side.pages.push(page);
                    if let Some(page) = page {
                        let at = self.content.min + vec2(cell.x * column as f32, 0.);
                        let rect = Rect::from_min_size(at, cell);
                        let mut piece = fit(page, size(page)?, UNIT, rect, self.auto_rotate)?;
                        if flipped {
                            piece.turns += 2;
                        }
                        side.items.push(piece);
                    }
                }
                let label = if back { "背面" } else { "正面" };
                let title = |page: Option<i32>| {
                    page.map_or_else(|| "留白".to_string(), |n| (n + 1).to_string())
                };
                side.description = format!(
                    "第 {} 張 · {label} · {} ｜ {}",
                    sheet + 1,
                    title(side.pages[0]),
                    title(side.pages[1])
                );
            }
            Mode::Poster { overlap_mm, .. } => {
                let n = self.posters.partition_point(|p| p.until <= index);
                let poster = &self.posters[n];
                let which = index - (poster.until - poster.columns * poster.rows);
                let (column, row) = (which % poster.columns, which / poster.columns);
                let tile = self.content.size();
                let start = vec2(column as f32, row as f32) * (tile - Vec2::splat(overlap_mm * MM));
                let end = (start + tile).min(poster.size);
                let area = Rect::from_min_max(
                    (start / poster.size).to_pos2(),
                    (end / poster.size).to_pos2(),
                );
                let top = self.content.min + (tile - poster.size).max(Vec2::ZERO) * 0.5;
                let page = self.first + n as i32;
                side.pages.push(Some(page));
                side.items.push(Piece {
                    page,
                    area,
                    dest: Rect::from_min_size(top, end - start),
                    turns: 0,
                });
                side.description = format!(
                    "第 {} 頁 · 第 {} / {} 列 · 第 {} / {} 欄",
                    page + 1,
                    row + 1,
                    poster.rows,
                    column + 1,
                    poster.columns
                );
            }
        }
        Ok(side)
    }
}

fn tile_count(length: f32, available: f32, overlap: f32) -> usize {
    // Ignore only float round-off at an exact fit (not an extra paper tile).
    let residual = (length - available - 4. * f32::EPSILON * length).max(0.);
    ((residual / (available - overlap)).ceil() as usize).saturating_add(1)
}

fn valid_size(size: Vec2) -> Result<Vec2> {
    ensure!(size.is_finite() && size.min_elem() > 0., "無法讀取頁面尺寸");
    Ok(size)
}

fn fit(page: i32, size: Vec2, area: Rect, cell: Rect, auto_rotate: bool) -> Result<Piece> {
    let source = valid_size(valid_size(size)? * area.size())?;
    let scale = |s: Vec2| (cell.size() / s).min_elem();
    let turned = vec2(source.y, source.x);
    let rotate = auto_rotate && scale(turned) > scale(source);
    let actual = if rotate { turned } else { source };
    let dest = Rect::from_center_size(cell.center(), actual * scale(actual)).intersect(cell);
    ensure!(dest.is_finite() && dest.is_positive(), "列印內容太小");
    Ok(Piece {
        page,
        area,
        dest,
        turns: u8::from(rotate),
    })
}

#[cfg(test)]
mod tests;
