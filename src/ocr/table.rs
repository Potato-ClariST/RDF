//! Windows sometimes reads a table down each column. Only change the order
//! inside a contiguous block of aligned labels and repeated numeric fields.
use super::Word;
use eframe::egui::Rect;

struct Cell {
    first: usize,
    len: usize,
    bounds: Rect,
    number: bool,
    label: bool,
}

fn number(text: &str) -> bool {
    let mut parts = text.split(['.', ',']);
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    digits(parts.next().unwrap()) && parts.next().is_none_or(digits) && parts.next().is_none()
}

fn item(row: &[Cell]) -> bool {
    row.len() >= 3 && row[0].label && row[1..].iter().all(|c| c.number)
}

fn aligned(first: &[Cell], row: &[Cell]) -> bool {
    first.len() == row.len()
        && first.iter().zip(row).all(|(a, b)| {
            let left = (a.bounds.left() - b.bounds.left()).abs();
            let right = (a.bounds.right() - b.bounds.right()).abs();
            left < 0.015 || (b.number && right < 0.015)
        })
}

fn adjacent(top: &[Cell], bottom: &[Cell]) -> bool {
    let (a, b) = (top[0].bounds, bottom[0].bounds);
    b.top() > a.bottom() && b.top() - a.bottom() < 6.0 * a.height().max(b.height())
}

fn fits_label(row: &[Cell], model: &[Cell]) -> bool {
    (row[0].bounds.left() - model[0].bounds.left()).abs() < 0.02
        && (row.last().unwrap().bounds.center().x - model.last().unwrap().bounds.center().x).abs()
            < 0.08
}

fn join(words: &mut [Word], rows: &[&[Cell]]) {
    let mut first = usize::MAX;
    let mut end = 0;
    let mut count = 0;
    for cell in rows.iter().copied().flatten() {
        first = first.min(cell.first);
        end = end.max(cell.first + cell.len);
        count += cell.len;
    }
    if end - first != count {
        // The original reading order includes unrelated material between
        // these cells. Never move it to make room for a possible table.
        return;
    }
    for (index, row) in rows.iter().enumerate() {
        for cell in *row {
            for word in &mut words[cell.first..cell.first + cell.len] {
                word.line = first + index;
            }
        }
    }
    // One text object per row keeps its cells together even if a reader
    // orders separate objects right-to-left on an upside-down page.
    words[first..end].sort_unstable_by(|a, b| {
        a.line
            .cmp(&b.line)
            .then_with(|| a.bounds.left().total_cmp(&b.bounds.left()))
    });
}

pub(super) fn arrange(words: &mut [Word]) {
    // Split the engine's lines at large gaps. For non-tables these are
    // exactly the independent runs the PDF writer would ordinarily use.
    let mut next = 0;
    for run in words.chunk_by_mut(|a, b| {
        a.line == b.line
            && a.turns == b.turns
            && a.tilt == b.tilt
            && a.bounds.right() <= b.bounds.left()
            && a.bounds.y_range().intersects(b.bounds.y_range())
            && b.bounds.left() - a.bounds.right()
                < 3.0 * a.bounds.width() / a.text.chars().count().max(1) as f32
    }) {
        for word in &mut *run {
            word.line = next;
        }
        next += run.len();
    }
    if words.len() < 9
        || words.iter().filter(|w| number(&w.text)).take(6).count() < 6
        || words
            .iter()
            .any(|w| w.turns != words[0].turns || w.tilt != words[0].tilt)
    {
        return;
    }
    let mut cells: Vec<_> = words
        .chunk_by(|a, b| a.line == b.line)
        .map(|run| Cell {
            first: run[0].line,
            len: run.len(),
            bounds: run.iter().fold(Rect::NOTHING, |r, w| r.union(w.bounds)),
            number: run.len() == 1 && number(&run[0].text),
            label: run.iter().any(|w| w.text.chars().any(char::is_alphabetic)),
        })
        .collect();
    cells.sort_unstable_by(|a, b| a.bounds.center().y.total_cmp(&b.bounds.center().y));
    let mut rows: Vec<&[Cell]> = Vec::new();
    let mut rest = cells.as_mut_slice();
    while let Some(first) = rest.first() {
        let a = first.bounds;
        let len = rest
            .iter()
            .take_while(|b| {
                b.bounds.center().y - a.center().y < 0.5 * a.height().min(b.bounds.height())
            })
            .count()
            .max(1);
        let (row, remaining) = rest.split_at_mut(len);
        row.sort_unstable_by(|a, b| a.bounds.left().total_cmp(&b.bounds.left()));
        // An empty row is a barrier. Do not infer a table across overlapping
        // text, narrow gaps or a single line of prose.
        if row.len() >= 2
            && row
                .windows(2)
                .all(|c| c[1].bounds.left() - c[0].bounds.right() > 0.012)
        {
            rows.push(row);
        } else {
            rows.push(&[]);
        }
        rest = remaining;
    }
    let mut i = 0;
    while i < rows.len() {
        let model = rows[i];
        if !item(model) {
            i += 1;
            continue;
        }
        let mut end = i + 1;
        while end < rows.len()
            && item(rows[end])
            && aligned(model, rows[end])
            && adjacent(rows[end - 1], rows[end])
        {
            end += 1;
        }
        if end - i >= 3 {
            let mut start = i;
            if i > 0 {
                let header = rows[i - 1];
                if header.len() == model.len()
                    && header.iter().all(|c| c.label)
                    && fits_label(header, model)
                    && adjacent(header, model)
                {
                    start -= 1;
                }
            }
            if let Some([caption, amount]) = rows.get(end).copied()
                && caption.label
                && amount.number
                && fits_label(rows[end], model)
                && adjacent(rows[end - 1], rows[end])
            {
                end += 1;
            }
            join(words, &rows[start..end]);
        }
        i = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{pos2, vec2};

    fn columns() -> Vec<Word> {
        let mut words = Vec::new();
        for (x, texts) in [
            (0.1, ["Paper", "Folder", "Clip"]),
            (0.43, ["23", "50", "60"]),
            (0.8, ["4.50", "9.00", "2.10"]),
        ] {
            for (n, name) in texts.iter().enumerate() {
                let y = 0.15 + n as f32 * 0.06;
                words.push(Word {
                    text: name.to_string(),
                    line: words.len(),
                    turns: 0,
                    tilt: 0.0,
                    bounds: Rect::from_min_size(pos2(x, y), vec2(name.len() as f32 * 0.014, 0.02)),
                });
            }
        }
        words
    }

    fn unchanged(mut words: Vec<Word>) {
        let before: Vec<_> = words.iter().map(|w| (w.text.clone(), w.bounds)).collect();
        arrange(&mut words);
        assert_eq!(words.len(), before.len());
        for (word, (text, bounds)) in words.iter().zip(before) {
            assert_eq!(word.text, text);
            assert_eq!(word.bounds, bounds);
        }
    }

    #[test]
    fn keep_independent_columns_and_uncertain_rows_in_the_original_order() {
        let mut prose = columns();
        for (w, text) in prose[3..].iter_mut().zip(["A", "B", "C", "D", "E", "F"]) {
            w.text = text.into();
        }
        unchanged(prose);
        let mut incomplete = columns();
        incomplete.remove(4);
        unchanged(incomplete);
        for delta in [vec2(0.12, 0.0), vec2(0.0, 0.016), vec2(-0.32, 0.0)] {
            let mut shifted = columns();
            shifted[4].bounds = shifted[4].bounds.translate(delta);
            unchanged(shifted);
        }
        let mut mixed = columns();
        mixed[7].tilt = 0.03;
        unchanged(mixed);
        let mut caption = columns();
        caption.insert(
            3,
            Word {
                text: "Another paragraph".into(),
                bounds: Rect::from_min_size(pos2(0.1, 0.8), vec2(0.75, 0.03)),
                turns: 0,
                tilt: 0.0,
                line: 27,
            },
        );
        unchanged(caption);
    }

    #[test]
    fn keep_digit_strings_and_bounds_when_aligning_by_the_right_edge() {
        let mut words = columns();
        words[7].text = "102,90".into();
        words[7].bounds.min.x -= 0.028;
        let original: Vec<_> = words.iter().map(|w| (w.text.clone(), w.bounds)).collect();
        arrange(&mut words);
        for (word, index) in words.iter().zip([0, 3, 6, 1, 4, 7, 2, 5, 8]) {
            assert_eq!(word.text, original[index].0);
            assert_eq!(word.bounds, original[index].1);
        }
        for row in words.as_chunks::<3>().0 {
            assert!(row.iter().all(|w| w.line == row[0].line));
        }
        for invalid in ["", ".", "-1", "4..50", "4.", "1.2.3", "5 kg"] {
            assert!(!number(invalid));
        }
    }
}
