//! Reconcile split numeric fields with the optional English recognizer.
//! Both readings use the same pixels and the same rotation.
use super::Word;
use eframe::egui::Rect;
use std::collections::BTreeMap;

fn digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|c| c.is_ascii_digit())
}

// A whole line of two digit groups, possibly separated by a punctuation
// mark. Never consume a label, sign, currency symbol or neighboring word.
fn parts(line: &[Word]) -> Option<(&str, &str)> {
    let (left, right) = match line {
        [a, b] => (a, b),
        [a, mark, b] if matches!(mark.text.as_str(), "·" | "." | ",") => (a, b),
        _ => return None,
    };
    if !digits(&left.text)
        || !digits(&right.text)
        || !left.bounds.y_range().intersects(right.bounds.y_range())
    {
        return None;
    }
    let cell = left.bounds.width() / left.text.len() as f32;
    let gap = right.bounds.left() - left.bounds.right();
    (gap > 0.0 && gap < 2.0 * cell).then_some((&left.text, &right.text))
}

pub(super) fn fragmented(words: &[Word]) -> bool {
    words
        .chunk_by(|a, b| a.line == b.line)
        .any(|line| parts(line).is_some())
}

// Windows returns the same integer pixel edges for the two engines. Use
// exact normalized coordinates. A nearby match is too risky in a table.
fn key(rect: Rect) -> [u32; 4] {
    [rect.left(), rect.top(), rect.right(), rect.bottom()].map(f32::to_bits)
}

pub(super) fn reconcile(words: &mut Vec<Word>, english: Vec<Word>) {
    let mut decimals = BTreeMap::new();
    for word in english {
        if let Some((whole, fraction)) = word.text.split_once(['.', ','])
            && digits(whole)
            && digits(fraction)
        {
            decimals
                .entry(key(word.bounds))
                .and_modify(|v| *v = None)
                .or_insert(Some(word));
        }
    }
    for line in words.chunk_by_mut(|a, b| a.line == b.line) {
        let Some((left, right)) = parts(line) else {
            continue;
        };
        let bounds = line.iter().fold(Rect::NOTHING, |r, w| r.union(w.bounds));
        let Some(Some(alternative)) = decimals.remove(&key(bounds)) else {
            continue;
        };
        let Some((whole, fraction)) = alternative.text.split_once(['.', ',']) else {
            continue;
        };
        // If the mark is already present both sets of digits must match
        // completely. A missing mark can also lose one adjacent digit.
        let extra = usize::from(line.len() == 2);
        if alternative.turns != line[0].turns
            || alternative.tilt != line[0].tilt
            || left != whole
            || !fraction.ends_with(right)
            || fraction.len() > right.len() + extra
            || (line.len() == 3 && line[1].text != "·" && !alternative.text.contains(&line[1].text))
        {
            continue;
        }
        line[0].text = alternative.text;
        line[0].bounds = bounds;
        for fragment in &mut line[1..] {
            fragment.text.clear();
        }
    }
    words.retain(|word| !word.text.is_empty());
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    fn token(text: &str, x0: f32, x1: f32) -> Word {
        Word {
            text: text.into(),
            bounds: Rect::from_min_max(pos2(x0, 0.1), pos2(x1, 0.2)),
            line: 1,
            turns: 1,
            tilt: 0.0,
        }
    }

    #[test]
    fn whole_field_must_cover_exactly_the_recognized_fragments() {
        for middle in [false, true] {
            let mut words = vec![token("54", 0.1, 0.3)];
            if middle {
                words.push(token("·", 0.31, 0.33));
            }
            words.push(token(if middle { "00" } else { "0" }, 0.4, 0.5));
            assert!(fragmented(&words));
            reconcile(&mut words, vec![token("54.00", 0.1, 0.5)]);
            assert_eq!(words.len(), 1);
            assert_eq!(words[0].text, "54.00");
            assert_eq!(words[0].turns, 1);
            assert_eq!(words[0].bounds.right(), 0.5);
        }
    }

    #[test]
    fn a_decimal_cannot_override_explicit_digits_or_cross_columns() {
        for reading in ["54.900", "54,00"] {
            let mut words = vec![
                token("54", 0.1, 0.3),
                token(".", 0.31, 0.33),
                token("00", 0.4, 0.5),
            ];
            reconcile(&mut words, vec![token(reading, 0.1, 0.5)]);
            assert_eq!(words.len(), 3);
            assert_eq!(words[1].text, ".");
        }
        assert!(!fragmented(&[token("24", 0.1, 0.2), token("50", 0.6, 0.8)]));
        let mut words = vec![token("54", 0.1, 0.3), token("0", 0.4, 0.5)];
        reconcile(
            &mut words,
            vec![token("54.00", 0.1, 0.5), token("54.90", 0.1, 0.5)],
        );
        assert_eq!(words.len(), 2);
    }

    #[test]
    fn conflicting_numbers_labels_and_neighboring_columns_stay_untouched() {
        for (reading, x) in [
            ("54.99", 0.1),
            ("44.00", 0.1),
            ("54.00", 0.09),
            ("5400", 0.1),
        ] {
            let mut words = vec![token("54", 0.1, 0.3), token("00", 0.4, 0.5)];
            reconcile(&mut words, vec![token(reading, x, 0.5)]);
            assert_eq!(words.len(), 2);
            assert_eq!(words[0].text, "54");
        }
        let mut words = vec![token("54", 0.1, 0.3), token("00", 0.4, 0.5)];
        let mut other = token("54.00", 0.1, 0.5);
        other.tilt = 0.02;
        reconcile(&mut words, vec![other]);
        assert_eq!(words.len(), 2);
        for label in ["$", "-", "總額", "kg"] {
            assert!(!fragmented(&[
                token("54", 0.1, 0.3),
                token(label, 0.31, 0.33),
                token("00", 0.4, 0.5)
            ]));
        }
    }
}
