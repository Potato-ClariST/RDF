//! Synthetic UI only. No native dialog, profile creation or child process.
use super::*;
use crate::app::interaction_tests::reader;

fn key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn frame(
    app: &mut Reader,
    ctx: &Context,
    size: Vec2,
    events: Vec<Event>,
    drop: bool,
) -> FullOutput {
    ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            dropped_files: if drop {
                vec![DroppedFile {
                    path: Some(PathBuf::from(r"C:\Synthetic\sample.pdf")),
                    ..Default::default()
                }]
            } else {
                vec![]
            },
            ..Default::default()
        },
        |ctx| {
            app.restricted_screen(ctx);
        },
    )
}

fn visible(frame: &FullOutput, text: &str, size: Vec2) {
    let screen = Rect::from_min_size(Pos2::ZERO, size);
    let drawn = frame.shapes.iter().any(|shape| {
        let Shape::Text(label) = &shape.shape else {
            return false;
        };
        let bounds = label.visual_bounding_rect();
        label.galley.text() == text
            && shape.clip_rect.contains_rect(bounds)
            && screen.contains_rect(bounds)
    });
    assert!(drawn, "{text} missing or clipped at {size:?}");
}

#[test]
fn home_entry_is_visible_at_minimum_window() {
    let size = vec2(620., 470.);
    let ctx = Context::default();
    appearance::configure(&ctx);
    let (mut app, requests) = reader();
    app.info = None;
    let out = ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            ..Default::default()
        },
        |ctx| app.toolbar(ctx),
    );
    visible(&out, "受限制閱覽…", size);
    assert!(requests.try_recv().is_err());
}

#[test]
fn shrinking_from_fit_starts_at_the_displayed_scale_on_high_dpi() {
    let ctx = Context::default();
    let texture = ctx.load_texture(
        "synthetic",
        ColorImage::filled([200, 100], Color32::BLUE),
        TextureOptions::LINEAR,
    );
    let mut viewer = Viewer {
        sheet: Some(Sheet {
            view: View {
                page: 0,
                width: 200,
                height: 100,
                zoom: 0,
            },
            texture,
            percent: 100.,
        }),
        ..Default::default()
    };
    viewer.zoom_by(0.8, 2.);
    assert_eq!(viewer.zoom, 40);
    viewer.zoom_by(1.25, 2.);
    assert_eq!(viewer.zoom, 50);
    let sheet = viewer.sheet.as_mut().unwrap();
    assert_eq!(sheet.display_size(2.), vec2(100., 50.));
    sheet.view.zoom = 400;
    assert_eq!(sheet.display_size(2.), vec2(800., 400.));
    sheet.percent = 0.01;
    assert!(sheet.display_size(2.).max_elem() <= 65536.);
}

#[test]
fn unconfirmed_selection_and_errors_bypass_normal_open() {
    for size in [vec2(620., 470.), vec2(1280., 850.)] {
        let ctx = Context::default();
        appearance::configure(&ctx);
        let (mut app, requests) = reader();
        app.info.as_mut().unwrap().dirty = true;
        app.restricted = Some(Viewer::default());
        frame(&mut app, &ctx, size, vec![], true);
        let out = frame(
            &mut app,
            &ctx,
            size,
            vec![key(Key::S, Modifiers::COMMAND)],
            false,
        );
        for text in ["受限制閱覽", "選擇檔案…", "同意並受限制閱覽", "結束閱覽"]
        {
            visible(&out, text, size);
        }
        let view = app.restricted.as_ref().unwrap();
        assert!(view.session.is_none() && view.selection.is_some());
        assert!(app.pending_open.is_empty() && requests.try_recv().is_err());
        let (session, _, events) = Session::fake();
        app.restricted = Some(Viewer {
            session: Some(session),
            ..Default::default()
        });
        events
            .send(Update::Ended(Err(anyhow::anyhow!("模擬失敗"))))
            .unwrap();
        let out = frame(&mut app, &ctx, size, vec![], false);
        visible(&out, "文件未以一般模式開啟。", size);
        assert!(app.restricted.as_ref().unwrap().selection.is_none());
        frame(
            &mut app,
            &ctx,
            size,
            vec![key(Key::Escape, Modifiers::NONE)],
            false,
        );
        assert!(app.restricted.is_none() && app.dirty());
        assert!(app.pending_open.is_empty() && requests.try_recv().is_err());
    }
}

#[test]
fn navigation_zoom_cancel_and_stale_frames_stay_within_the_isolated_view() {
    let size = vec2(620., 470.);
    let ctx = Context::default();
    appearance::configure(&ctx);
    let (mut app, requests) = reader();
    app.info.as_mut().unwrap().dirty = true;
    let (session, views, updates) = Session::fake();
    app.restricted = Some(Viewer {
        session: Some(session),
        ..Default::default()
    });
    ctx.enable_accesskit();
    updates.send(Update::Opened(3)).unwrap();
    let out = frame(&mut app, &ctx, size, vec![], false);
    for label in ["上一頁", "下一頁", "結束閱覽", "整頁"] {
        visible(&out, label, size);
    }
    let tree = out.platform_output.accesskit_update.unwrap();
    for name in ["縮小", "放大", "縮放比例", "頁碼"] {
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.label() == Some(name)),
            "Missing UIA name for {name}"
        );
    }
    let first = views.try_recv().unwrap();
    assert_eq!(first.page, 0);
    assert_eq!(first.zoom, 0);
    frame(
        &mut app,
        &ctx,
        size,
        vec![key(Key::PageDown, Modifiers::NONE)],
        false,
    );
    assert!(views.try_recv().is_err());
    let raster = || Raster {
        image: ColorImage::filled([2, 2], Color32::BLUE),
        density: 5000,
    };
    updates.send(Update::Image(first, raster())).unwrap();
    frame(&mut app, &ctx, size, vec![], false);
    assert!(app.restricted.as_ref().unwrap().sheet.is_none());
    let next = views.try_recv().unwrap();
    assert_eq!(next.page, 1);
    updates.send(Update::Image(next, raster())).unwrap();
    frame(&mut app, &ctx, size, vec![Event::Zoom(1.25)], false);
    let zoomed = views.try_recv().unwrap();
    assert_eq!(zoomed.zoom, 63);
    updates.send(Update::Image(zoomed, raster())).unwrap();
    frame(
        &mut app,
        &ctx,
        size,
        vec![
            key(Key::S, Modifiers::COMMAND),
            key(Key::P, Modifiers::COMMAND),
        ],
        false,
    );
    assert!(app.restricted.as_ref().unwrap().sheet.is_some());
    frame(
        &mut app,
        &ctx,
        size,
        vec![key(Key::Escape, Modifiers::NONE)],
        false,
    );
    assert!(app.restricted.as_ref().unwrap().closing);
    assert!(matches!(
        views.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Disconnected)
    ));
    updates.send(Update::Ended(Ok(()))).unwrap();
    frame(&mut app, &ctx, size, vec![], false);
    assert!(app.restricted.is_none());
    assert!(requests.try_recv().is_err() && app.pending_open.is_empty());
    assert!(app.dirty() && app.page == 0);
}

#[test]
fn accessible_zoom_closes_and_allows_page_turns() {
    let size = vec2(620., 470.);
    let ctx = Context::default();
    ctx.enable_accesskit();
    appearance::configure(&ctx);
    let (mut doc, _requests) = reader();
    let (session, _views, updates) = Session::fake();
    doc.restricted = Some(Viewer {
        session: Some(session),
        ..Default::default()
    });
    updates.send(Update::Opened(3)).unwrap();
    let click = |frame: &FullOutput, name: &str| {
        let tree = frame.platform_output.accesskit_update.as_ref().unwrap();
        let (target, _) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(name))
            .unwrap_or_else(|| panic!("Expected {name}"));
        Event::AccessKitActionRequest(accesskit::ActionRequest {
            target: *target,
            action: accesskit::Action::Click,
            data: None,
        })
    };
    let out = frame(&mut doc, &ctx, size, vec![], false);
    frame(&mut doc, &ctx, size, vec![click(&out, "縮放比例")], false);
    let out = frame(&mut doc, &ctx, size, vec![], false);
    visible(&out, "400%", size);
    frame(&mut doc, &ctx, size, vec![click(&out, "150%")], false);
    frame(&mut doc, &ctx, size, vec![], false);
    assert_eq!(doc.restricted.as_ref().unwrap().zoom, 150);
    assert!(!Popup::is_any_open(&ctx));
    frame(
        &mut doc,
        &ctx,
        size,
        vec![key(Key::PageDown, Modifiers::NONE)],
        false,
    );
    assert_eq!(doc.restricted.as_ref().unwrap().page, 1);
    frame(
        &mut doc,
        &ctx,
        size,
        vec![key(Key::PageUp, Modifiers::NONE)],
        false,
    );
    assert_eq!(doc.restricted.as_ref().unwrap().page, 0);
}
