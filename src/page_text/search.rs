//! Shared matching rules for the page cache, glyph highlights and replacement.
use super::Selection;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub(crate) struct SearchOptions {
    pub match_case: bool,
    pub whole_word: bool,
}

pub(crate) struct Term {
    pub options: SearchOptions,
    needle: String,
}

// Use the same mapping for whole pages and individual PDF glyphs. Greek
// final sigma and ordinary sigma must compare alike regardless of context.
fn lower(ch: char) -> std::char::ToLowercase {
    if ch == 'ς' { 'σ' } else { ch }.to_lowercase()
}

pub(crate) fn fold(text: &str) -> String {
    if text.is_ascii() {
        text.to_ascii_lowercase()
    } else {
        text.chars().flat_map(lower).collect()
    }
}

impl SearchOptions {
    pub fn term(self, raw: &str) -> Term {
        let text = raw.trim();
        Term {
            options: self,
            needle: if self.match_case {
                text.to_owned()
            } else {
                fold(text)
            },
        }
    }
}

impl Term {
    pub fn equals(&self, original: &str) -> bool {
        if self.options.match_case {
            self.needle == original
        } else {
            self.needle == fold(original)
        }
    }

    pub fn occurs_in(&self, original: &str) -> bool {
        if self.options.match_case {
            original.contains(&self.needle)
        } else {
            fold(original).contains(&self.needle)
        }
    }

    /// Text is already folded for insensitive searches. Preserve the fast
    /// substring path and only segment words when a candidate needs checking.
    pub fn ranges<'a>(&'a self, text: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
        let mut matches = text.match_indices(&self.needle);
        let mut offset = 0;
        let mut words = self
            .options
            .whole_word
            .then(|| text.split_word_bound_indices().peekable());
        std::iter::from_fn(move || {
            loop {
                if self.needle.is_empty() {
                    return None;
                }
                let (at, value) = matches.next()?;
                let start = at + offset;
                let end = start + value.len();
                if let Some(words) = &mut words {
                    while words.next_if(|&(i, _)| i < start).is_some() {}
                    let &(boundary, word) = words.peek()?;
                    if boundary != start
                        || (end != text.len()
                            && !words
                                .clone()
                                .find(|&(i, _)| i >= end)
                                .is_some_and(|(i, _)| i == end))
                    {
                        // A rejected substring can overlap the next complete phrase.
                        offset = if boundary == start {
                            start + word.len()
                        } else {
                            boundary
                        };
                        matches = text[offset..].match_indices(&self.needle);
                        continue;
                    }
                }
                return Some(start..end);
            }
        })
    }

    pub fn matches_in(&self, chars: impl Iterator<Item = char>) -> Vec<Selection> {
        let mut text = String::new();
        let positions: Vec<_> = chars
            .map(|ch| {
                let index = text.len();
                if self.options.match_case {
                    text.push(ch);
                } else {
                    text.extend(lower(ch));
                }
                index
            })
            .collect();
        self.ranges(&text)
            .map(|range| Selection {
                anchor: positions.partition_point(|&i| i <= range.start) - 1,
                end: positions.partition_point(|&i| i < range.end) - 1,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_words_use_unicode_boundaries_and_original_glyph_indices() {
        let whole = SearchOptions {
            whole_word: true,
            match_case: false,
        };
        let select = |s: &str, q: &str| {
            whole
                .term(q)
                .matches_in(s.chars())
                .into_iter()
                .map(|hit| (hit.anchor, hit.end))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            select("İ頁。CAT cat! scat cat1 cat_2 cat’s", "cat"),
            [(3, 5), (7, 9)]
        );
        assert_eq!(select("e\u{301} e", "e"), [(3, 3)]);
        assert_eq!(select("İi İ I", "i"), [(5, 5)]);
        assert_eq!(select("İi İ I", "İ"), [(3, 3)]);
        assert_eq!(select("甲乙，甲乙", "甲乙"), [(0, 1), (3, 4)]);
        assert_eq!(select("xa a a", "a a"), [(3, 5)]);
        assert!(select("word", " ").is_empty());
    }
}
