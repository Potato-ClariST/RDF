use super::*;
use crate::app::interaction_tests::reader;
use advanced::{Origin, Row};

fn find(out: &FullOutput, label: &str, screen: Rect) -> Pos2 {
    out.shapes
        .iter()
        .find_map(|shape| {
            if let Shape::Text(t) = &shape.shape
                && t.galley.text() == label
            {
                let rect = t.visual_bounding_rect();
                assert!(
                    screen.contains_rect(rect) && shape.clip_rect.expand(1.).contains_rect(rect),
                    "{label} clipped {rect:?} {:?}",
                    shape.clip_rect
                );
                Some(rect.center())
            } else {
                None
            }
        })
        .unwrap_or_else(|| panic!("missing {label}"))
}

fn visible_scroll_handles(out: &FullOutput, screen: Rect) -> usize {
    out.shapes
        .iter()
        .filter(|shape| {
            matches!(&shape.shape, Shape::Rect(r)
            if r.rect.right() > screen.right() - 32.
                && r.rect.width() == 4. && r.rect.height() >= 12. && r.fill.a() >= 128)
        })
        .count()
}

fn sample() -> Preview {
    let rows = ["Price", "Fee", "Total"]
        .iter()
        .enumerate()
        .map(|(i, name)| Row {
            id: i,
            origin: Origin::Box,
            kind: Kind::Text,
            selected: false,
            name: name.to_string(),
            bounds: Rect::from_min_size(pos2(0.2, 0.12 + i as f32 * 0.12), vec2(0.33, 0.045)),
            required: false,
            rule: Rule::default(),
            value: String::new(),
        })
        .collect();
    Preview {
        image: ColorImage::filled([600, 780], Color32::WHITE),
        plan: Plan {
            page: 0,
            revision: 4,
            size: vec2(600., 780.),
            rows,
            skipped: 0,
            scan: false,
            limited: false,
        },
    }
}

#[test]
fn select_reorder_apply_and_cancel_in_both_window_sizes() {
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
                |ctx| {
                    doc.form_alert_bar(ctx);
                    doc.dialogs(ctx);
                },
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
        doc.preview_form_rules(&ctx, sample());
        let out = settle(&mut doc);
        assert!(doc.dialog_open());
        assert_eq!(
            visible_scroll_handles(&out, screen),
            usize::from(size.x < 700.)
        );
        find(&out, "現有欄位 0 · 已勾選新增建議 0 / 3", screen);
        for label in [
            "進階表單",
            "檢查本頁",
            "全選建議",
            "上移",
            "下移",
            "加入",
            "套用欄位",
            "取消",
        ] {
            find(&out, label, screen);
        }
        if size.x < 700. {
            let preview = click(&mut doc, find(&out, "位置預覽", screen));
            assert!(doc.designer.advanced.as_ref().unwrap().preview_only);
            click(&mut doc, find(&preview, "位置預覽", screen));
        }
        let out = settle(&mut doc);
        let selected = click(&mut doc, find(&out, "全選建議", screen));
        find(&selected, "規則", screen);
        find(&selected, "現有欄位 0 · 已勾選新增建議 3 / 3", screen);
        let moved = click(&mut doc, find(&selected, "下移", screen));
        let dialog = doc.designer.advanced.as_ref().unwrap();
        assert_eq!(dialog.index, 1);
        assert_eq!(dialog.plan.rows[0].name, "Fee");
        assert_eq!(dialog.plan.rows[1].name, "Price");
        let required = click(&mut doc, find(&moved, "必填", screen));
        let report = click(&mut doc, find(&required, "檢查本頁", screen));
        find(&report, "Price · 必填欄位尚未填寫", screen);
        assert!(requests.try_recv().is_err());
        let editor = click(&mut doc, find(&report, "檢查本頁", screen));
        click(&mut doc, find(&editor, "套用欄位", screen));
        let Ok(Request::Edit(0, Edit::AdvancedForm(plan))) = requests.try_recv() else {
            panic!("no change submitted")
        };
        assert!(plan.rows[1].required);
        assert_eq!(plan.selected().count(), 3);
        doc.busy = false;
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
        assert!(doc.designer.advanced.is_none());

        // The last menu item used to clip at the bottom of the popup.
        // Keep the approved inputs when only the aggregation changes.
        let mut draft = sample();
        for row in &mut draft.plan.rows {
            row.selected = true;
        }
        draft.plan.rows[0].rule = Rule {
            mode: Mode::Sum,
            inputs: vec![1, 2],
            ..Default::default()
        };
        doc.preview_form_rules(&ctx, draft);
        let mut out = settle(&mut doc);
        let mut from = Mode::Sum;
        for mode in [Mode::Max, Mode::Min, Mode::Average, Mode::Plain] {
            // Click the combo, distinct from the matching row subtitle.
            let pos = out
                .shapes
                .iter()
                .find_map(|shape| {
                    if let Shape::Text(t) = &shape.shape
                        && t.galley.text() == from.label()
                        && t.visual_bounding_rect().center().x < screen.width() * 0.6
                    {
                        return Some(t.visual_bounding_rect().center());
                    }
                    None
                })
                .expect("current rule");
            let menu = click(&mut doc, pos);
            out = click(&mut doc, find(&menu, mode.label(), screen));
            let draft = doc.designer.advanced.as_ref().unwrap();
            let rule = &draft.plan.rows[0].rule;
            assert_eq!(rule.mode, mode);
            if mode.calculated() {
                assert_eq!(rule.inputs, [1, 2]);
            } else {
                assert!(rule.inputs.is_empty());
            }
            from = mode;
        }
        click(&mut doc, find(&out, "取消", screen));
        assert!(requests.try_recv().is_err());

        doc.info.as_mut().unwrap().form_alert = Some(advanced::Alert {
            page: 0,
            can_recalculate: true,
        });
        let warning = settle(&mut doc);
        find(&warning, "第 1 頁 · 表單計算結果已過期", screen);
        click(&mut doc, find(&warning, "核對並重算…", screen));
        assert!(matches!(requests.try_recv(), Ok(Request::InspectForm(0))));
        let mut stale = sample();
        for (row, value) in stale.plan.rows.iter_mut().zip(["47.25", "0.75", "42"]) {
            row.selected = true;
            row.origin = Origin::Existing {
                widgets: 1,
                owned: true,
            };
            row.value = value.into();
        }
        stale.plan.rows[2].rule = Rule {
            mode: Mode::Sum,
            inputs: vec![0, 1],
            ..Default::default()
        };
        doc.preview_form_rules(&ctx, stale);
        let out = settle(&mut doc);
        find(&out, "Total · 已存 42 → 應為 48", screen);
        assert!(requests.try_recv().is_err());
        click(&mut doc, find(&out, "重新計算", screen));
        let Ok(Request::Edit(0, Edit::AdvancedForm(plan))) = requests.try_recv() else {
            panic!("missing recalculation")
        };
        assert!(plan.needs_recalculation());
        assert!(requests.try_recv().is_err());
        let mut mixed = sample();
        for n in 3..7 {
            let mut row = mixed.plan.rows[0].clone();
            row.id = n;
            row.name = format!("Field {n}");
            row.bounds = row.bounds.translate(vec2(0., n as f32 * 0.12));
            mixed.plan.rows.push(row);
        }
        for r in &mut mixed.plan.rows[..6] {
            r.selected = true;
            r.origin = Origin::Existing {
                widgets: 1,
                owned: true,
            };
        }
        doc.info.as_mut().unwrap().form_alert = None;
        doc.preview_form_rules(&ctx, mixed);
        let out = settle(&mut doc);
        find(&out, "現有欄位 6 · 已勾選新增建議 0 / 1", screen);
        assert!(
            !out.shapes
                .iter()
                .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text().contains('✓')))
        );
        assert!(
            out.shapes
                .iter()
                .any(|s| matches!(&s.shape,Shape::Circle(c) if c.radius==8.))
        );
        let out = click(&mut doc, find(&out, "全選建議", screen));
        find(&out, "現有欄位 6 · 已勾選新增建議 1 / 1", screen);
        let out = click(&mut doc, find(&out, "清除建議選取", screen));
        find(&out, "現有欄位 6 · 已勾選新增建議 0 / 1", screen);
        assert_eq!(
            doc.designer
                .advanced
                .as_ref()
                .unwrap()
                .plan
                .selected()
                .count(),
            6
        );
        assert!(requests.try_recv().is_err());
    }
}

#[test]
fn form_badges_cannot_cover_text_or_collide_even_in_dense_rows() {
    let mut plan = sample().plan;
    plan.rows[0].name = "Name".into();
    plan.rows[1].name = "Reference".into();
    for size in [vec2(371., 520.), vec2(564., 274.), vec2(300., 168.)] {
        let rect = Rect::from_min_size(pos2(24., 58.), size);
        let (paper, radius, badges) = preview_layout(rect, &plan, 0);
        assert!(badges.iter().all(Option::is_some));
        for badge in badges.into_iter().flatten() {
            let bounds = Rect::from_center_size(badge, Vec2::splat(2. * radius));
            assert!(!paper.intersects(bounds) && rect.contains_rect(bounds));
        }
    }
    let template = plan.rows[0].clone();
    plan.rows = vec![template; 128];
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(320., 168.));
    let (paper, radius, badges) = preview_layout(rect, &plan, 127);
    assert!(badges[127].is_some());
    let visible: Vec<_> = badges.into_iter().flatten().collect();
    assert_eq!(visible.len(), 2);
    assert!(visible[0].distance(visible[1]) > radius * 2.);
    for badge in visible {
        let bounds = Rect::from_center_size(badge, Vec2::splat(2. * radius));
        assert!(!paper.intersects(bounds) && rect.contains_rect(bounds));
    }
}

#[test]
fn form_checkboxes_have_visible_borders_and_keep_tab_and_space_activation() {
    for theme in [ThemePreference::Light, ThemePreference::Dark] {
        let ctx = Context::default();
        ctx.set_fonts(crate::fonts::load());
        ctx.enable_accesskit();
        appearance::configure(&ctx);
        appearance::apply(&ctx, theme);
        let colors = Palette::current(&ctx);
        let mut checked = [false; 2];
        let mut draw = |focus: bool, key: Option<Key>, modifiers: Modifiers| {
            let mut events = vec![];
            if let Some(key) = key {
                for pressed in [true, false] {
                    events.push(Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers,
                    });
                }
            }
            let out = ctx.run(
                RawInput {
                    events,
                    modifiers,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        let first = form_checkbox(ui, true, &mut checked[0], "", colors);
                        if focus {
                            first.request_focus();
                        }
                        form_checkbox(ui, true, &mut checked[1], "必填", colors);
                    });
                },
            );
            (out, checked)
        };
        draw(false, None, Modifiers::NONE);
        let (out, _) = draw(false, None, Modifiers::NONE);
        let borders = out
            .shapes
            .iter()
            .filter(|s| {
                matches!(&s.shape,Shape::Rect(r)
            if r.stroke.width>=1.5 && r.stroke.color==colors.muted && r.fill==colors.surface)
            })
            .count();
        assert_eq!(borders, 2);
        draw(true, None, Modifiers::NONE);
        assert_eq!(
            draw(false, Some(Key::Space), Modifiers::NONE).1,
            [true, false]
        );
        draw(false, Some(Key::Tab), Modifiers::NONE);
        assert_eq!(
            draw(false, Some(Key::Space), Modifiers::NONE).1,
            [true, true]
        );
        draw(false, Some(Key::Tab), Modifiers::SHIFT);
        draw(false, None, Modifiers::NONE);
        assert_eq!(
            draw(false, Some(Key::Space), Modifiers::NONE).1,
            [false, true]
        );
    }
}

#[test]
fn undo_in_a_new_suggestion_does_not_restore_the_previous_suggestion_name() {
    let (mut doc, requests) = reader();
    let ctx = Context::default();
    ctx.set_fonts(crate::fonts::load());
    appearance::configure(&ctx);
    ctx.style_mut(|style| style.animation_time = 0.);
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280., 850.));
    let frame = |doc: &mut Reader, events| {
        ctx.run(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ctx| doc.dialogs(ctx),
        )
    };
    let click = |doc: &mut Reader, label| {
        let pos = find(&frame(doc, vec![]), label, screen);
        for pressed in [true, false] {
            frame(
                doc,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        pressed,
                        button: PointerButton::Primary,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
    };
    let key = |key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    };
    doc.preview_form_rules(&ctx, sample());
    for _ in 0..3 {
        frame(&mut doc, vec![]);
    }
    click(&mut doc, "Price");
    frame(&mut doc, vec![key(Key::A), Event::Text("Charge".into())]);
    assert_eq!(
        doc.designer.advanced.as_ref().unwrap().plan.rows[0].name,
        "Charge"
    );
    click(&mut doc, "+   Fee");
    click(&mut doc, "Fee");
    frame(&mut doc, vec![key(Key::Z)]);
    assert_eq!(
        doc.designer.advanced.as_ref().unwrap().plan.rows[1].name,
        "Fee"
    );
    click(&mut doc, "取消");
    let mut next = sample();
    next.plan.rows[0].name = "Rate".into();
    doc.preview_form_rules(&ctx, next);
    for _ in 0..3 {
        frame(&mut doc, vec![]);
    }
    click(&mut doc, "Rate");
    frame(&mut doc, vec![key(Key::Z)]);
    assert_eq!(
        doc.designer.advanced.as_ref().unwrap().plan.rows[0].name,
        "Rate"
    );
    click(&mut doc, "取消");
    assert!(requests.try_recv().is_err());
}

#[test]
fn blur_and_cancel_do_not_submit_or_transfer_undo_history_to_another_field() {
    let (mut doc, requests) = reader();
    let ctx = Context::default();
    ctx.set_fonts(crate::fonts::load());
    appearance::configure(&ctx);
    ctx.style_mut(|style| style.animation_time = 0.);
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(620., 470.));
    let frame = |doc: &mut Reader, focused, events| {
        ctx.run(
            RawInput {
                screen_rect: Some(screen),
                events,
                focused,
                ..Default::default()
            },
            |ctx| doc.dialogs(ctx),
        )
    };
    let key = |key| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    };
    let open = |doc: &mut Reader, widget, name: &str, value: &str| {
        doc.page_text.insert(
            0,
            Some(PageText {
                links: vec![],
                pictures: vec![],
                tilted: vec![],
                size: vec2(600., 800.),
                glyphs: vec![],
                runs: vec![],
                objects: vec![],
                annotations: vec![],
                fields: vec![FormField {
                    index: widget,
                    name: name.into(),
                    description: String::new(),
                    required: false,
                    bounds: Rect::from_min_size(pos2(0.2, 0.2), vec2(0.4, 0.06)),
                    value: FormValue::Text {
                        value: value.into(),
                        multiline: false,
                    },
                }],
            }),
        );
        doc.activate_form_field(&ctx, widget);
        for _ in 0..3 {
            frame(doc, true, vec![]);
        }
    };
    open(&mut doc, 2, "Price", "41.25");
    frame(&mut doc, true, vec![key(Key::A), Event::Text("500".into())]);
    frame(&mut doc, false, vec![Event::WindowFocused(false)]);
    assert!(requests.try_recv().is_err());
    assert_eq!(doc.draft.as_ref().unwrap().value, "500");
    let shown = frame(&mut doc, true, vec![Event::WindowFocused(true)]);
    let pos = find(&shown, "取消", screen);
    for pressed in [true, false] {
        frame(
            &mut doc,
            true,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }
    assert!(doc.draft.is_none());
    assert!(requests.try_recv().is_err());
    open(&mut doc, 1, "Fee", "0.75");
    frame(&mut doc, true, vec![key(Key::Z)]);
    assert_eq!(doc.draft.as_ref().unwrap().value, "0.75");
    frame(
        &mut doc,
        true,
        vec![key(Key::A), Event::Text("1.25".into())],
    );
    frame(&mut doc, true, vec![key(Key::Z)]);
    assert_eq!(doc.draft.as_ref().unwrap().value, "0.75");
    assert!(requests.try_recv().is_err());
}

#[test]
fn calculation_field_and_rule_stay_visible_while_scrolling_sources() {
    for theme in [ThemePreference::Light, ThemePreference::Dark] {
        // Minimum width, and both sides of the split preview threshold.
        // The embedded fallback has different label heights from Segoe UI.
        for (width, height, system) in [
            (620., 470.),
            (795., 470.),
            (796., 470.),
            (620., 563.),
            (796., 614.),
        ]
        .into_iter()
        .flat_map(|(w, h)| [(w, h, true), (w, h, false)])
        {
            let (mut doc, _requests) = reader();
            let ctx = Context::default();
            ctx.set_fonts(if system {
                crate::fonts::load()
            } else {
                FontDefinitions::default()
            });
            ctx.enable_accesskit();
            appearance::configure(&ctx);
            appearance::apply(&ctx, theme);
            ctx.style_mut(|style| {
                style.animation_time = 0.;
                style.scroll_animation = egui::style::ScrollAnimation::none();
            });
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, height));
            let mut draft = sample();
            let rows = &mut draft.plan.rows;
            rows.truncate(1);
            rows[0].origin = Origin::Existing {
                widgets: 1,
                owned: true,
            };
            rows[0].selected = true;
            rows[0].name = "Total".into();
            for i in 1..=15 {
                let mut source = rows[0].clone();
                source.id = i;
                source.name = format!("InternationalCharge_{i}");
                source.bounds = source.bounds.translate(vec2(0., i as f32 * 0.05));
                rows.push(source);
            }
            rows[0].rule = Rule {
                mode: Mode::Sum,
                inputs: vec![1, 2],
                ..Rule::default()
            };
            doc.preview_form_rules(&ctx, draft);
            let mut frame = |events| {
                let mut input = RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(if width == 620. { 2. } else { 1. });
                ctx.run(input, |ctx| doc.dialogs(ctx))
            };
            frame(vec![]);
            frame(vec![]);
            let out = frame(vec![]);
            assert_eq!(visible_scroll_handles(&out, screen), 2);
            // Even a descender from the previous line used to appear as a
            // stray mark below the instructions on high-DPI displays.
            let check_sources = |out: &FullOutput| {
                for shape in &out.shapes {
                    if let Shape::Text(t) = &shape.shape
                        && t.galley.text().contains("· Internat…")
                        && shape.clip_rect.intersects(t.visual_bounding_rect())
                    {
                        assert!(
                            shape.clip_rect.contains_rect(t.visual_bounding_rect()),
                            "window {width} × {height}, system fonts {system}, {} at {:?}, clip {:?}",
                            t.galley.text(),
                            t.visual_bounding_rect(),
                            shape.clip_rect
                        );
                    }
                }
            };
            check_sources(&out);
            let name = find(&out, "Total", screen);
            let rule = find(&out, "規則", screen);
            let help = find(
                &out,
                "勾選同頁數值來源。全部填妥後才顯示結果，保留最多六位小數。",
                screen,
            );
            let first = find(&out, "1 · Internat…Charge_1", screen);
            let second = find(&out, "2 · Internat…Charge_2", screen);
            assert!(name.y < rule.y && rule.y < help.y && help.y < first.y);
            assert_eq!(first.y, second.y);
            frame(vec![Event::PointerMoved(first)]);
            frame(vec![Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., -1200.),
                modifiers: Modifiers::NONE,
            }]);
            for _ in 0..5 {
                frame(vec![]);
            }
            let out = frame(vec![]);
            assert_eq!(find(&out, "Total", screen), name);
            assert_eq!(find(&out, "規則", screen), rule);
            find(&out, "15 · Internat…harge_15", screen);
            check_sources(&out);

            // Recover an offscreen source by keyboard focus alone, then Tab
            // to its neighbour and toggle it without changing the field.
            let tree = out.platform_output.accesskit_update.unwrap();
            let first_id = tree
                .nodes
                .iter()
                .find(|(_, node)| node.label() == Some("InternationalCharge_1"))
                .unwrap()
                .0;
            frame(vec![
                Event::PointerGone,
                Event::AccessKitActionRequest(accesskit::ActionRequest {
                    action: accesskit::Action::Focus,
                    target: first_id,
                    data: None,
                }),
            ]);
            frame(vec![]);
            let mut press = |key| {
                frame(
                    [true, false]
                        .map(|pressed| Event::Key {
                            key,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers: Modifiers::NONE,
                        })
                        .into(),
                )
            };
            press(Key::Tab);
            let out = press(Key::Space);
            check_sources(&out);
            find(&out, "2 · Internat…Charge_2", screen);
            let dialog = doc.designer.advanced.as_ref().unwrap();
            assert_eq!(dialog.plan.rows[dialog.index].rule.inputs, [1]);
        }
    }
}

#[test]
fn long_calculation_sources_remain_distinct_in_paint_and_accessibility() {
    let names = ["InternationalCharge_A", "InternationalCharge_B"];
    for width in [380., 564.] {
        let ctx = Context::default();
        ctx.set_fonts(crate::fonts::load());
        ctx.enable_accesskit();
        appearance::configure(&ctx);
        let (mut doc, requests) = reader();
        let mut preview = sample();
        for row in &mut preview.plan.rows {
            row.selected = true;
        }
        for (row, name) in preview.plan.rows.iter_mut().zip(names) {
            row.name = name.to_owned();
        }
        preview.plan.rows[2].rule = Rule {
            mode: Mode::Sum,
            inputs: vec![1],
            ..Rule::default()
        };
        doc.preview_form_rules(&ctx, preview);
        let editor = doc.designer.advanced.as_mut().unwrap();
        editor.index = 2;
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, 306.));
        let mut render = |events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        editor.settings(ui, Palette::current(ctx));
                    });
                },
            )
        };
        render(vec![]);
        let out = render(vec![]);
        let tree = out.platform_output.accesskit_update.as_ref().unwrap();
        let mut sources: Vec<_> = tree
            .nodes
            .iter()
            .filter_map(|(_, node)| node.label())
            .filter(|label| label.contains("International"))
            .collect();
        sources.sort_unstable();
        assert_eq!(sources, names);
        let labels: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Text(t) if t.galley.text().contains("Inter") => Some(t.galley.text()),
                _ => None,
            })
            .collect();
        assert_eq!(labels.len(), 2);
        assert_ne!(labels[0], labels[1]);
        for label in &labels {
            find(&out, label, screen);
        }
        let pos = find(&out, labels[0], screen);
        for pressed in [true, false] {
            render(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        assert_eq!(editor.plan.rows[2].rule.inputs, [1, 0]);
        assert!(requests.try_recv().is_err());
    }
}

#[test]
fn removing_a_source_never_silently_changes_the_result() {
    let mut preview = sample();
    let plan = &mut preview.plan;
    for row in &mut plan.rows {
        row.selected = true;
    }
    plan.rows[0].value = "0.4".into();
    plan.rows[1].value = "0.3".into();
    plan.rows[2].rule = Rule {
        mode: Mode::Sum,
        inputs: vec![0, 1],
        ..Default::default()
    };
    assert_eq!(plan.rows[2].result(&plan.rows).unwrap(), "0.7");
    for invalid in [vec![0, 0], vec![2], vec![999]] {
        plan.rows[2].rule.inputs = invalid;
        assert!(plan.validate().is_err());
    }
    plan.rows[2].rule.inputs = vec![0, 1];
    plan.rows[0].name = " Fee ".into();
    assert!(plan.validate().is_err());
    plan.rows[0].name = "Price".into();
    assert!(plan.validate().is_ok());
    plan.rows.swap(0, 2);
    assert_eq!(plan.rows[0].result(&plan.rows).unwrap(), "0.7");
    plan.rows[1].selected = false;
    assert!(plan.validate().is_err());
    assert_eq!(plan.rows[0].rule.inputs, [0, 1]);
}
