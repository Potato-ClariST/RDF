//! CPU time to build the search sidebar, without a window, rasterizer or GPU.
use super::*;

#[test]
#[ignore = "run in a release build with --ignored --nocapture"]
fn measure_search_layout() {
    let (tx, _requests) = std::sync::mpsc::channel();
    let (events, rx) = std::sync::mpsc::channel();
    let mut reader = Reader::with_worker(Launch::default(), ThemePreference::Light, tx, rx);
    let ctx = Context::default();
    reader.panel = Panel::Search;
    reader.query = "Review ledger".to_owned();
    reader.info = Some(Info {
        backup: Default::default(),
        recovered: None,
        path: None,
        pages: 270,
        dirty: false,
        can_undo: false,
        can_redo: false,
        can_undo_move: false,
        can_redo_move: false,
        form_alert: None,
        access: Default::default(),
        outline: Vec::new(),
    });
    events
        .send(PdfEvent::Matches(
            pdf::Query::new(&reader.query),
            (0..270)
                .map(|page| Match {
                    page,
                    count: 1,
                    excerpt: format!("Review ledger / FR-{:04}", page + 1),
                })
                .collect(),
        ))
        .unwrap();
    reader.process_events(&ctx);
    assert_eq!(reader.results.as_ref().unwrap().len(), 270);
    let mut values = Vec::new();
    for trial in 0..8 {
        let start = Instant::now();
        for _ in 0..24 {
            let output = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 680.0))),
                    ..Default::default()
                },
                |ctx| {
                    reader.sidebar(ctx);
                },
            );
            assert!(!output.shapes.is_empty());
        }
        let ms = start.elapsed().as_secs_f64() * 1000.0 / 24.0;
        if trial != 0 {
            values.push(ms);
        }
    }
    values.sort_by(f64::total_cmp);
    println!(
        "RDF_PERF search_layout {:.5} {values:.4?}",
        values[values.len() / 2]
    );
}
