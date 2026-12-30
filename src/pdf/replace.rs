//! Plan replacements against real PDFium glyph ownership. All selected lines
//! are written to an isolated snapshot, then checked after reopening it.
use super::*;
use crate::{
    job::Job,
    page_text::search::{SearchOptions, Term},
    placed_text::paragraph::Line,
};
use std::collections::BTreeMap;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub struct Options {
    pub query: String,
    pub filters: SearchOptions,
    pub replacement: String,
    // Matching pages in document order, with the counts the user saw.
    pub pages: Vec<(i32, usize)>,
    pub within: Option<usize>,
}

#[derive(Clone)]
pub struct Span {
    pub before: Range<usize>,
    pub after: Range<usize>,
}

#[derive(Clone)]
pub struct Change {
    pub page: i32,
    object: usize,
    pub before: String,
    pub after: String,
    pub spans: Vec<Span>,
    pub selected: bool,
}

#[derive(Clone)]
pub struct Plan {
    revision: u64,
    pub changes: Vec<Change>,
    pub skipped: usize,
}

impl Plan {
    pub fn count(&self) -> usize {
        self.changes
            .iter()
            .filter(|c| c.selected)
            .map(|c| c.spans.len())
            .sum()
    }
}

// Use the same case folding as the highlight layer. Never match only a part
// of a Unicode character expansion or split an extended grapheme cluster.
fn edits(
    value: &str,
    indices: &[usize],
    targets: &BTreeMap<usize, usize>,
    term: &Term,
    replacement: &str,
) -> Result<Option<(String, Vec<Span>)>> {
    let bytes: Vec<_> = value
        .char_indices()
        .map(|(i, _)| i)
        .chain([value.len()])
        .collect();
    let boundaries: Vec<_> = value
        .grapheme_indices(true)
        .map(|(i, _)| i)
        .chain([value.len()])
        .collect();
    let mut position = 0;
    let mut spans = Vec::new();
    let mut next = String::new();
    for hit in term.matches_in(value.chars()) {
        let Some(&start) = indices.get(hit.anchor) else {
            continue;
        };
        if targets
            .get(&start)
            .is_none_or(|end| indices.get(hit.end) != Some(end))
        {
            continue;
        }
        let (a, b) = (bytes[hit.anchor], bytes[hit.end + 1]);
        if a < position
            || boundaries.binary_search(&a).is_err()
            || boundaries.binary_search(&b).is_err()
            || !term.equals(&value[a..b])
            || &value[a..b] == replacement
        {
            continue;
        }
        ensure!(
            next.len()
                .saturating_add(replacement.len())
                .saturating_add(a - position)
                .saturating_add((spans.len() + 1) * size_of::<Span>())
                <= MAX_REVIEW,
            "取代文字過長，請縮短或分批處理"
        );
        next.push_str(&value[position..a]);
        spans.push(Span {
            before: a..b,
            after: next.len()..next.len() + replacement.len(),
        });
        next.push_str(replacement);
        position = b;
    }
    if spans.is_empty() {
        return Ok(None);
    }
    next.push_str(&value[position..]);
    if next.trim().is_empty() || next == value {
        return Ok(None);
    }
    Ok(Some((next, spans)))
}

const MAX_REVIEW: usize = 16 * 1024 * 1024;
const STALE: &str = "原文已變更，請重新搜尋並預覽";

impl Options {
    pub(super) fn plan(&self, doc: &Document<'_>, job: &Job) -> Result<Plan> {
        ensure!(doc.access.copy && doc.access.edit, "此文件禁止取代文字");
        ensure!(
            !self.pages.is_empty() && self.pages.windows(2).all(|w| w[0].0 < w[1].0),
            STALE
        );
        ensure!(
            self.within
                .is_none_or(|at| self.pages.len() == 1 && at < self.pages[0].1),
            STALE
        );
        ensure!(
            !self.query.trim().is_empty() && !self.replacement.chars().any(char::is_control),
            "請使用單行文字"
        );
        let mut plan = Plan {
            revision: doc.revision,
            changes: Vec::new(),
            skipped: 0,
        };
        let term = self.filters.term(&self.query);
        let mut size = 0;
        for &(index, expected) in &self.pages {
            job.start_page(index)?;
            let page = doc.pdf.pages().get(index)?;
            let text = page.text()?;
            let (value, raw): (String, Vec<_>) = characters(&page, &text.chars())
                .map(|(ch, glyph)| (ch, glyph.index()))
                .unzip();
            let found = term.matches_in(value.chars());
            plan.skipped += if self.within.is_some() { 1 } else { expected };
            // Bounded text can omit cropped words or combine characters. A
            // different ordinal could change the wrong occurrence.
            if found.len() != expected {
                continue;
            }
            let targets: BTreeMap<_, _> = found
                .iter()
                .enumerate()
                .filter(|(i, _)| self.within.is_none_or(|n| n == *i))
                .map(|(_, sel)| (raw[sel.anchor], raw[sel.end]))
                .collect();
            for (object, item) in page.objects().iter().enumerate() {
                job.check()?;
                let Some(line) = item.as_text_object() else {
                    continue;
                };
                let before = text.for_object(line);
                if before.contains(['\r', '\n'])
                    || !term.occurs_in(&before)
                    || Line::read(&item).is_none()
                {
                    continue;
                }
                let visible = viewport_bounds(&page, item.bounds()?.to_rect())?;
                let viewport = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
                if !visible.is_positive() || !viewport.contains_rect(visible) {
                    continue;
                }
                let owned = text.chars_for_object(line)?;
                let (actual, indices): (String, Vec<_>) = owned
                    .iter()
                    .filter_map(|ch| Some((ch.unicode_char()?, ch.index())))
                    .unzip();
                if !placed_text::same_run(&actual, &before) {
                    continue;
                }
                if let Some((after, spans)) =
                    edits(&before, &indices, &targets, &term, &self.replacement)?
                {
                    size += before.len()
                        + after.len()
                        + size_of::<Change>()
                        + spans.len() * size_of::<Span>();
                    ensure!(size <= MAX_REVIEW, "預覽內容超過 16 MiB，請分頁處理");
                    plan.skipped = plan.skipped.checked_sub(spans.len()).context(STALE)?;
                    plan.changes.push(Change {
                        page: index,
                        object,
                        before,
                        after,
                        spans,
                        selected: true,
                    });
                }
            }
        }
        job.check()?;
        Ok(plan)
    }
}

impl Plan {
    pub(super) fn apply<'a>(
        &self,
        doc: &mut Document<'a>,
        engine: &'a Pdfium,
        job: &Job,
    ) -> Result<()> {
        ensure!(self.revision == doc.revision, STALE);
        ensure!(doc.access.edit && doc.access.copy, "此文件禁止取代文字");
        ensure!(self.count() > 0, "請選擇要取代的文字");
        job.check()?;
        let original = doc.snapshot()?;
        let mut groups = BTreeMap::<i32, BTreeMap<usize, &Change>>::new();
        for change in self.changes.iter().filter(|c| c.selected) {
            ensure!(
                groups
                    .entry(change.page)
                    .or_default()
                    .insert(change.object, change)
                    .is_none(),
                STALE
            );
        }
        let working = engine.load_pdf_from_byte_slice(&original.bytes, None)?;
        for (&index, changes) in &groups {
            job.start_page(index)?;
            let mut page = working.pages().get(index)?;
            {
                let text = page.text()?;
                for (&object, change) in changes {
                    job.check()?;
                    let item = page.objects().get(object)?;
                    ensure!(
                        Line::read(&item).is_some()
                            && text.for_object(item.as_text_object().context(STALE)?)
                                == change.before,
                        STALE
                    );
                }
            }
            for (&object, change) in changes {
                job.check()?;
                page.objects()
                    .get(object)?
                    .as_text_object_mut()
                    .context(STALE)?
                    .set_text(&change.after)
                    .with_context(|| format!("第 {} 頁無法使用原字型取代文字", index + 1))?;
            }
            page.regenerate_content()?;
        }
        job.check()?;
        let bytes = Source::new(working.save_to_bytes()?);
        drop(working);
        ensure!(bytes.len() <= HISTORY_BYTES, "編輯結果超過 128 MiB");
        let reopened = bytes.open(engine, None)?;
        ensure!(reopened.pages().len() == doc.pdf.pages().len(), STALE);
        for (&index, changes) in &groups {
            job.check()?;
            let old = doc.pdf.pages().get(index)?;
            let new = reopened.pages().get(index)?;
            verify_page(&old, &new, changes, job)
                .with_context(|| format!("第 {} 頁無法安全取代，文件未更改", index + 1))?;
        }
        job.check()?;
        doc.commit(reopened, bytes, original);
        Ok(())
    }
}

fn verify_page(
    before: &PdfPage<'_>,
    after: &PdfPage<'_>,
    changes: &BTreeMap<usize, &Change>,
    job: &Job,
) -> Result<()> {
    let old = before.text()?;
    let new = after.text()?;
    let msg = "無法保留相鄰內容";
    ensure!(
        before.objects().len() == after.objects().len()
            && before.annotations().len() == after.annotations().len(),
        msg
    );
    let viewport = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
    let mut occupied: Vec<(Rect, Rect)> = vec![];
    for (i, item) in before.objects().iter().enumerate() {
        job.check()?;
        let revised = after.objects().get(i)?;
        ensure!(item.object_type() == revised.object_type(), msg);
        let Some(line) = item.as_text_object() else {
            continue;
        };
        let actual = new.for_object(revised.as_text_object().context(msg)?);
        let Some(change) = changes.get(&i) else {
            ensure!(placed_text::same_run(&old.for_object(line), &actual), msg);
            continue;
        };
        ensure!(
            placed_text::same_run(&change.after, &actual),
            "原字型缺少所需字元，請逐行編輯並選擇本機字型"
        );
        let original = Line::read(&item).context(STALE)?;
        ensure!(
            Line::read(&revised).is_some_and(|n| original.same_style_and_position(&n)),
            "無法保留原字型、顏色或位置"
        );
        let was = viewport_bounds(before, item.bounds()?.to_rect())?;
        let now = viewport_bounds(after, revised.bounds()?.to_rect())?;
        ensure!(
            now.is_positive() && viewport.contains_rect(now),
            "替換文字超出頁面，請縮短或改用段落編輯"
        );
        placed_text::paragraph::check_space(before, after, i, 1, 1)?;
        // Also catch two growing runs that meet in a previously empty gap.
        for &(prev, current) in &occupied {
            let overlap = current.intersect(now);
            if overlap.width() * after.width().value > 0.5
                && overlap.height() * after.height().value > 0.5
            {
                ensure!(
                    prev.intersect(was).expand(0.0001).contains_rect(overlap),
                    "取代後的文字會重疊"
                );
            }
        }
        occupied.push((was, now));
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn substitutions_respect_character_boundaries_and_recorded_glyph_owners() -> Result<()> {
    let local = |s: &str, raw: &[usize], a, b, term: &str, repl: &str| {
        Ok::<_, anyhow::Error>(
            edits(
                s,
                raw,
                &[(a, b)].into(),
                &SearchOptions::default().term(term),
                repl,
            )?
            .map(|(value, spans)| (value, spans.len())),
        )
    };
    assert_eq!(
        local(
            "Monday / Monday",
            &(0..15).collect::<Vec<_>>(),
            9,
            14,
            "monday",
            "Friday"
        )?,
        Some(("Monday / Friday".into(), 1))
    );
    assert_eq!(
        local("甲乙甲", &[9, 10, 11], 11, 11, "甲", "丙")?,
        Some(("甲乙丙".into(), 1))
    );
    assert!(local("A\u{301}B", &[0, 1, 2], 0, 0, "a", "X")?.is_none());
    assert!(local("İB", &[0, 1], 0, 0, "i", "X")?.is_none());
    assert!(local("test", &[3, 4, 5, 6], 3, 6, "test", "")?.is_none());
    assert!(local("AB", &[3, 4], 3, 9, "ab", "X")?.is_none());
    let (value, spans) = edits(
        "甲乙甲",
        &[9, 10, 11],
        &[(9, 9), (11, 11)].into(),
        &SearchOptions::default().term("甲"),
        "改好",
    )?
    .unwrap();
    assert_eq!(value, "改好乙改好");
    assert_eq!(spans[1].before, 6..9);
    assert_eq!(spans[1].after, 9..15);
    Ok(())
}

#[cfg(test)]
fn verify_filtered_replacements(engine: &Engine) -> Result<()> {
    let mut pdf = engine.create_new_pdf()?;
    let font = pdf.fonts_mut().helvetica();
    let original = ["Cat Cats scatter cat CAT Cat", "Cat walk Catapult cat"];
    for value in original {
        let mut page = pdf.pages_mut().create_page_at_end(PdfPagePaperSize::a4())?;
        page.objects_mut().create_text_object(
            PdfPoints::new(54.),
            PdfPoints::new(725.),
            value,
            font,
            PdfPoints::new(16.),
        )?;
    }
    let mut doc = Document::new(pdf, None);
    if let Some(out) = std::env::var_os("RDF_VERIFY_FIND") {
        doc.save(&PathBuf::from(out).join("Filters.pdf"))?;
    }
    for (match_case, whole_word, counts) in [
        (false, false, [6, 3]),
        (true, false, [3, 2]),
        (false, true, [4, 2]),
        (true, true, [2, 1]),
    ] {
        let filters = SearchOptions {
            match_case,
            whole_word,
        };
        let mut query = Query {
            options: filters,
            ..Query::new("Cat")
        };
        let mut pages = Vec::new();
        for (page, count) in counts.into_iter().enumerate() {
            let hits = doc
                .search_index
                .batch(&doc.pdf, &mut query, std::time::Duration::ZERO);
            assert_eq!(hits.len(), 1);
            assert_eq!((hits[0].page, hits[0].count), (page as i32, count));
            let layer = text_layer(&doc.pdf, page as i32)?;
            let marks = layer.find(&filters.term("Cat"));
            assert_eq!(marks.len(), count);
            for mark in marks {
                assert!(filters.term("Cat").equals(&layer.copied_text(mark)));
            }
            pages.push((page as i32, count));
        }
        assert!(query.next.is_none());
        let mut options = Options {
            query: "Cat".into(),
            filters,
            replacement: "Dog".into(),
            pages,
            within: None,
        };
        let plan = options.plan(&doc, &Job::default())?;
        assert_eq!((plan.count(), plan.skipped), (counts.into_iter().sum(), 0));
        if match_case && whole_word {
            options.pages = vec![(0, 6)];
            let skipped = options.plan(&doc, &Job::default())?;
            assert_eq!((skipped.count(), skipped.skipped), (0, 6));
            for (pages, within, expected) in [
                (
                    vec![(0, 2)],
                    Some(1),
                    ["Cat Cats scatter cat CAT Dog", original[1]],
                ),
                (
                    vec![(0, 2)],
                    None,
                    ["Dog Cats scatter cat CAT Dog", original[1]],
                ),
                (
                    vec![(0, 2), (1, 1)],
                    None,
                    ["Dog Cats scatter cat CAT Dog", "Dog walk Catapult cat"],
                ),
            ] {
                options.pages = pages;
                options.within = within;
                let changes = options.plan(&doc, &Job::default())?;
                changes.apply(&mut doc, engine, &Job::default())?;
                for (page, value) in expected.into_iter().enumerate() {
                    assert_eq!(visible_text(&doc.pdf.pages().get(page as i32)?)?, value);
                }
                doc.restore(engine, true)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn verify_replacements(engine: &Engine) -> Result<()> {
    verify_filtered_replacements(engine)?;
    let mut pdf = engine.create_new_pdf()?;
    let font = pdf.fonts_mut().helvetica();
    let strong = pdf.fonts_mut().helvetica_bold();
    for i in 0..3 {
        let mut page = pdf.pages_mut().create_page_at_end(PdfPagePaperSize::a4())?;
        for (x, y, value, face) in [
            (58., 734., "Work schedule", strong),
            (
                58.,
                638.,
                if i == 1 {
                    "Tuesday at 15:00"
                } else {
                    "Monday at 09:00 / Monday at 15:00"
                },
                font,
            ),
            (
                58.,
                526.,
                if i == 1 {
                    "Return on Tuesday."
                } else {
                    "Return on Monday."
                },
                font,
            ),
            (
                58.,
                382.,
                if i == 1 {
                    "Tuesday notes"
                } else {
                    "MONDAY notes"
                },
                strong,
            ),
            (375., 526., "East pier", strong),
        ] {
            let mut run = page.objects_mut().create_text_object(
                PdfPoints::new(x),
                PdfPoints::new(y),
                value,
                face,
                PdfPoints::new(16.),
            )?;
            run.set_fill_color(PdfColor::new(14, 51, 101, 255))?;
        }
    }
    let tmp = tempfile::tempdir()?;
    let original = tmp.path().join("Original.pdf");
    save_pdf(&pdf, &original)?;
    drop(pdf);
    let mut doc = open(engine, original.clone())?;
    let output = std::env::var_os("RDF_VERIFY_FIND").map(PathBuf::from);
    let save = |doc: &Document<'_>, name: &str| -> Result<()> {
        if let Some(out) = output.as_ref() {
            doc.save(&out.join(format!("{name}.pdf")))?;
        }
        Ok(())
    };
    let count = |doc: &Document<'_>, term: &str| {
        search(&doc.pdf, term)
            .iter()
            .map(|m| m.count)
            .sum::<usize>()
    };
    save(&doc, "Before")?;
    let all = || Options {
        query: "monday".into(),
        filters: SearchOptions::default(),
        replacement: "Friday".into(),
        pages: vec![(0, 4), (2, 4)],
        within: None,
    };
    let prepare = |doc: &Document<'_>, options: Options| options.plan(doc, &Job::default());
    assert_eq!(count(&doc, "monday"), 8);
    let selected = Options {
        pages: vec![(0, 4)],
        within: Some(1),
        ..all()
    };
    let Event::Replacements(plan) = doc.handle(
        engine,
        Request::ReviewReplacements(selected, Job::default()),
    )?
    else {
        unreachable!()
    };
    assert_eq!((plan.count(), plan.skipped), (1, 0));
    assert_eq!(plan.changes[0].after, "Monday at 09:00 / Friday at 15:00");
    assert!(!doc.info().dirty && doc.undo.is_empty());
    doc.handle(
        engine,
        Request::Edit(0, Edit::ReplaceMatches(plan, Job::default())),
    )?;
    assert_eq!((count(&doc, "monday"), count(&doc, "friday")), (7, 1));
    save(&doc, "One")?;
    doc.restore(engine, true)?;
    assert_eq!(count(&doc, "monday"), 8);
    let one_page = prepare(
        &doc,
        Options {
            pages: vec![(2, 4)],
            ..all()
        },
    )?;
    assert_eq!(one_page.count(), 4);
    one_page.apply(&mut doc, engine, &Job::default())?;
    assert_eq!(search(&doc.pdf, "friday")[0].page, 2);
    save(&doc, "OnePage")?;
    doc.restore(engine, true)?;
    let mut subset = prepare(&doc, all())?;
    assert_eq!(
        (subset.count(), subset.skipped, subset.changes.len()),
        (8, 0, 6)
    );
    subset.changes[1].selected = false;
    subset.apply(&mut doc, engine, &Job::default())?;
    assert_eq!((count(&doc, "monday"), count(&doc, "friday")), (1, 7));
    save(&doc, "Subset")?;
    assert!(subset.apply(&mut doc, engine, &Job::default()).is_err());
    doc.restore(engine, true)?;
    let all_changes = prepare(&doc, all())?;
    let cancelled = Job::default();
    cancelled.cancel();
    assert!(all_changes.apply(&mut doc, engine, &cancelled).is_err());
    assert!(all().plan(&doc, &cancelled).is_err());
    let mut conflict = all_changes.clone();
    // Fail on the second changed page, after the first page was written.
    conflict.changes.last_mut().unwrap().after = "outside the page ".repeat(14);
    assert!(conflict.apply(&mut doc, engine, &Job::default()).is_err());
    assert_eq!(count(&doc, "Monday"), 8);
    assert!(!doc.info().dirty && doc.undo.is_empty());
    let forbidden = prepare(
        &doc,
        Options {
            replacement: "星期五".into(),
            ..all()
        },
    )?;
    assert!(forbidden.apply(&mut doc, engine, &Job::default()).is_err());
    assert_eq!(count(&doc, "Monday"), 8);
    doc.access.copy = false;
    assert!(prepare(&doc, all()).is_err());
    assert!(
        all_changes
            .apply(&mut doc, engine, &Job::default())
            .is_err()
    );
    doc.access.copy = true;
    doc.access.edit = false;
    assert!(prepare(&doc, all()).is_err());
    assert!(
        all_changes
            .apply(&mut doc, engine, &Job::default())
            .is_err()
    );
    doc.access.edit = true;
    all_changes.apply(&mut doc, engine, &Job::default())?;
    assert_eq!(
        (doc.undo.len(), count(&doc, "monday"), count(&doc, "friday")),
        (1, 0, 8)
    );
    doc.restore(engine, true)?;
    assert_eq!((count(&doc, "Monday"), doc.undo.len()), (8, 0));
    doc.restore(engine, false)?;
    save(&doc, "All")?;
    let path = tmp.path().join("After.pdf");
    doc.save(&path)?;
    let reopened = open(engine, path)?;
    assert_eq!(
        (
            count(&reopened, "friday"),
            count(&reopened, "Tuesday"),
            count(&reopened, "East pier")
        ),
        (8, 3, 3)
    );
    assert_eq!(count(&open(engine, original.clone())?, "Monday"), 8);

    // Text can be present in the search layer but absent from the displayed page.
    // Add two more matches alongside the four ordinary ones on the same page.
    let guarded = tmp.path().join("ProtectedRuns.pdf");
    let mut fixture = lopdf::Document::load(&original)?;
    let page = fixture.get_pages()[&1];
    let name = fixture.get_page_fonts(page)?.into_keys().next().unwrap();
    let font = std::str::from_utf8(&name)?;
    let mut content = fixture.get_page_content(page);
    let extra = format!(
        "\nq 54 200 35 32 re W n BT /{font} 16 Tf 58 204 Td (Monday clipped) Tj ET Q\n\
         q BT /{font} 16 Tf 3 Tr 58 124 Td (Monday invisible) Tj ET Q\n"
    );
    content.extend_from_slice(extra.as_bytes());
    let contents = fixture.add_object(lopdf::Stream::new(lopdf::Dictionary::new(), content));
    fixture.get_dictionary_mut(page)?.set("Contents", contents);
    fixture.save(&guarded)?;
    let mut limited = open(engine, guarded)?;
    save(&limited, "Limited")?;
    assert_eq!(
        count(&limited, "Monday"),
        10,
        "{:?}",
        limited.pdf.pages().get(0)?.text()?.all()
    );
    let partial = prepare(
        &limited,
        Options {
            pages: vec![(0, 6)],
            ..all()
        },
    )?;
    assert_eq!((partial.count(), partial.skipped), (4, 2));
    partial.apply(&mut limited, engine, &Job::default())?;
    assert_eq!(
        (count(&limited, "Monday"), count(&limited, "Friday")),
        (6, 4)
    );
    save(&limited, "LimitedAfter")?;

    if cfg!(windows) && Path::new("C:/Windows/Fonts/msjh.ttc").exists() {
        let mut chinese = open(engine, original)?;
        chinese.edit(
            engine,
            0,
            Edit::Text {
                position: PagePosition { x: 0.10, y: 0.73 },
                text: "星期一到東碼頭，星期五到西碼頭。".into(),
                style: placed_text::Style {
                    size: 17.,
                    bold: false,
                    color: [14, 51, 101],
                },
            },
        )?;
        save(&chinese, "Chinese")?;
        let correction = prepare(
            &chinese,
            Options {
                pages: vec![(0, 1)],
                query: "星期一".into(),
                filters: SearchOptions::default(),
                replacement: "星期五".into(),
                within: None,
            },
        )?;
        assert_eq!((correction.count(), correction.skipped), (1, 0));
        correction.apply(&mut chinese, engine, &Job::default())?;
        assert_eq!(
            (count(&chinese, "星期一"), count(&chinese, "星期五")),
            (0, 2)
        );
        save(&chinese, "ChineseAfter")?;
        let file = tmp.path().join("Chinese.pdf");
        chinese.save(&file)?;
        assert_eq!(count(&open(engine, file)?, "星期五"), 2);
        chinese.restore(engine, true)?;
        assert_eq!(count(&chinese, "星期一"), 1);
    }
    Ok(())
}
