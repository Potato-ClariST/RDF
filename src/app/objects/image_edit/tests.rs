//! In-memory egui checks only. No file picker or PDF worker is started.
use super::*;
use crate::app::interaction_tests::reader;

fn key(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn pointer(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn label(out: &FullOutput, text: &str, size: Vec2) -> Pos2 {
    let screen = Rect::from_min_size(Pos2::ZERO, size);
    out.shapes
        .iter()
        .find_map(|shape| {
            let Shape::Text(t) = &shape.shape else {
                return None;
            };
            let bounds = t.visual_bounding_rect();
            (t.galley.text() == text
                && shape.clip_rect.contains_rect(bounds)
                && screen.contains_rect(bounds))
            .then(|| bounds.center())
        })
        .unwrap_or_else(|| panic!("{text} missing or clipped at {size:?}"))
}

#[test]
fn crop_preview_is_reachable_and_commits_once() {
    for (size, theme) in [
        (vec2(620., 470.), ThemePreference::Light),
        (vec2(1280., 850.), ThemePreference::Dark),
    ] {
        let ctx = Context::default();
        appearance::configure(&ctx);
        appearance::apply(&ctx, theme);
        let (mut app, requests) = reader();
        let item = Item {
            index: 2,
            kind: Kind::Image,
            bounds: Rect::from_min_max(pos2(0.1, 0.2), pos2(0.8, 0.7)),
        };
        app.page_text.insert(
            0,
            Some(PageText {
                size: vec2(600., 800.),
                objects: vec![item],
                links: vec![],
                pictures: vec![],
                glyphs: vec![],
                tilted: vec![],
                runs: vec![],
                annotations: vec![],
                fields: vec![],
            }),
        );
        app.editing = true;
        app.set_tool(PageTool::Object);
        app.object_tool.select_image(item);
        let frame = |app: &mut Reader, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    app.editor(ctx);
                    app.dialogs(ctx);
                },
            )
        };
        let click = |app: &mut Reader, p| {
            frame(app, vec![Event::PointerMoved(p), pointer(p, true)]);
            frame(app, vec![pointer(p, false)]);
        };
        frame(&mut app, vec![]);
        assert!(matches!(requests.try_recv(),Ok(Request::InspectPicture(0,i)) if i==item));
        app.object_tool.picture_access(1, item, None);
        let locked = frame(&mut app, vec![]);
        click(&mut app, label(&locked, "裁切圖片", size));
        assert!(requests.try_recv().is_err());
        app.object_tool
            .picture_access(0, item, Some("保留簽名".into()));
        let marked = frame(&mut app, vec![]);
        label(&marked, "保留簽名", size);
        assert!(requests.try_recv().is_err());
        app.object_tool.picture_access(0, item, None);
        frame(&mut app, vec![]);
        let controls = frame(&mut app, vec![]);
        label(&controls, "替換圖片…", size);
        click(&mut app, label(&controls, "裁切圖片", size));
        assert!(matches!(requests.try_recv(),Ok(Request::PreparePicture(0,i,None)) if i==item));
        let preview = || ColorImage::filled([120, 80], Color32::BLUE);
        app.receive_picture(&ctx, Draft::synthetic(item, false), preview());
        let tex = app.object_tool.picture.as_ref().unwrap().texture.id();
        frame(&mut app, vec![]);
        let out = frame(&mut app, vec![]);
        label(&out, "套用裁切", size);
        label(&out, "取消", size);
        let image = out
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Mesh(m) if m.texture_id == tex => Some(shape.shape.visual_bounding_rect()),
                _ => None,
            })
            .expect("image preview");
        let point = |x, y| image.min + vec2(x, y) * image.size();
        let drag = |app: &mut Reader, a, b| {
            frame(app, vec![Event::PointerMoved(a), pointer(a, true)]);
            frame(app, vec![Event::PointerMoved(b)]);
            frame(app, vec![pointer(b, false)]);
        };
        frame(&mut app, vec![key(Key::Enter)]);
        assert!(app.object_tool.picture.is_some());
        drag(&mut app, point(0.75, 0.8), point(0.25, 0.2));
        let area = app.object_tool.picture.as_ref().unwrap().crop;
        assert!((area.min - pos2(0.25, 0.2)).length() < 0.02, "{area:?}");
        assert!((area.max - pos2(0.75, 0.8)).length() < 0.02);
        drag(&mut app, point(0.5, 0.5), point(0.6, 0.6));
        let area = app.object_tool.picture.as_ref().unwrap().crop;
        assert!((area.center() - pos2(0.6, 0.6)).length() < 0.02);
        let out = frame(&mut app, vec![]);
        click(&mut app, label(&out, "重設", size));
        assert_eq!(app.object_tool.picture.as_ref().unwrap().crop, FULL);
        drag(&mut app, point(0., 0.5), point(0.5, 0.5));
        assert!(requests.try_recv().is_err());
        frame(&mut app, vec![key(Key::Enter)]);
        let Request::Edit(0, Edit::ModifyPicture(_, crop)) = requests.try_recv().unwrap() else {
            panic!("expected one crop")
        };
        assert!((crop.left() - 0.5).abs() < 0.02 && crop.max == FULL.max);
        assert!(requests.try_recv().is_err());
        assert!(app.object_tool.picture.is_none());
        app.busy = false;
        app.receive_picture(&ctx, Draft::synthetic(item, true), preview());
        frame(&mut app, vec![]);
        let out = frame(&mut app, vec![]);
        label(&out, "套用替換", size);
        frame(&mut app, vec![key(Key::Escape)]);
        assert!(app.object_tool.picture.is_none() && requests.try_recv().is_err());
    }
}

#[test]
fn crop_handle_limits_and_minimum_source_pixel() {
    let area = Rect::from_min_max(pos2(0.3, 0.4), pos2(0.75, 0.8));
    let min = vec2(1. / 120., 1. / 80.);
    for y in -1..=1 {
        for x in -1..=1 {
            let mode = if x == 0 && y == 0 {
                Handle::Move
            } else {
                Handle::Size(x, y)
            };
            let drag = CropDrag {
                before: area,
                start: area.center(),
                handle: mode,
            };
            for end in [Pos2::ZERO, pos2(1., 1.), pos2(0., 1.), pos2(1., 0.)] {
                let result = drag.update(end, min);
                assert!(FULL.expand(0.00001).contains_rect(result));
                assert!((result.size() - min).min_elem() >= -0.00001);
            }
        }
    }
}
