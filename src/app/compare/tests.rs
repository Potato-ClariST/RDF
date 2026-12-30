use super::*;
use crate::pdf::compare::sample_reply;

mod chooser;

#[test]
fn dropping_one_or_two_pdfs_keeps_the_original_and_rejects_partial_replacements() {
    let file = |name: &str| egui::DroppedFile {
        path: Some(name.into()),
        ..Default::default()
    };
    let mut dialog = Dialog::default();
    dialog.dropped(&[file("One.PDF")]).unwrap();
    dialog.dropped(&[file("Two.pdf")]).unwrap();
    assert_eq!(
        dialog.paths,
        [Some("One.PDF".into()), Some("Two.pdf".into())]
    );
    dialog.dropped(&[file("Third.pdf")]).unwrap();
    assert_eq!(
        dialog.paths,
        [Some("One.PDF".into()), Some("Third.pdf".into())]
    );
    let old = dialog.paths.clone();
    for files in [
        vec![file("Bad.docx")],
        vec![file("Other.pdf"), egui::DroppedFile::default()],
        vec![file("A.pdf"), file("B.pdf"), file("C.pdf")],
    ] {
        assert!(dialog.dropped(&files).is_err());
        assert_eq!(dialog.paths, old);
    }
    dialog.dropped(&[file("A.pdf"), file("B.pdf")]).unwrap();
    assert_eq!(dialog.paths, [Some("A.pdf".into()), Some("B.pdf".into())]);
}

fn key(key: Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn visible(out: &FullOutput, label: &str) -> Pos2 {
    out.shapes
        .iter()
        .find_map(|shape| {
            if let Shape::Text(text) = &shape.shape
                && text.galley.text() == label
                && shape.clip_rect.contains_rect(text.visual_bounding_rect())
            {
                Some(text.visual_bounding_rect().center())
            } else {
                None
            }
        })
        .unwrap_or_else(|| panic!("clipped {label}"))
}

#[test]
fn compact_and_normal_dialogs_keep_review_actions_visible_and_cancel_safely() {
    for (theme, size) in [
        (Theme::Light, vec2(620., 470.)),
        (Theme::Dark, vec2(620., 470.)),
        (Theme::Dark, vec2(1280., 850.)),
    ] {
        let (mut reader, requests) = crate::app::interaction_tests::reader();
        let ctx = Context::default();
        appearance::configure(&ctx);
        ctx.set_theme(theme);
        let draw = |reader: &mut Reader, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    events,
                    ..Default::default()
                },
                |ctx| reader.tools_dialogs(ctx),
            )
        };
        reader.tools.compare = Some(Dialog::default());
        draw(&mut reader, vec![]);
        let output = draw(&mut reader, vec![]);
        for label in ["選擇原檔…", "選擇新檔…", "交換兩檔", "取消", "開始比較"]
        {
            visible(&output, label);
        }
        reader.compare_reply(&ctx, sample_reply());
        draw(&mut reader, vec![]);
        draw(&mut reader, vec![]);
        let output = draw(&mut reader, vec![]);
        for label in [
            "上一項",
            "下一項",
            "找待覆核",
            "已覆核",
            "另存報告…",
            "調整配對…",
            "關閉",
            "原來金額 [240]",
            "修訂金額 [245]",
        ] {
            visible(&output, label);
        }
        let next = visible(&output, "下一項");
        let mut plain = sample_reply();
        if let Reply::View { index, .. } = &mut plain {
            *index = 1;
        }
        reader.compare_reply(&ctx, plain);
        draw(&mut reader, vec![]);
        let unchanged = draw(&mut reader, vec![]);
        visible(&unchanged, "點選頁面可同步放大");
        assert!(next.distance(visible(&unchanged, "下一項")) <= 1.);
        reader.tools.compare.as_mut().unwrap().all = false;
        reader.compare_reply(&ctx, sample_reply());
        draw(&mut reader, vec![]);
        let output = draw(&mut reader, vec![]);
        let point = visible(&output, "調整配對…");
        draw(&mut reader, vec![egui::Event::PointerMoved(point)]);
        for pressed in [true, false] {
            draw(
                &mut reader,
                vec![egui::Event::PointerButton {
                    pos: point,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
        let output = draw(&mut reader, vec![]);
        visible(&output, "返回");
        visible(&output, "套用");
        draw(&mut reader, vec![key(Key::Escape)]);
        assert!(
            reader
                .tools
                .compare
                .as_ref()
                .unwrap()
                .view
                .as_ref()
                .unwrap()
                .correction
                .is_none()
        );
        draw(&mut reader, vec![key(Key::ArrowRight)]);
        let Request::Compare(Task::Show { job, index, .. }) = requests.try_recv().unwrap() else {
            unreachable!()
        };
        assert_eq!(index, 2, "skip the unchanged middle page");
        assert!(reader.busy);
        draw(&mut reader, vec![key(Key::Escape)]);
        assert!(job.cancelled());
        reader.busy = false;
        reader.compare_stopped();
        assert_eq!(
            reader
                .tools
                .compare
                .as_ref()
                .unwrap()
                .view
                .as_ref()
                .unwrap()
                .index,
            0
        );
        draw(&mut reader, vec![key(Key::Escape)]);
        assert!(reader.tools.compare.is_none());
    }
}
