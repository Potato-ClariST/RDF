use super::*;
use crate::signature::Revision;

fn point(out: &FullOutput, screen: Rect, label: &str) -> Pos2 {
    out.shapes
        .iter()
        .find_map(|shape| {
            if let Shape::Text(text) = &shape.shape
                && text.galley.text() == label
            {
                let bounds = text.visual_bounding_rect();
                assert!(
                    screen.contains_rect(bounds)
                        && shape.clip_rect.expand(1.).contains_rect(bounds),
                    "clipped {label} {bounds:?}"
                );
                Some(bounds.center())
            } else {
                None
            }
        })
        .unwrap_or_else(|| panic!("missing {label}"))
}

#[test]
fn compact_and_wide_signature_report_has_revision_revocation_and_keyboard_exit() {
    for (size, theme, copy) in [
        (vec2(620., 470.), ThemePreference::Dark, false),
        (vec2(1280., 850.), ThemePreference::Light, true),
    ] {
        let ctx = Context::default();
        ctx.set_fonts(crate::fonts::load());
        ctx.enable_accesskit();
        crate::appearance::configure(&ctx);
        crate::appearance::apply(&ctx, theme);
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        let chain = Chain {
            path: vec![],
            problems: vec![],
            status: 0,
            policy: 0,
            revocation: Revocation::Offline,
        };
        let identity = Identity {
            name: "RDF Demo S. Chen".into(),
            current: true,
            chain_ok: chain.trusted(),
            chain,
            digest: "SHA-256",
            timestamp: Evidence::Missing,
            historical: false,
        };
        let reports = [Report {
            identity: Some(identity),
            complete: false,
            message: "簽署版本完整，後續版本未受此簽章涵蓋".into(),
            revision: Some(Revision {
                format: "adbe.pkcs7.detached".into(),
                covered: 35_579,
                total: 69_196,
                xref: 35_100,
                newer: true,
            }),
        }];
        let draw = |events: Vec<Event>| {
            let mut closed = false;
            let out = ctx.run(
                RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    closed = show(ctx, &reports, copy, Palette::current(ctx));
                },
            );
            (out, closed)
        };
        for _ in 0..3 {
            draw(vec![]);
        }
        let (out, closed) = draw(vec![]);
        assert!(!closed);
        for label in [
            "數位簽章驗證",
            "離線驗證",
            "簽署版本",
            "RDF Demo S. Chen",
            "憑證信任",
            "撤銷狀態",
            "未知，離線無法更新撤銷資料",
            "時間戳記",
            "驗證基準",
            "關閉",
        ] {
            point(&out, screen, label);
        }
        let at = point(&out, screen, "簽章與憑證鏈詳細資料");
        let click = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        draw(vec![Event::PointerMoved(at), click(true)]);
        draw(vec![click(false)]);
        let (out, _) = draw(vec![]);
        point(&out, screen, "關閉");
        let (_, closed) = draw(vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        assert!(closed);
    }
}

struct ReportView {
    ctx: Context,
    screen: Rect,
    copy: bool,
}

impl ReportView {
    fn new(size: Vec2, theme: ThemePreference, copy: bool) -> Self {
        let ctx = Context::default();
        ctx.set_fonts(crate::fonts::load());
        ctx.enable_accesskit();
        crate::appearance::configure(&ctx);
        crate::appearance::apply(&ctx, theme);
        Self {
            ctx,
            screen: Rect::from_min_size(Pos2::ZERO, size),
            copy,
        }
    }

    fn draw(&self, reports: &[Report], events: Vec<Event>) -> (FullOutput, bool) {
        let mut closed = false;
        let out = self.ctx.run(
            RawInput {
                screen_rect: Some(self.screen),
                events,
                ..Default::default()
            },
            |ctx| closed = show(ctx, reports, self.copy, Palette::current(ctx)),
        );
        (out, closed)
    }

    fn settle(&self, reports: &[Report]) -> FullOutput {
        for _ in 0..10 {
            self.draw(reports, vec![]);
        }
        let out = self.draw(reports, vec![]).0;
        point(&out, self.screen, "數位簽章驗證");
        point(&out, self.screen, "關閉");
        out
    }

    fn key(&self, reports: &[Report], key: Key) -> bool {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        self.draw(reports, vec![event(true), event(false)]).1
    }
}

fn long_report() -> Vec<Report> {
    (0..6)
        .map(|n| Report {
            identity: Some(Identity {
                name: format!("{n} {}", "審核人員".repeat(29)),
                current: true,
                chain_ok: false,
                chain: Chain {
                    path: vec![],
                    problems: vec!["缺少簽發者憑證，信任鏈不完整"],
                    status: 65536,
                    policy: 0,
                    revocation: Revocation::Unknown,
                },
                digest: "SHA-256",
                timestamp: Evidence::Missing,
                historical: false,
            }),
            complete: false,
            message: format!("核對第 {} 個版本", n + 1),
            revision: Some(Revision {
                format: "adbe.pkcs7.detached".into(),
                covered: 100_000 * (n + 1),
                total: 1_500_000,
                xref: 35_100,
                newer: true,
            }),
        })
        .collect()
}

#[test]
fn paged_keys_can_reach_both_ends_of_long_reports() {
    let reports = long_report();
    for (size, theme, copy) in [
        (vec2(620., 470.), ThemePreference::Dark, false),
        (vec2(720., 560.), ThemePreference::Light, true),
        (vec2(1280., 850.), ThemePreference::Dark, true),
    ] {
        let view = ReportView::new(size, theme, copy);
        let first = "簽章 1　核對第 1 個版本";
        let last = "簽章 6　核對第 6 個版本";
        let out = view.settle(&reports);
        point(&out, view.screen, first);
        point(
            &out,
            view.screen,
            &reports[0].identity.as_ref().unwrap().name,
        );
        view.key(&reports, Key::End);
        point(&view.settle(&reports), view.screen, last);
        view.key(&reports, Key::Home);
        point(&view.settle(&reports), view.screen, first);
        view.key(&reports, Key::PageDown);
        let down = view.settle(&reports);
        assert!(!down.shapes.iter().any(|s| matches!(&s.shape,
            Shape::Text(t) if t.galley.text() == first && s.clip_rect.intersects(t.visual_bounding_rect())
        )));
        view.key(&reports, Key::PageUp);
        point(&view.settle(&reports), view.screen, first);
    }
}

#[test]
fn reopened_report_starts_with_the_first_signature() {
    let reports = long_report();
    let view = ReportView::new(vec2(620., 470.), ThemePreference::Light, true);
    let out = view.settle(&reports);
    let first = "簽章 1　核對第 1 個版本";
    let at = point(&out, view.screen, first);
    view.draw(
        &reports,
        vec![
            Event::PointerMoved(at),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., -800.),
                modifiers: Modifiers::NONE,
            },
        ],
    );
    let scrolled = view.settle(&reports);
    assert!(!scrolled.shapes.iter().any(|s| matches!(&s.shape,
        Shape::Text(t) if t.galley.text() == first && s.clip_rect.intersects(t.visual_bounding_rect())
    )));
    assert!(view.key(&reports, Key::Escape));
    let _ = view.ctx.run(RawInput::default(), |_| {});
    point(&view.settle(&long_report()), view.screen, first);
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn offline_signature_details_and_selection_obey_copy_permission() -> anyhow::Result<()> {
    let Some(reports) = crate::signature::verification::example("Timestamped")? else {
        return Ok(());
    };
    let signer = reports[0].identity.as_ref().unwrap();
    let Evidence::Attached(stamp) = &signer.timestamp else {
        panic!("missing attached timestamp");
    };
    for (size, copy) in [(vec2(620., 470.), false), (vec2(720., 560.), true)] {
        let view = ReportView::new(size, ThemePreference::Dark, copy);
        let out = view.settle(&reports);
        point(&out, view.screen, "Windows 不信任根憑證");
        point(&out, view.screen, "目前系統時間");
        let at = point(&out, view.screen, "簽章與憑證鏈詳細資料");
        view.draw(&reports, vec![Event::PointerMoved(at), button(at, true)]);
        view.draw(&reports, vec![button(at, false)]);
        view.settle(&reports);
        view.key(&reports, Key::PageDown);
        let out = view.settle(&reports);
        let fingerprint = &signer.chain.path[0].fingerprint;
        point(&out, view.screen, fingerprint);
        let bounds = out
            .shapes
            .iter()
            .find_map(|s| {
                if let Shape::Text(t) = &s.shape
                    && t.galley.text() == fingerprint
                {
                    Some(t.visual_bounding_rect())
                } else {
                    None
                }
            })
            .unwrap();
        let start = bounds.min + vec2(2., 7.);
        let end = bounds.min + vec2(154., 7.);
        view.draw(
            &reports,
            vec![Event::PointerMoved(start), button(start, true)],
        );
        view.draw(&reports, vec![Event::PointerMoved(end)]);
        view.draw(&reports, vec![button(end, false)]);
        // Inspect egui's in-memory command only. No integration or OS clipboard.
        let copied = view.draw(&reports, vec![Event::Copy]).0;
        assert_eq!(
            copied.platform_output.commands.iter().any(|c| matches!(c,
                OutputCommand::CopyText(s) if s.len() > 5 && fingerprint.contains(s.trim())
            )),
            copy
        );
        view.key(&reports, Key::End);
        let out = view.settle(&reports);
        let at = point(&out, view.screen, "時間戳機構詳細資料");
        view.draw(&reports, vec![Event::PointerMoved(at), button(at, true)]);
        view.draw(&reports, vec![button(at, false)]);
        view.settle(&reports);
        view.key(&reports, Key::End);
        let out = view.settle(&reports);
        point(
            &out,
            view.screen,
            &stamp.chain.path.last().unwrap().fingerprint,
        );
        assert!(view.key(&reports, Key::Escape));
    }
    Ok(())
}

#[test]
fn unsupported_and_invalid_signatures_never_display_a_verified_identity() -> anyhow::Result<()> {
    for name in ["Unsupported", "Changed"] {
        let Some(reports) = crate::signature::verification::example(name)? else {
            return Ok(());
        };
        let view = ReportView::new(vec2(620., 470.), ThemePreference::Light, true);
        let out = view.settle(&reports);
        point(&out, view.screen, "聲稱範圍");
        point(&out, view.screen, "未能驗證，請勿依賴這個簽章。");
        point(
            &out,
            view.screen,
            &format!("簽章 1　{}", reports[0].message),
        );
        assert!(!out.shapes.iter().any(|s| matches!(&s.shape,
            Shape::Text(t) if matches!(t.galley.text(), "憑證名稱"|"Windows 信任鏈通過")
        )));
    }
    Ok(())
}
