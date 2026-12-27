//! Index only visible text. Each cache belongs to one document revision.
//! Once the budget is full, remaining pages are searched on demand.
use super::{Match, PdfDocument, visible_text};
use crate::job::Job;
use std::time::{Duration, Instant};

/// One request and all its continuations share a cancellation flag. A missing
/// cursor means the last batch has already been delivered.
#[derive(Clone)]
pub struct Query {
    pub text: String,
    pub job: Job,
    pub next: Option<i32>,
}

impl Query {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.trim().into(),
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
        let folded = original.to_lowercase();
        Self { original, folded }
    }

    fn cost(&self) -> usize {
        size_of::<Self>() + 64 + self.original.capacity() + self.folded.capacity()
    }

    fn find(&self, page: i32, query: &str) -> Option<Match> {
        let mut hits = self.folded.match_indices(query);
        let (first, _) = hits.next()?;
        // ASCII case folding preserves byte offsets. For Unicode (e.g.
        // U+0130) get the excerpt from the original lines as before.
        let line = if self.original.is_ascii() && !query.contains('\n') {
            let start = self.original[..first].rfind('\n').map_or(0, |i| i + 1);
            self.original[start..].lines().next()
        } else {
            self.original
                .lines()
                .find(|line| line.to_lowercase().contains(query))
        };
        Some(Match {
            page,
            count: 1 + hits.count(),
            excerpt: line.unwrap_or(&self.original).chars().take(90).collect(),
        })
    }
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
        let term = query.text.to_lowercase();
        if term.is_empty() {
            query.next = None;
            return Vec::new();
        }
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
        query: &str,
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
    fn excerpts_keep_case_and_offsets_after_line_breaks_and_unicode_expansion() {
        for text in ["12\r\nFinal LEDGER\nledger", "İ頁\nFinal LEDGER\r\nLedger"] {
            let page = Page::new(text.into());
            let hit = page.find(0, "ledger").unwrap();
            assert_eq!(hit.count, 2);
            assert_eq!(hit.excerpt, "Final LEDGER");
        }
    }

    #[test]
    fn indexed_and_uncached_search_agree_even_after_an_unreadable_page() {
        let mut index = Index::default();
        let mut calls = 0;
        let read =
            |i| Some(["First\n頁面 Window", "missing", "WiNdOw window"][i as usize].to_string());
        assert_eq!(
            index
                .search_with(0..3, "window", LIMIT, |i| {
                    calls += 1;
                    if i == 1 { None } else { read(i) }
                })
                .len(),
            2
        );
        assert_eq!(calls, 3);
        let next = index.search_with(0..3, "missing", LIMIT, |i| {
            calls += 1;
            read(i)
        });
        assert_eq!(next[0].page, 1);
        assert_eq!(calls, 4);
        let hits = index.search_with(0..3, "window", LIMIT, |_| panic!("unexpected read"));
        assert_eq!(hits[0].excerpt, "頁面 Window");
        assert_eq!(hits[1].count, 2);
        let mut limited = Index::default();
        for _ in 0..2 {
            let uncached = limited.search_with(0..3, "window", 1, read);
            assert_eq!(uncached.len(), hits.len());
            assert_eq!(uncached[1].page, 2);
            assert_eq!(limited.bytes, 0);
        }
    }
}
