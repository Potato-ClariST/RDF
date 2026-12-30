use super::*;
use crate::app::interaction_tests::reader;
use operation::{Candidate, Detail, Sample, Skipped};

fn synthetic() -> Box<Preview> {
    let parts = ["中央", "左上", "右上", "左下", "右下"]
        .map(|name| Detail {
            name,
            before: ColorImage::filled([320, 180], Color32::LIGHT_BLUE),
            after: ColorImage::filled([320, 180], Color32::BLUE),
        })
        .into_iter()
        .collect();
    Box::new(Preview {
        options: Options::default(),
        before: 2_097_152,
        after: 1_048_576,
        changed: 4,
        skipped: Skipped {
            shared: 1,
            masks: 2,
            ..Default::default()
        },
        sample: Some(Sample {
            page: 0,
            original: [1440, 900],
            reduced: [900, 563],
            parts,
        }),
        candidate: Some(Candidate::for_dialog_test()),
    })
}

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
fn original_and_candidate_fit_both_themes_and_require_fresh_options() {
    for (size, theme) in [
        (vec2(620., 470.), ThemePreference::Light),
        (vec2(1280., 850.), ThemePreference::Dark),
    ] {
        let (mut doc, requests) = reader();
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
        doc.tools.optimize = Some(Box::default());
        doc.optimization_reply(Ok(Reply::Preview(synthetic())));
        assert!(doc.tools.modal());
        let out = settle(&mut doc);
        for label in [
            "最佳化圖片",
            "150 DPI",
            "目前文件  2.00 MiB",
            "預計副本  1.00 MiB",
            "減少 50.0%",
            "第 1 頁 · 局部比較",
            "原圖 · 1440 × 900 px",
            "最佳化 · 900 × 563 px",
            "更新預覽",
            "另存副本…",
            "關閉",
        ] {
            position(&out, label, screen);
        }
        let tree = out.platform_output.accesskit_update.as_ref().unwrap();
        assert!(
            tree.nodes
                .iter()
                .any(|(_, n)| n.label() == Some("目標解析度 · 150 DPI"))
        );
        click(&mut doc, position(&out, "右下", screen));
        let dialog = doc.tools.optimize.as_mut().unwrap();
        assert_eq!(dialog.selected, 4);
        assert_eq!(dialog.textures.as_ref().unwrap().0, 4);
        dialog.options.quality = 60;
        assert!(dialog.current().is_none());
        let stale = settle(&mut doc);
        position(&stale, "設定已變更，請更新預覽", screen);
        let waiting = click(&mut doc, position(&stale, "更新預覽", screen));
        let Ok(Request::Optimize(Task::Preview { options, job, .. })) = requests.try_recv() else {
            panic!("no refresh request")
        };
        assert_eq!(options.quality, 60);
        assert!(doc.busy);
        position(&waiting, "取消", screen);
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
        // A preview delivered after cancellation cannot resurrect the dialog.
        doc.optimization_reply(Ok(Reply::Preview(synthetic())));
        assert!(!doc.busy && !doc.tools.modal());
        assert!(doc.status.contains("已取消"));
        assert!(requests.try_recv().is_err());
    }
}

#[test]
fn no_gain_and_failed_save_do_not_write_or_hide_the_current_pdf() {
    let (mut doc, requests) = reader();
    let mut p = synthetic();
    p.candidate = None;
    p.sample = None;
    p.changed = 0;
    p.after = p.before;
    let mut dialog = Dialog {
        preview: Some(p),
        ..Default::default()
    };
    doc.start_optimization(&mut dialog, true);
    assert!(requests.try_recv().is_err());
    dialog.preview = Some(synthetic());
    dialog.options.dpi = 72;
    doc.start_optimization(&mut dialog, true);
    assert!(requests.try_recv().is_err());
    doc.tools.optimize = Some(Box::new(dialog));
    doc.optimization_reply(Err(anyhow::anyhow!("請為副本選擇新的檔名")));
    assert_eq!(
        doc.tools.optimize.as_ref().unwrap().message.as_deref(),
        Some("請為副本選擇新的檔名")
    );
    assert!(doc.info.is_some());
    assert!(!doc.busy);
    doc.optimization_reply(Ok(Reply::Saved("Copy.pdf".into())));
    let done = doc.tools.optimize.as_ref().unwrap();
    assert!(done.preview.is_none() && done.textures.is_none());
    assert_eq!(
        done.saved.as_ref().map(|(p, _, _)| p.as_path()),
        Some(std::path::Path::new("Copy.pdf"))
    );
    assert!(doc.pending_open.is_empty());
}
