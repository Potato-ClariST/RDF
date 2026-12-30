//! Opt-in, single-worker measurements against scripts/performance_fixture.py.
//! Always time the data path that serves a real request and check its output.
use super::*;
use std::{hint::black_box, time::Instant};

#[test]
#[ignore = "requires RDF_BENCH_PDF and a release build, run separately from other PDFium tests"]
fn measure_document_workflow() -> Result<()> {
    let path = PathBuf::from(std::env::var_os("RDF_BENCH_PDF").context("set RDF_BENCH_PDF")?);
    let engine = bind()?;
    let folder = tempfile::tempdir()?;
    let repeats = 7;
    // Measure the same batched handler the window uses, including the last
    // batch. The first result metric excludes display and event queue time.
    fn find<'a>(engine: &'a Engine, doc: &mut Document<'a>, term: &str) -> Result<(usize, f64)> {
        let start = Instant::now();
        let mut query = Query::new(term);
        let mut count = 0;
        let mut first = None;
        loop {
            let Event::Matches(progress, hits) = doc.handle(engine, Request::Search(query))? else {
                anyhow::bail!("missing hits")
            };
            if !hits.is_empty() && first.is_none() {
                first = Some(start.elapsed().as_secs_f64() * 1000.);
            }
            count += hits.iter().map(|hit| hit.count).sum::<usize>();
            if progress.next.is_none() {
                break;
            }
            query = progress;
        }
        Ok((count, first.unwrap_or_default()))
    }
    let mut rows = std::collections::BTreeMap::<&str, Vec<f64>>::new();
    for run in 0..=repeats {
        macro_rules! timed {
            ($label:literal, $expr:expr) => {{
                let start = Instant::now();
                let result = black_box($expr);
                let ms = start.elapsed().as_secs_f64() * 1000.0;
                if run != 0 {
                    rows.entry($label).or_default().push(ms);
                }
                result
            }};
        }
        {
            let mut cold = open(&engine, path.clone())?;
            let event = timed!("cold_page_sizes", cold.handle(&engine, Request::PageSizes)?);
            assert!(matches!(event, Event::PageSizes(sizes) if sizes.len()==270));
        }
        {
            // Account for the work done while Ctrl+F is open as well as
            // latency after Enter. Do not warm the separate cold-search case.
            let mut doc = open(&engine, path.clone())?;
            timed!(
                "prepare_search",
                while doc.search_index.prepare_next(&doc.pdf) {}
            );
            assert_eq!(doc.search_index.prepared(), 270);
            assert_eq!(
                timed!("prepared_query", find(&engine, &mut doc, "Review ledger")?).0,
                270
            );
        }
        let mut doc = timed!("open", open(&engine, path.clone())?);
        assert_eq!(doc.info().pages, 270);
        let event = timed!("annotated_text", doc.handle(&engine, Request::ReadText(0))?);
        let Event::TextLayer(0, Ok(layer)) = event else {
            anyhow::bail!("missing first page");
        };
        assert_eq!(layer.annotations.len(), 1);
        assert!(layer.glyphs.len() > 1000);
        let event = timed!("plain_text", doc.handle(&engine, Request::ReadText(1))?);
        assert!(matches!(event, Event::TextLayer(1, Ok(layer)) if layer.glyphs.len()>1000));
        let event = timed!("page_sizes", doc.handle(&engine, Request::PageSizes)?);
        assert!(matches!(event, Event::PageSizes(sizes) if sizes.len()==270));
        let mut render = |page, width| -> Result<()> {
            let Event::Drawn(_, Ok(image)) =
                doc.handle(&engine, Request::Draw(Render { page, width }))?
            else {
                anyhow::bail!("render failed")
            };
            assert_eq!(image.width(), width as usize);
            assert!(image.height() > 100);
            Ok(())
        };
        timed!("draw_page", render(0, 1280)?);
        timed!("draw_zoom", render(0, 2816)?);
        timed!("draw_image", render(19, 1280)?);
        timed!(
            "thumbnails_8",
            for idx in 0..8 {
                render(idx, 176)?;
            }
        );
        let (count, first) = timed!("first_query", find(&engine, &mut doc, "Review ledger")?);
        assert_eq!(count, 270);
        if run != 0 {
            rows.entry("first_results").or_default().push(first);
        }
        assert_eq!(
            timed!("next_query", find(&engine, &mut doc, "FR-0174")?).0,
            1
        );
        assert_eq!(
            timed!("repeat_query", find(&engine, &mut doc, "FR-0174")?).0,
            1
        );
        assert_eq!(
            timed!("absent_query", find(&engine, &mut doc, "FR-9999")?).0,
            0
        );
        timed!(
            "rotate",
            doc.handle(&engine, Request::Edit(1, Edit::Rotate))?
        );
        assert!(doc.info().dirty);
        timed!("undo", doc.handle(&engine, Request::Undo)?);
        assert!(!doc.info().dirty);
        timed!("redo", doc.handle(&engine, Request::Redo)?);
        assert!(doc.info().dirty);
        let out = folder.path().join(format!("trial-{run}.pdf"));
        timed!("save", doc.handle(&engine, Request::Save(out.clone()))?);
        let copy = open(&engine, out)?;
        let page = copy.pdf.pages().get(1)?;
        assert!(page.width() > page.height());
        assert_eq!(copy.info().pages, 270);
        eprintln!("measurement pass {run} / {repeats}");
    }
    for (name, mut values) in rows {
        values.sort_by(f64::total_cmp);
        println!(
            "RDF_PERF {name} {:.5} {values:.4?}",
            values[values.len() / 2]
        );
    }
    Ok(())
}

/// Compare a batch of independent single-page files against extracting the
/// same pages one at a time. Use the synthetic Atlas.pdf made by
/// scripts/verify_organizer.py --prepare-stress. No file writes are timed.
#[test]
#[ignore = "requires RDF_BENCH_SPLIT and an optimized build"]
fn measure_split_workflow() -> Result<()> {
    let path = std::env::var_os("RDF_BENCH_SPLIT").context("set RDF_BENCH_SPLIT")?;
    let bytes = std::fs::read(path)?;
    let count = lopdf::Document::load_mem(&bytes)?.page_iter().count();
    ensure!(count == 1600, "expected the 1,600-page synthetic benchmark");
    let mut times = Vec::new();
    let mut batch = Vec::with_capacity(count);
    for _ in 0..3 {
        batch.clear();
        let start = Instant::now();
        let parsed = parts::Split::new(&bytes)?;
        for i in 0..count {
            batch.push(black_box(parsed.extract(i..i + 1)?));
        }
        times.push(start.elapsed().as_secs_f64() * 1000.);
    }
    times.sort_by(f64::total_cmp);
    let start = Instant::now();
    for (n, item) in batch.iter().enumerate() {
        let single = parts::extract(&bytes, n as i32, n as i32)?;
        ensure!(*item == single, "document differed on page {}", n + 1);
    }
    let separate = start.elapsed().as_secs_f64() * 1000.;
    let total = batch.iter().map(Vec::len).sum::<usize>();
    println!(
        "RDF_SPLIT {count} outputs, {total} bytes, separate {separate:.3} ms, batch {times:.3?} ms"
    );
    Ok(())
}
