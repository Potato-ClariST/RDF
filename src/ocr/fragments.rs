//! Recover large Han characters that Windows split into separate lines.
//! Never replace a whole page just to repair a broken heading.
use super::Word;
use eframe::egui::Rect;

fn han(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}')
}

fn adjacent(a: &Word, b: &Word) -> bool {
    let single = |s: &str| s.chars().count() == 1 && s.starts_with(han);
    single(&a.text)
        && single(&b.text)
        && (a.line == b.line || a.bounds.y_range().intersects(b.bounds.y_range()))
}

// On a tilted scan the engine can read the upper and lower parts of a
// single glyph separately, then assign a line of its own to each neighbor.
// Do not reinterpret ordinary isolated labels or vertical columns.
fn broken(group: &[Word]) -> Option<Rect> {
    if !(4..=64).contains(&group.len())
        || group[0].tilt == 0.0
        || !group.windows(2).any(|pair| {
            let (a, b) = (&pair[0], &pair[1]);
            a.line == b.line
                && a.bounds.x_range().contains(b.bounds.center().x)
                && !a.bounds.y_range().intersects(b.bounds.y_range())
        })
    {
        return None;
    }
    let area = group.iter().fold(Rect::NOTHING, |r, w| r.union(w.bounds));
    let tallest = group.iter().map(|w| w.bounds.height()).fold(0.0, f32::max);
    (area.height() <= 1.4 * tallest).then_some(area)
}

pub(super) fn needs_retry(words: &[Word]) -> bool {
    words.first().is_some_and(|w| w.tilt != 0.0)
        && words
            .chunk_by(adjacent)
            .any(|group| broken(group).is_some())
}

fn agrees(group: &[Word], area: Rect, word: &Word) -> bool {
    let b = word.bounds;
    if word.turns != group[0].turns
        || (word.tilt - group[0].tilt).abs() > 1.5_f32.to_radians()
        || area.intersect(b).area() < 0.60 * b.area().max(area.area())
        || !b.expand2(b.size() * 0.12).contains_rect(area)
        || !word.text.chars().all(han)
    {
        return false;
    }
    // Match complete characters at their printed positions. The first
    // reading may have returned the fragments out of order.
    let mut chars: Vec<_> = word.text.chars().collect();
    if !(3..=group.len() + 2).contains(&chars.len()) {
        return false;
    }
    let cell = b.width() / chars.len() as f32;
    let mut matches = 0;
    for item in group {
        if item.bounds.height() < b.height() * 0.6 {
            continue;
        }
        let i = ((item.bounds.center().x - b.left()) / cell).floor();
        if i >= 0.0
            && let Some(ch) = chars.get_mut(i as usize)
            && item.text.starts_with(*ch)
        {
            *ch = '\0'; // Count each position at most once.
            matches += 1;
        }
    }
    matches * 2 >= chars.len().max(group.len())
}

pub(super) fn reconcile(words: &mut Vec<Word>, retry: &[Word]) {
    for group in words.chunk_by_mut(adjacent) {
        let Some(area) = broken(group) else { continue };
        let mut candidates = retry.iter().filter(|w| agrees(group, area, w));
        if let Some(word) = candidates.next()
            && candidates.next().is_none()
        {
            group[0].text.clone_from(&word.text);
            group[0].bounds = word.bounds;
            group[0].tilt = word.tilt;
            for part in &mut group[1..] {
                part.text.clear();
            }
        }
    }
    words.retain(|w| !w.text.is_empty());
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{pos2, vec2};

    fn sample(text: &str, line: usize, x: f32) -> Word {
        Word {
            text: text.into(),
            bounds: Rect::from_min_size(
                pos2(x, 0.2),
                vec2(0.05 * text.chars().count() as f32, 0.04),
            ),
            line,
            turns: 1,
            tilt: 0.06,
        }
    }

    fn scan() -> Vec<Word> {
        let mut out = vec![
            sample("第一列", 0, 0.7),
            sample("日", 1, 0.10),
            sample("月", 1, 0.10),
            sample("細", 3, 0.20),
            sample("明", 4, 0.15),
            sample("表", 5, 0.25),
            sample("120.00", 6, 0.7),
        ];
        out[1].bounds.max.y = 0.217;
        out[2].bounds.min.y = 0.222;
        out
    }

    #[test]
    fn a_second_read_only_replaces_agreeing_fragments() {
        let mut words = scan();
        assert!(needs_retry(&words));
        let mut better = sample("訂單明細表", 8, 0.05);
        better.tilt = 0.065;
        let expected = better.bounds;
        reconcile(
            &mut words,
            &[sample("別的字", 0, 0.7), better, sample("100.00", 7, 0.7)],
        );
        assert_eq!(
            words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(),
            ["第一列", "訂單明細表", "120.00"]
        );
        assert_eq!(words[1].bounds, expected);
        assert_eq!(words[1].tilt, 0.065);
        assert_eq!(words[1].line, 1);
        assert!(!needs_retry(&words));
    }

    #[test]
    fn leave_other_rows_and_uncertain_readings_alone() {
        let candidate = || sample("訂單明細表", 8, 0.05);
        for retry in [
            vec![candidate(), candidate()],
            vec![sample("訂單明細表", 8, 0.4)],
            vec![sample("發票總金額", 8, 0.05)],
            vec![sample("三元明細0", 8, 0.05)],
            vec![Word {
                turns: 2,
                ..candidate()
            }],
            vec![Word {
                tilt: -0.12,
                ..candidate()
            }],
        ] {
            let mut words = scan();
            reconcile(&mut words, &retry);
            assert_eq!(words.len(), 7);
            assert_eq!(words[1].text, "日");
        }
        let mut upright = scan();
        for word in &mut upright {
            word.tilt = 0.0;
        }
        assert!(!needs_retry(&upright));
        let mut intact = scan();
        intact[1].bounds.min.x = 0.05;
        intact[1].bounds.max.x = 0.10;
        assert!(!needs_retry(&intact));
    }
}
