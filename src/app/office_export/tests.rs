use super::*;
use crate::app::interaction_tests::reader;

fn position(out: &FullOutput, label: &str, screen: Rect) -> Pos2 {
    out.shapes
        .iter()
        .find_map(|s| {
            if let Shape::Text(t) = &s.shape
                && t.galley.text() == label
            {
                let rect = t.visual_bounding_rect();
                assert!(
                    screen.contains_rect(rect) && s.clip_rect.expand(1.).contains_rect(rect),
                    "{label} {rect:?} clipped by {:?}",
                    s.clip_rect
                );
                Some(rect.center())
            } else {
                None
            }
        })
        .unwrap_or_else(|| panic!("missing {label}"))
}

#[test]
fn validate_page_ranges_before_requesting_work() {
    let mut dialog = Dialog::default();
    assert_eq!(dialog.options(3).unwrap().pages, vec![0, 1, 2]);
    assert!(dialog.options(0).is_err());
    assert!(dialog.options(i32::MAX).is_err());
    dialog.ranges = "2, 1-3".into();
    assert!(dialog.options(4).is_err());
    dialog.ranges = "4, 1-2".into();
    assert_eq!(dialog.options(4).unwrap().pages, vec![3, 0, 1]);
}

#[test]
fn preview_page_navigation_format_invalidation_and_escape() {
    for (size, theme) in [
        (vec2(620., 470.), ThemePreference::Light),
        (vec2(1280., 850.), ThemePreference::Dark),
    ] {
        let (mut doc, requests) = reader();
        doc.info.as_mut().unwrap().pages = 2;
        let ctx = Context::default();
        ctx.set_fonts(crate::fonts::load());
        ctx.enable_accesskit();
        appearance::configure(&ctx);
        appearance::apply(&ctx, theme);
        ctx.style_mut(|style| style.animation_time = 0.);
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        let frame = |doc: &mut Reader, events: Vec<Event>| {
            ctx.run(
                RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| doc.dialogs(ctx),
            )
        };
        let settle = |doc: &mut Reader| {
            frame(doc, vec![]);
            frame(doc, vec![]);
            frame(doc, vec![])
        };
        let click = |doc: &mut Reader, pos: Pos2| {
            let mouse = |pressed| Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            };
            frame(doc, vec![Event::PointerMoved(pos), mouse(true)]);
            frame(doc, vec![mouse(false)]);
            settle(doc)
        };
        doc.tools.office_export = Some(Box::default());
        doc.office_export_reply(Ok(Reply::Preview(Preview::for_dialog_test())));
        assert!(doc.tools.modal());
        let out = settle(&mut doc);
        for label in [
            "匯出至 Office",
            "Excel",
            "PowerPoint",
            "目前頁面",
            "下一頁",
            "另存副本…",
            "取消",
            "原第 1 頁 · 1 個文字段落 · 0 個表格儲存格 · 1 張圖片",
            "城市與海岸",
        ] {
            position(&out, label, screen);
        }
        let next = click(&mut doc, position(&out, "下一頁", screen));
        for control in ["下一頁", "另存副本…"] {
            let first = position(&out, control, screen);
            let second = position(&next, control, screen);
            assert!(
                (first.y - second.y).abs() < 1.,
                "{control} moved from {first:?} to {second:?}"
            );
        }
        position(&next, "掃描或純圖片頁，已保留影像，未執行 OCR。", screen);
        assert_eq!(doc.tools.office_export.as_ref().unwrap().selected, 1);
        let changed = click(&mut doc, position(&next, "Excel", screen));
        assert!(doc.tools.office_export.as_ref().unwrap().preview.is_none());
        let waiting = click(&mut doc, position(&changed, "建立預覽", screen));
        let Ok(Request::OfficeExport(Task::Preview { options, job })) = requests.try_recv() else {
            panic!("preview missing")
        };
        assert_eq!(options.format, Format::Excel);
        assert!(doc.busy);
        position(&waiting, "取消匯出", screen);
        frame(
            &mut doc,
            vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(job.cancelled());
        doc.office_export_reply(Ok(Reply::Preview(Preview::for_dialog_test())));
        assert!(!doc.busy && !doc.tools.modal());
        assert!(doc.status.contains("已取消"));
        assert!(requests.try_recv().is_err());

        doc.tools.office_export = Some(Box::default());
        doc.office_export_reply(Ok(Reply::Preview(Preview::for_dialog_test())));
        doc.tools.office_export.as_mut().unwrap().ranges = "1-2".to_owned();
        settle(&mut doc);
        for (key, selected) in [
            (Key::ArrowRight, 1),
            (Key::ArrowRight, 1),
            (Key::ArrowLeft, 0),
        ] {
            frame(
                &mut doc,
                vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
            );
            assert_eq!(doc.tools.office_export.as_ref().unwrap().selected, selected);
        }
        doc.office_export_reply(Ok(Reply::Saved(
            PathBuf::from("example").join("sample.docx"),
        )));
        assert_eq!(doc.status, "已另存 Office 副本 · sample.docx");
        let out = settle(&mut doc);
        for label in ["已匯出 Word 副本", "sample.docx", "完成", "PowerPoint"] {
            position(&out, label, screen);
        }
        let changed = click(&mut doc, position(&out, "Excel", screen));
        let dialog = doc.tools.office_export.as_ref().unwrap();
        assert!(dialog.saved.is_none() && dialog.preview.is_none());
        assert_eq!(dialog.format, Format::Excel);
        assert_eq!(dialog.ranges, "1-2");
        position(&changed, "建立預覽", screen);
        assert!(requests.try_recv().is_err());
    }
}
