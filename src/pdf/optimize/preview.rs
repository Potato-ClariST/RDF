//! Compare actual page pixels after re-opening the generated PDF. Extracting
//! raw image data here would show hidden areas behind crops and overlays.
use super::*;
use std::collections::{BTreeMap, HashSet};

pub(super) fn compare(
    engine: &Engine,
    original: &PdfDocument<'_>,
    reopened: &PdfDocument<'_>,
    changes: &[images::Changed],
    preferred: i32,
    job: &Job,
) -> Result<Sample> {
    let mut pages = BTreeMap::new();
    for c in changes {
        pages
            .entry((c.page != preferred, c.page))
            .or_insert_with(HashSet::new)
            .insert((c.original, c.reduced));
    }
    for ((_, n), dimensions) in pages {
        job.check()?;
        let page = original.pages().get(n)?;
        let other = reopened.pages().get(n)?;
        let points = vec2(page.width().value, page.height().value);
        let mut largest = None;
        for (i, item) in page.objects().iter().enumerate() {
            let Some(image) = item.as_image_object() else {
                continue;
            };
            let other_item = other.objects().get(i)?;
            let Some(smaller) = other_item.as_image_object() else {
                continue;
            };
            let (Ok(w), Ok(h), Ok(w2), Ok(h2)) = (
                image.width(),
                image.height(),
                smaller.width(),
                smaller.height(),
            ) else {
                continue;
            };
            let sizes = ([w as u32, h as u32], [w2 as u32, h2 as u32]);
            if !dimensions.contains(&sizes) {
                continue;
            }
            let area = viewport_bounds(&page, item.bounds()?.to_rect())?
                .intersect(Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)));
            if area.is_finite()
                && (area.size() * points).min_elem() >= 1.
                && largest.is_none_or(|(a, _): (Rect, _)| a.area() < area.area())
            {
                largest = Some((area, sizes));
            }
        }
        let Some((area, (before, after))) = largest else {
            continue;
        };
        let mut parts = Vec::new();
        for (name, crop) in regions(area, points) {
            job.check()?;
            let source = ImageSource::Snapshot(crop);
            let a = source.render(engine, original, n, job)?;
            job.check()?;
            let b = source.render(engine, reopened, n, job)?;
            ensure!(a.size == b.size, "無法比對最佳化後的頁面");
            parts.push(Detail {
                name,
                before: a,
                after: b,
            });
        }
        // Start on the region with the most visible differences so users
        // can assess quality without hunting around uniform areas.
        parts.sort_by_cached_key(|part| {
            let error: u64 = part
                .before
                .pixels
                .iter()
                .zip(&part.after.pixels)
                .map(|(a, b)| {
                    u64::from(a.r().abs_diff(b.r()))
                        + u64::from(a.g().abs_diff(b.g()))
                        + u64::from(a.b().abs_diff(b.b()))
                })
                .sum();
            std::cmp::Reverse(error)
        });
        return Ok(Sample {
            page: n,
            original: before,
            reduced: after,
            parts,
        });
    }
    anyhow::bail!("找不到可見範圍以比對原圖和副本，已停止最佳化")
}

fn regions(area: Rect, points: Vec2) -> Vec<(&'static str, Rect)> {
    // Snapshot uses 300 DPI. Limit each patch to 320 by 180 display pixels.
    let size = (vec2(320., 180.) * (72. / 300.) / points).min(area.size());
    let mut crops = Vec::new();
    for (label, x, y) in [
        ("中央", 0.5, 0.5),
        ("左上", 0., 0.),
        ("右上", 1., 0.),
        ("左下", 0., 1.),
        ("右下", 1., 1.),
    ] {
        let pos = area.min + (area.size() - size) * vec2(x, y);
        let crop = Rect::from_min_size(pos, size).intersect(area);
        if !crops.iter().any(|(_, rect)| *rect == crop) {
            crops.push((label, crop));
        }
    }
    crops
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn regions_stay_in_the_visible_crop_and_collapse_duplicates() {
        let area = Rect::from_min_max(pos2(0., 0.4), pos2(0.9, 1.0));
        for points in [vec2(400., 800.), vec2(800., 400.)] {
            let crops = regions(area, points);
            assert_eq!(crops.len(), 5);
            for (_, crop) in crops {
                assert!(area.contains_rect(crop));
                assert!((crop.size() * points * (300. / 72.) - vec2(320., 180.)).length() < 0.001);
            }
        }
        assert_eq!(regions(area, Vec2::splat(2.)).len(), 1);
    }
}
