//! Match content before considering page order. Exact visual/text anchors are
//! reserved first, then the remaining pages share a maximum-weight assignment.
use super::{Confidence, Link, PairId};
use crate::job::Job;
use anyhow::{Result, ensure};
use eframe::egui::ColorImage;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hasher};

#[cfg(test)]
mod tests;

const EDGE: usize = 16;
const THRESHOLD: f32 = 0.43;

pub(super) struct Profile {
    pub text: String,
    pub size: [f32; 2],
    pub rotation: u8,
    thumbnail: u64,
    grams: Vec<u64>,
    ink: Vec<u8>,
}

impl Profile {
    pub(super) fn new(text: String, size: [f32; 2], rotation: u8, image: &ColorImage) -> Self {
        let chars: Vec<_> = text.chars().filter(|ch| !ch.is_whitespace()).collect();
        let mut grams: Vec<_> = chars
            .windows(2)
            .step_by((chars.len() / 1024).max(1))
            .map(|pair| ((pair[0] as u64) << 21) | pair[1] as u64)
            .collect();
        grams.sort_unstable();
        let mut tiles = [[0_u32; 4]; EDGE * EDGE];
        // Equal tile averages can hide a shifted mark on a scanned page.
        // Use the full thumbnail to choose anchors, then compare the actual
        // pixels of every proposed pair at the larger review resolution.
        let mut thumbnail = DefaultHasher::new();
        thumbnail.write(image.as_raw());
        let [width, height] = image.size;
        for (y, row) in image.pixels.chunks_exact(width).enumerate() {
            let base = (y * EDGE / height) * EDGE;
            for (x, pixel) in row.iter().enumerate() {
                let bucket = &mut tiles[base + x * EDGE / width];
                for (v, byte) in bucket.iter_mut().zip(pixel.to_array()).take(3) {
                    *v += u32::from(255 - byte);
                }
                bucket[3] += 1;
            }
        }
        let mut ink = Vec::with_capacity(EDGE * EDGE * 3);
        for slot in tiles {
            let count = slot[3].max(1);
            ink.extend(slot[..3].iter().map(|v| ((v + count / 2) / count) as u8));
        }
        Self {
            text,
            size,
            rotation,
            thumbnail: thumbnail.finish(),
            grams,
            ink,
        }
    }

    fn exact(&self, other: &Self) -> bool {
        self.size == other.size
            && self.rotation == other.rotation
            && self.thumbnail == other.thumbnail
            && self.text == other.text
            && self.ink == other.ink
    }

    fn repeated(&self, pages: &[Self]) -> bool {
        pages.iter().filter(|p| self.exact(p)).take(2).count() > 1
    }

    fn similarity(&self, other: &Self) -> f32 {
        let shape = self
            .size
            .into_iter()
            .zip(other.size)
            .map(|(a, b)| a.min(b) / a.max(b))
            .product::<f32>();
        let mut same = 0;
        let mut total = 0;
        for (&a, &b) in self.ink.iter().zip(&other.ink) {
            same += 2 * u32::from(a.min(b));
            total += u32::from(a) + u32::from(b);
        }
        let visual = if total == 0 {
            1.
        } else {
            same as f32 / total as f32
        };
        let content = if self.text.is_empty() && other.text.is_empty() {
            visual
        } else if self.text.is_empty() || other.text.is_empty() {
            visual * 0.75
        } else if self.text == other.text {
            0.90 + 0.10 * visual
        } else {
            let (mut a, mut b, mut common) = (0, 0, 0);
            while a < self.grams.len() && b < other.grams.len() {
                match self.grams[a].cmp(&other.grams[b]) {
                    std::cmp::Ordering::Equal => {
                        a += 1;
                        b += 1;
                        common += 1;
                    }
                    std::cmp::Ordering::Less => a += 1,
                    std::cmp::Ordering::Greater => b += 1,
                }
            }
            let text = (2 * common) as f32 / (self.grams.len() + other.grams.len()).max(1) as f32;
            text * 0.68 + visual * 0.32
        };
        content * (0.88 + 0.12 * shape)
    }
}

fn link(old: Option<usize>, new: Option<usize>, confidence: Confidence) -> Link {
    Link {
        id: PairId { old, new },
        confidence,
        moved: false,
    }
}

fn assigned(cost: &[Vec<f32>], job: &Job) -> Result<Vec<usize>> {
    // Hungarian assignment with zero-gain dummies for incompatible pages.
    let n = cost.len();
    let (mut u, mut v) = (vec![0.; n + 1], vec![0.; n + 1]);
    let (mut col, mut way) = (vec![0_usize; n + 1], vec![0_usize; n + 1]);
    for i in 1..=n {
        job.check()?;
        col[0] = i;
        let mut j0 = 0;
        let mut min = vec![f32::INFINITY; n + 1];
        let mut used = vec![false; n + 1];
        loop {
            used[j0] = true;
            let i0 = col[j0];
            let (mut delta, mut next) = (f32::INFINITY, 0);
            for j in 1..=n {
                if used[j] {
                    continue;
                }
                let value = cost[i0 - 1][j - 1] - u[i0] - v[j];
                if value < min[j] {
                    min[j] = value;
                    way[j] = j0;
                }
                if min[j] < delta {
                    delta = min[j];
                    next = j;
                }
            }
            ensure!(next != 0 && delta.is_finite(), "無法可靠配對文件頁面");
            for j in 0..=n {
                if used[j] {
                    u[col[j]] += delta;
                    v[j] -= delta;
                } else {
                    min[j] -= delta;
                }
            }
            j0 = next;
            if col[j0] == 0 {
                break;
            }
        }
        loop {
            let prev = way[j0];
            col[j0] = col[prev];
            j0 = prev;
            if j0 == 0 {
                break;
            }
        }
    }
    let mut output = vec![0; n];
    for j in 1..=n {
        output[col[j] - 1] = j - 1;
    }
    Ok(output)
}

pub(super) fn match_pages(old: &[Profile], new: &[Profile], job: &Job) -> Result<Vec<Link>> {
    let (mut used_old, mut used_new) = (vec![false; old.len()], vec![false; new.len()]);
    let mut links = Vec::new();
    for (i, a) in old.iter().enumerate() {
        job.check()?;
        let Some(j) = new
            .iter()
            .enumerate()
            .find_map(|(j, b)| (!used_new[j] && a.exact(b)).then_some(j))
        else {
            continue;
        };
        let repeated = a.repeated(old) || a.repeated(new);
        let confidence = if repeated {
            Confidence::Repeated
        } else {
            Confidence::Exact
        };
        links.push(link(Some(i), Some(j), confidence));
        used_old[i] = true;
        used_new[j] = true;
    }
    let left: Vec<_> = (0..old.len()).filter(|&i| !used_old[i]).collect();
    let right: Vec<_> = (0..new.len()).filter(|&i| !used_new[i]).collect();
    let n = left.len().max(right.len());
    let mut cost = vec![vec![0.; n]; n];
    for (r, &i) in left.iter().enumerate() {
        job.check()?;
        for (c, &j) in right.iter().enumerate() {
            let score = old[i].similarity(&new[j]);
            if score > THRESHOLD {
                let proximity = 0.008 / (1. + i.abs_diff(j) as f32);
                cost[r][c] = THRESHOLD - score - proximity;
            }
        }
    }
    for (r, c) in assigned(&cost, job)?.into_iter().enumerate() {
        if cost[r][c] >= 0. {
            continue;
        }
        let (i, j) = (left[r], right[c]);
        let close = cost[r]
            .iter()
            .enumerate()
            .any(|(other, &v)| other != c && v < cost[r][c] + 0.035)
            || cost
                .iter()
                .enumerate()
                .any(|(other, v)| other != r && v[c] < cost[r][c] + 0.035);
        let confidence = if old[i].repeated(old) || new[j].repeated(new) {
            Confidence::Repeated
        } else if close || cost[r][c] > THRESHOLD - 0.76 {
            Confidence::Review
        } else {
            Confidence::Likely
        };
        links.push(link(Some(i), Some(j), confidence));
        used_old[i] = true;
        used_new[j] = true;
    }
    // A single unmatched page on both sides of the same stable gap can be
    // a replacement. Flag it for review rather than asserting a match.
    order(&mut links);
    let mut anchors: Vec<_> = links
        .iter()
        .filter(|l| !l.moved)
        .map(|l| (l.id.old.unwrap(), l.id.new.unwrap()))
        .collect();
    anchors.push((old.len(), new.len()));
    let (mut x, mut y) = (0, 0);
    for (end_x, end_y) in anchors {
        let a: Vec<_> = (x..end_x).filter(|&i| !used_old[i]).take(2).collect();
        let b: Vec<_> = (y..end_y).filter(|&j| !used_new[j]).take(2).collect();
        if let ([i], [j]) = (a.as_slice(), b.as_slice()) {
            links.push(link(Some(*i), Some(*j), Confidence::Review));
            used_old[*i] = true;
            used_new[*j] = true;
        }
        x = end_x + 1;
        y = end_y + 1;
    }
    for (i, &used) in used_old.iter().enumerate() {
        if !used {
            let repeated = new.iter().any(|p| p.exact(&old[i]));
            links.push(link(
                Some(i),
                None,
                if repeated {
                    Confidence::Repeated
                } else {
                    Confidence::Unpaired
                },
            ));
        }
    }
    for (j, &used) in used_new.iter().enumerate() {
        if !used {
            let repeated = old.iter().any(|p| p.exact(&new[j]));
            links.push(link(
                None,
                Some(j),
                if repeated {
                    Confidence::Repeated
                } else {
                    Confidence::Unpaired
                },
            ));
        }
    }
    order(&mut links);
    Ok(links)
}

// Increasing old-page indices in new order are stable, even if a preceding
// insertion or deletion changed every page number. Prefer fixed points on ties.
pub(super) fn order(links: &mut [Link]) {
    let by_old: HashMap<_, _> = links
        .iter()
        .filter_map(|l| Some((l.id.old?, l.id.new?)))
        .collect();
    links.sort_by_key(|l| {
        if let Some(j) = l.id.new {
            return (j, 1, 0);
        }
        let i = l.id.old.unwrap();
        let next = by_old
            .iter()
            .filter(|(a, _)| **a > i)
            .min_by_key(|(a, _)| **a)
            .map(|(_, b)| *b)
            .unwrap_or(usize::MAX);
        (next, 0, i)
    });
    let mut scores = vec![0; links.len()];
    let mut previous = vec![None; links.len()];
    let mut best = None;
    for i in 0..links.len() {
        let (Some(old), Some(new)) = (links[i].id.old, links[i].id.new) else {
            continue;
        };
        let gain = links.len() + 1 + usize::from(old == new);
        scores[i] = gain;
        for k in 0..i {
            if links[k].id.old.is_some_and(|prior| prior < old)
                && links[k].id.new.is_some()
                && scores[k] + gain > scores[i]
            {
                scores[i] = scores[k] + gain;
                previous[i] = Some(k);
            }
        }
        if best.is_none_or(|j| scores[j] < scores[i]) {
            best = Some(i);
        }
        links[i].moved = true;
    }
    while let Some(index) = best {
        links[index].moved = false;
        best = previous[index];
    }
}

pub(super) fn remap(mut links: Vec<Link>, old: usize, new: Option<usize>) -> Result<Vec<Link>> {
    let index = links
        .iter()
        .position(|p| p.id.old == Some(old))
        .ok_or_else(|| anyhow::anyhow!("無效的原始頁碼"))?;
    let prior = links[index].id.new;
    if prior == new {
        return Ok(links);
    }
    links[index] = link(Some(old), new, Confidence::Manual);
    if let Some(j) = new {
        let other = links
            .iter()
            .enumerate()
            .position(|(k, p)| k != index && p.id.new == Some(j))
            .ok_or_else(|| anyhow::anyhow!("無效的新版本頁碼"))?;
        if links[other].id.old.is_none() && prior.is_none() {
            links.remove(other);
        } else {
            links[other] = link(links[other].id.old, prior, Confidence::Manual);
        }
    } else if prior.is_some() {
        links.push(link(None, prior, Confidence::Manual));
    }
    order(&mut links);
    Ok(links)
}
