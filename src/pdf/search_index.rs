//! Index only visible text. Each cache belongs to one document revision.
//! Once the budget is full, remaining pages are searched on demand.
use super::{Match, PdfDocument, visible_text};
use crate::{
    job::Job,
    page_text::search::{SearchOptions, Term, fold},
};
use std::time::{Duration, Instant};

/// One request and all its continuations share a cancellation flag. A missing
/// cursor means the last batch has already been delivered.
#[derive(Clone)]
pub struct Query {
    pub text: String,
    pub options: SearchOptions,
    pub job: Job,
    pub next: Option<i32>,
}

impl Query {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.trim().into(),
            options: SearchOptions::default(),
            job: Job::default(),
            next: Some(0),
        }
    }
}

const LIMIT: usize = 16 * 1024 * 1024;

struct Page {
    original: String,
    folded: String,
}

impl Page {
    fn new(original: String) -> Self {
        let folded = fold(&original);
        Self { original, folded }
    }

    fn cost(&self) -> usize {
        size_of::<Self>() + 64 + self.original.capacity() + self.folded.capacity()
    }

    fn find(&self, page: i32, query: &Term) -> Option<Match> {
        let text = if query.options.match_case {
            &self.original
        } else {
            &self.folded
        };
        let mut hits = query.ranges(text);
        let first = hits.next()?.start;
        // Folding may expand a glyph (e.g. U+0130), but never changes the
        // line number. Show the first accepted hit, even after partial words.
        let line = if query.options.match_case || self.original.is_ascii() {
            let start = self.original[..first].rfind('\n').map_or(0, |i| i + 1);
            self.original[start..].lines().next()
        } else {
            let number = text[..first].bytes().filter(|&b| b == b'\n').count();
            self.original.lines().nth(number)
        };
        let line = line.unwrap_or(&self.original);
        let excerpt = if line.chars().nth(90).is_none() {
            line.to_string()
        } else {
            // A long line can put the first match far beyond a 90-character
            // preview. Map the folded byte index back to a source character.
            let relative = first - text[..first].rfind('\n').map_or(0, |i| i + 1);
            let mut offset = 0;
            let index = line
                .char_indices()
                .find_map(|(i, ch)| {
                    offset += if query.options.match_case {
                        ch.len_utf8()
                    } else {
                        ch.to_lowercase().map(char::len_utf8).sum::<usize>()
                    };
                    (offset > relative).then_some(i)
                })
                .unwrap_or(0);
            let start = line[..index]
                .char_indices()
                .rev()
                .nth(23)
                .map_or(0, |(i, _)| i);
            let prefix = if start == 0 { "" } else { "…" };
            let mut snippet = prefix.to_owned();
            snippet.extend(line[start..].chars().take(90 - prefix.chars().count()));
            snippet
        };
        Some(Match {
            page,
            count: 1 + hits.count(),
            excerpt,
        })
    }
}

pub(super) fn find_in(text: String, index: i32, term: &Term) -> Option<Match> {
    Page::new(text).find(index, term)
}

fn read(pdf: &PdfDocument<'_>, index: i32) -> Option<String> {
    visible_text(&pdf.pages().get(index).ok()?).ok()
}

#[derive(Default)]
pub(super) struct Index {
    pages: std::collections::HashMap<i32, Page>,
    bytes: usize,
    next_page: i32,
}

impl Index {
    // Bound speculative work even on long books and blank scans. Searching
    // explicitly always examines every page regardless of either limit.
    pub(super) fn prepare_next(&mut self, pdf: &PdfDocument<'_>) -> bool {
        let index = self.next_page;
        if index >= pdf.pages().len().min(512) {
            return false;
        }
        self.next_page += 1;
        if let Some(page) = read(pdf, index).map(Page::new)
            && !self.remember(index, page, LIMIT)
        {
            self.next_page = pdf.pages().len();
            return false;
        }
        true
    }

    #[cfg(test)]
    pub(super) fn prepared(&self) -> usize {
        self.pages.len()
    }

    pub(super) fn batch(
        &mut self,
        pdf: &PdfDocument<'_>,
        query: &mut Query,
        budget: Duration,
    ) -> Vec<Match> {
        let count = pdf.pages().len();
        self.next_page = count;
        if query.text.is_empty() {
            query.next = None;
            return Vec::new();
        }
        let term = query.options.term(&query.text);
        let start = Instant::now();
        let first = query.next.take().unwrap_or(count);
        let pages = (first..count).take_while(|i| {
            if query.job.cancelled() {
                return false;
            }
            // Always finish at least one page, even with a zero time budget.
            if *i != first && start.elapsed() >= budget {
                query.next = Some(*i);
                return false;
            }
            true
        });
        self.search_with(pages, &term, LIMIT, |index| read(pdf, index))
    }

    #[cfg(test)]
    pub(super) fn search(&mut self, pdf: &PdfDocument<'_>, query: &str) -> Vec<Match> {
        self.batch(pdf, &mut Query::new(query), Duration::MAX)
    }

    fn remember(&mut self, index: i32, page: Page, limit: usize) -> bool {
        let cost = page.cost();
        if cost > limit.saturating_sub(self.bytes) {
            return false;
        }
        self.bytes += cost;
        self.pages.insert(index, page);
        true
    }

    fn search_with(
        &mut self,
        pages: impl Iterator<Item = i32>,
        query: &Term,
        limit: usize,
        mut read: impl FnMut(i32) -> Option<String>,
    ) -> Vec<Match> {
        let mut matches = Vec::new();
        for index in pages {
            if let Some(page) = self.pages.get(&index) {
                if let Some(hit) = page.find(index, query) {
                    matches.push(hit);
                }
                continue;
            }
            // Failed reads and pages too large for the cache are still
            // visited on later searches, without shifting any page numbers.
            let Some(page) = read(index).map(Page::new) else {
                continue;
            };
            if let Some(hit) = page.find(index, query) {
                matches.push(hit);
            }
            self.remember(index, page, limit);
        }
        matches
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_result_preview_includes_the_actual_match() {
        let page = Page::new(format!("{}Final NEEDLE tail", "İ頁 ".repeat(96)));
        let hit = page
            .find(0, &SearchOptions::default().term("needle"))
            .unwrap();
        assert!(hit.excerpt.contains("Final NEEDLE tail"));
        assert!(hit.excerpt.chars().count() <= 90);
    }

    #[test]
    fn word_final_sigma_agrees_between_index_and_glyphs() {
        let page = Page::new("ΟΣ οσ ος".into());
        let term = SearchOptions::default().term("ΟΣ");
        let hit = page.find(0, &term).unwrap();
        let glyphs = term.matches_in(page.original.chars());
        assert_eq!((hit.count, glyphs.len()), (3, 3));
    }

    #[test]
    fn filters_share_cached_pages_and_choose_the_first_matching_line() {
        let mut index = Index::default();
        let first = "İ頁 紀錄：Windows\nWINDOW\nWindow and Window.\nwindow_is_not_a_word";
        for (match_case, whole_word, count, excerpt) in [
            (false, false, 5, "İ頁 紀錄：Windows"),
            (true, false, 3, "İ頁 紀錄：Windows"),
            (false, true, 3, "WINDOW"),
            (true, true, 2, "Window and Window."),
        ] {
            let term = SearchOptions {
                match_case,
                whole_word,
            }
            .term("Window");
            let hit = index
                .search_with(0..1, &term, LIMIT, |_| Some(first.into()))
                .pop()
                .unwrap();
            assert_eq!((hit.count, hit.excerpt.as_str()), (count, excerpt));
            let cached = index.search_with(0..1, &term, LIMIT, |_| panic!("cache miss"));
            assert_eq!(cached[0].count, count);
            assert_eq!(term.matches_in(first.chars()).len(), count);
            let uncached = Index::default().search_with(0..1, &term, 1, |_| Some(first.into()));
            assert_eq!(uncached[0].count, count);
        }
    }

    #[test]
    fn excerpts_keep_case_and_offsets_after_line_breaks_and_unicode_expansion() {
        for text in ["12\r\nFinal LEDGER\nledger", "İ頁\nFinal LEDGER\r\nLedger"] {
            let page = Page::new(text.into());
            let hit = page
                .find(0, &SearchOptions::default().term("ledger"))
                .unwrap();
            assert_eq!(hit.count, 2);
            assert_eq!(hit.excerpt, "Final LEDGER");
        }
    }

    #[test]
    fn indexed_and_uncached_search_agree_even_after_an_unreadable_page() {
        let mut index = Index::default();
        let mut calls = 0;
        let window = SearchOptions::default().term("window");
        let read =
            |i| Some(["First\n頁面 Window", "missing", "WiNdOw window"][i as usize].to_string());
        assert_eq!(
            index
                .search_with(0..3, &window, LIMIT, |i| {
                    calls += 1;
                    if i == 1 { None } else { read(i) }
                })
                .len(),
            2
        );
        assert_eq!(calls, 3);
        let next = index.search_with(
            0..3,
            &SearchOptions::default().term("missing"),
            LIMIT,
            |i| {
                calls += 1;
                read(i)
            },
        );
        assert_eq!(next[0].page, 1);
        assert_eq!(calls, 4);
        let hits = index.search_with(0..3, &window, LIMIT, |_| panic!("unexpected read"));
        assert_eq!(hits[0].excerpt, "頁面 Window");
        assert_eq!(hits[1].count, 2);
        let mut limited = Index::default();
        for _ in 0..2 {
            let uncached = limited.search_with(0..3, &window, 1, read);
            assert_eq!(uncached.len(), hits.len());
            assert_eq!(uncached[1].page, 2);
            assert_eq!(limited.bytes, 0);
        }
    }
}
