use super::{ColorImage, Difference, Job, Rect, align::Profile};
use crate::pdf::{PdfDocument, characters, viewport_bounds};
use anyhow::Result;
use eframe::egui::{Pos2, pos2};

const TILE: usize = 10;
const MAX_BOXES: usize = 24;

fn excerpt(chars: &[char], start: usize, end: usize) -> String {
    let mut output = String::new();
    let before = start.saturating_sub(10);
    let after = (end + 10).min(chars.len());
    if before != 0 {
        output.push_str("...");
    }
    output.extend(&chars[before..start]);
    output.push('[');
    output.extend(&chars[start..end.min(start + 32)]);
    if end - start > 32 {
        output.push_str("...");
    }
    output.push(']');
    output.extend(&chars[end..after]);
    if after != chars.len() {
        output.push_str("...");
    }
    output
}

fn shared(a: &[char], b: &[char]) -> (usize, usize) {
    let start = a.iter().zip(b).take_while(|(l, r)| l == r).count();
    let suffix = a[start..]
        .iter()
        .rev()
        .zip(b[start..].iter().rev())
        .take_while(|(l, r)| l == r)
        .count();
    (start, suffix)
}

fn excerpts(old: &str, new: &str) -> [String; 2] {
    let a: Vec<_> = old.chars().collect();
    let b: Vec<_> = new.chars().collect();
    let (start, suffix) = shared(&a, &b);
    [
        excerpt(&a, start, a.len() - suffix),
        excerpt(&b, start, b.len() - suffix),
    ]
}

pub(super) fn text_areas(
    pdf: &[PdfDocument<'_>; 2],
    pages: [usize; 2],
    text: [&str; 2],
    job: &Job,
) -> Result<[Vec<Rect>; 2]> {
    let chars = text.map(|s| s.chars().filter(|c| !c.is_whitespace()).collect::<Vec<_>>());
    let (start, suffix) = shared(&chars[0], &chars[1]);
    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
    let bounds = |side: usize| -> Result<Option<Rect>> {
        let end = chars[side].len() - suffix;
        if start == end {
            return Ok(None);
        }
        if end - start > 2048 {
            return Ok(Some(whole));
        }
        let page = pdf[side].pages().get(pages[side] as i32)?;
        let layer = page.text()?;
        let mut area = Rect::NOTHING;
        let mut count = 0_usize;
        for (ch, glyph) in characters(&page, &layer.chars()).filter(|(ch, _)| !ch.is_whitespace()) {
            if count.is_multiple_of(256) {
                job.check()?;
            }
            // If cropping or reading order changed the offsets, avoid drawing
            // a confident-looking frame around an unrelated run.
            if chars[side].get(count) != Some(&ch) {
                return Ok(Some(whole));
            }
            if (start..end).contains(&count)
                && let Ok(raw) = glyph.loose_bounds()
                && let Ok(position) = viewport_bounds(&page, raw)
            {
                area = area.union(position);
            }
            count += 1;
        }
        let area = area.expand(0.005).intersect(whole);
        Ok(Some(
            if count == chars[side].len() && area.is_positive() && area.is_finite() {
                area
            } else {
                whole
            },
        ))
    };
    let (left, right) = (bounds(0)?, bounds(1)?);
    Ok([
        vec![left.or(right).unwrap_or(whole)],
        vec![right.or(left).unwrap_or(whole)],
    ])
}

fn regions(a: &ColorImage, b: &ColorImage, job: &Job) -> Result<Vec<Rect>> {
    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
    if a.size != b.size {
        return Ok(vec![whole]);
    }
    let [w, h] = a.size;
    let (nx, ny) = (w.div_ceil(TILE), h.div_ceil(TILE));
    let mut marked = vec![false; nx * ny];
    for (y, (left, right)) in a
        .pixels
        .chunks_exact(w)
        .zip(b.pixels.chunks_exact(w))
        .enumerate()
    {
        job.check()?;
        if left == right {
            continue;
        }
        let row = (y / TILE) * nx;
        for (x, (l, r)) in left.iter().zip(right).enumerate() {
            if l != r {
                marked[row + x / TILE] = true;
            }
        }
    }
    let mut boxes = Vec::<Rect>::new();
    let mut work = Vec::new();
    for i in 0..marked.len() {
        if !std::mem::take(&mut marked[i]) {
            continue;
        }
        job.check()?;
        work.push(i);
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (nx, ny, 0, 0);
        while let Some(k) = work.pop() {
            let (x, y) = (k % nx, k / nx);
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
            for row in y.saturating_sub(1)..=(y + 1).min(ny - 1) {
                for col in x.saturating_sub(1)..=(x + 1).min(nx - 1) {
                    let neighbor = row * nx + col;
                    if std::mem::take(&mut marked[neighbor]) {
                        work.push(neighbor);
                    }
                }
            }
        }
        let bounds = Rect::from_min_max(
            pos2(
                (min_x * TILE).saturating_sub(3) as f32 / w as f32,
                (min_y * TILE).saturating_sub(3) as f32 / h as f32,
            ),
            pos2(
                ((max_x + 1) * TILE + 3) as f32 / w as f32,
                ((max_y + 1) * TILE + 3) as f32 / h as f32,
            ),
        )
        .intersect(whole);
        if boxes.len() < MAX_BOXES {
            boxes.push(bounds);
        } else {
            boxes[MAX_BOXES - 1] = boxes[MAX_BOXES - 1].union(bounds);
        }
    }
    Ok(boxes)
}

pub(super) fn difference(
    old: &Profile,
    new: &Profile,
    left: &ColorImage,
    right: &ColorImage,
    job: &Job,
) -> Result<Difference> {
    let text = old.text != new.text;
    let geometry = old.size != new.size || old.rotation != new.rotation;
    let boxes = regions(left, right, job)?;
    let image = !boxes.is_empty();
    let excerpt = if text {
        excerpts(&old.text, &new.text)
    } else {
        Default::default()
    };
    Ok(Difference {
        areas: [boxes.clone(), boxes],
        text,
        image,
        geometry,
        excerpt,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Color32;

    #[test]
    fn paired_text_excerpt_handles_cjk_and_empty_ranges() {
        assert_eq!(
            excerpts("原有舊文字", "原有新文字"),
            ["原有[舊]文字", "原有[新]文字"]
        );
        assert_eq!(excerpts("AB", "A&B"), ["A[]B", "A[&]B"]);
        assert_eq!(excerpts("", "文"), ["[]", "[文]"]);
    }

    #[test]
    fn separate_pixel_edits_have_tight_valid_bounds() {
        let a = ColorImage::filled([110, 155], Color32::WHITE);
        let mut b = a.clone();
        b[(2, 3)] = Color32::BLACK;
        b[(106, 151)] = Color32::RED;
        let boxes = regions(&a, &b, &Job::default()).unwrap();
        assert_eq!(boxes.len(), 2);
        assert!(boxes[0].contains(pos2(0.02, 0.02)));
        assert!(boxes[1].contains(pos2(0.98, 0.98)));
        assert!(
            boxes
                .iter()
                .all(|b| b.width() < 0.2 && b.min.x >= 0. && b.max.y <= 1.)
        );
        let job = Job::default();
        job.cancel();
        assert!(regions(&a, &b, &job).is_err());
    }
}
