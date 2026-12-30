use super::*;

fn facing(cover: bool) -> Facing {
    Facing {
        enabled: true,
        cover,
    }
}

fn document(continuous: bool, cover: bool, count: usize) -> (Reader, Receiver<Request>) {
    let (mut doc, requests) = reader();
    doc.info.as_mut().unwrap().pages = count as i32;
    doc.page_sizes = vec![vec2(600., 800.); count];
    doc.continuous = continuous;
    doc.facing = facing(cover);
    (doc, requests)
}

fn sheet(doc: &Reader, index: usize) -> Rect {
    doc.strip
        .as_ref()
        .unwrap()
        .page(index)
        .translate(-doc.scroll_offset)
}

fn layer(size: Vec2) -> PageText {
    PageText {
        size,
        links: vec![],
        pictures: vec![],
        runs: vec![],
        objects: vec![],
        annotations: vec![],
        fields: vec![],
        tilted: vec![],
        glyphs: "ABCD"
            .chars()
            .enumerate()
            .map(|(i, text)| Glyph {
                text,
                bounds: Some(Rect::from_center_size(
                    pos2(0.3 + 0.1 * i as f32, 0.5),
                    vec2(0.04, 0.08),
                )),
            })
            .collect(),
    }
}

#[test]
fn page_keys_turn_a_row_while_direct_navigation_targets_the_exact_sheet() {
    for continuous in [true, false] {
        for cover in [true, false] {
            let (mut doc, _requests) = document(continuous, cover, 6);
            let ctx = Context::default();
            frame(&mut doc, &ctx, vec![]);
            let turns: &[i32] = if cover { &[1, 3, 5, 5] } else { &[2, 4, 4] };
            for &page in turns {
                frame(
                    &mut doc,
                    &ctx,
                    vec![command(Key::PageDown, Modifiers::NONE)],
                );
                assert_eq!(doc.page, page);
                assert!(
                    sheet(&doc, page as usize)
                        .intersects(Rect::from_min_size(Pos2::ZERO, TEST_VIEW))
                );
            }
            let reverse: &[i32] = if cover { &[3, 1, 0, 0] } else { &[2, 0, 0] };
            for &page in reverse {
                frame(&mut doc, &ctx, vec![command(Key::PageUp, Modifiers::NONE)]);
                assert_eq!(doc.page, page);
            }
            let right = 1 + usize::from(cover);
            doc.navigate(right as i32);
            frame(&mut doc, &ctx, vec![]);
            assert_eq!(doc.page, right as i32);
            assert!(sheet(&doc, right).left() > TEST_VIEW.x * 0.5);
            doc.zoom_to(0.1);
            frame(&mut doc, &ctx, vec![]);
            frame(&mut doc, &ctx, vec![command(Key::Num1, Modifiers::COMMAND)]);
            let page = sheet(&doc, right);
            assert_eq!(doc.page, right as i32);
            assert!((page.width() - 800.).abs() < 0.1);
            assert!(page.left() > 19. && page.top() > 19., "{page:?}");
            doc.zoom_to(1.375);
            frame(&mut doc, &ctx, vec![]);
            let page = sheet(&doc, right);
            assert!(page.left() > 19. && page.top() > 19., "{page:?}");
            assert_eq!(doc.magnification(), Some(1.375));
            frame(&mut doc, &ctx, vec![command(Key::Num2, Modifiers::COMMAND)]);
            let pair = sheet(&doc, right - 1).union(sheet(&doc, right));
            assert!((pair.width() - (TEST_VIEW.x - 40.)).abs() < 0.1);
            assert!((doc.magnification().unwrap() - 486. / 800.).abs() < 0.001);
            frame(&mut doc, &ctx, vec![command(Key::Num0, Modifiers::COMMAND)]);
            assert_eq!(doc.fit, Fit::Page);
            assert_eq!(doc.page, right as i32);
        }
    }
}

#[test]
fn pinch_and_ctrl_wheel_follow_the_pointer_on_either_sheet() {
    for continuous in [true, false] {
        for i in [0, 1] {
            for gesture in [
                Event::Zoom(2.5),
                Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(0., 240.),
                    modifiers: Modifiers::COMMAND | Modifiers::CTRL,
                },
            ] {
                let (mut doc, _requests) = document(continuous, false, 4);
                let ctx = Context::default();
                doc.navigate(1 - i as i32);
                frame(&mut doc, &ctx, vec![]);
                let point = vec2(0.43, 0.51);
                let pos = sheet(&doc, i).lerp_inside(point);
                let before = doc.magnification().unwrap();
                frame(
                    &mut doc,
                    &ctx,
                    vec![Event::PointerMoved(pos), gesture.clone()],
                );
                assert_eq!(doc.page, i as i32, "{gesture:?}");
                assert!(doc.magnification().unwrap() > before);
                let after = sheet(&doc, i).lerp_inside(point);
                assert!(
                    (pos - after).length() < 1.,
                    "continuous={continuous}, {gesture:?} {pos:?} {after:?}"
                );
            }
        }
    }
}

#[test]
fn selecting_across_sheets_and_rows_preserves_document_order_and_copy_span() {
    for (continuous, target) in [(false, 1), (true, 1), (true, 3)] {
        let (mut doc, requests) = document(continuous, false, 4);
        let ctx = Context::default();
        for i in 0..4 {
            let size = if i % 2 == 1 {
                vec2(960., 310.)
            } else {
                vec2(620., 455.)
            };
            doc.page_sizes[i] = size;
            doc.page_text.insert(i as i32, Some(layer(size)));
        }
        frame(&mut doc, &ctx, vec![]);
        let a = sheet(&doc, 0).lerp_inside(vec2(0.4, 0.5));
        let b = sheet(&doc, target).lerp_inside(vec2(0.5, 0.5));
        let target = target as i32;
        let reverse = TextSpan {
            anchor: (target, 2),
            end: (0, 1),
        };
        for (from, to, expected) in [
            (
                a,
                b,
                TextSpan {
                    anchor: (0, 1),
                    end: (target, 2),
                },
            ),
            (b, a, reverse),
        ] {
            frame(
                &mut doc,
                &ctx,
                vec![Event::PointerMoved(from), pointer(from, true)],
            );
            frame(&mut doc, &ctx, vec![Event::PointerMoved(to)]);
            frame(&mut doc, &ctx, vec![pointer(to, false)]);
            assert_eq!(doc.selection, Some(expected));
            assert_eq!(doc.page, expected.end.0);
        }
        frame(&mut doc, &ctx, vec![Event::Copy]);
        assert!(
            requests
                .try_iter()
                .any(|request| matches!(request,Request::CopySpan(s) if s==reverse))
        );
    }
}

#[test]
fn internal_link_on_right_sheet_and_history_restore_the_precise_page() {
    for continuous in [false, true] {
        let (mut doc, _requests) = document(continuous, false, 7);
        let ctx = Context::default();
        let mut text = layer(doc.page_sizes[1]);
        text.links.push(Link {
            bounds: Rect::from_min_max(pos2(0.2, 0.4), pos2(0.8, 0.6)),
            quads: vec![],
            target: LinkTarget::Page {
                page: 5,
                view: DestinationView::Width,
                top: 0.,
            },
        });
        doc.page_text.insert(1, Some(text));
        frame(&mut doc, &ctx, vec![]);
        let at = sheet(&doc, 1).center();
        frame(
            &mut doc,
            &ctx,
            vec![Event::PointerMoved(at), pointer(at, true)],
        );
        frame(&mut doc, &ctx, vec![pointer(at, false)]);
        frame(&mut doc, &ctx, vec![]);
        assert_eq!(doc.page, 5);
        assert_eq!(doc.status, "已前往第 6 頁 · Alt+← 返回");
        assert_eq!(doc.fit, Fit::Width);
        assert!(sheet(&doc, 5).left() > TEST_VIEW.x * 0.5);
        frame(
            &mut doc,
            &ctx,
            vec![command(Key::ArrowLeft, Modifiers::ALT)],
        );
        assert_eq!(doc.page, 1);
        assert_eq!(doc.status, "已返回第 2 頁 · Alt+→ 前進");
        assert_eq!(doc.fit, Fit::Page);
        assert_eq!(doc.continuous, continuous);
        assert_eq!(doc.facing, facing(false));
        assert!((sheet(&doc, 1).center() - at).length() < 1.);
        frame(
            &mut doc,
            &ctx,
            vec![command(Key::ArrowRight, Modifiers::ALT)],
        );
        assert_eq!(doc.page, 5);
        assert_eq!(doc.status, "已前往第 6 頁 · Alt+← 返回");
    }
}

#[test]
fn compact_view_menu_switches_all_layouts_and_remembers_the_cover_option() {
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(620., 470.));
    for theme in [ThemePreference::Light, ThemePreference::Dark] {
        let (mut doc, _requests) = document(true, false, 7);
        doc.facing = Facing::default();
        doc.navigate(2);
        let ctx = Context::default();
        appearance::configure(&ctx);
        appearance::apply(&ctx, theme);
        let draw = |doc: &mut Reader, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    doc.shortcuts(ctx);
                    doc.toolbar(ctx);
                    doc.canvas(ctx);
                },
            )
        };
        let label = |frame: &FullOutput, name: &str| {
            frame
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    Shape::Text(t) if t.galley.text() == name => {
                        let rect = t.visual_bounding_rect();
                        let visible = shape.clip_rect.intersect(screen).expand(1.);
                        assert!(
                            visible.contains_rect(rect),
                            "{name:?} {rect:?} outside {visible:?}"
                        );
                        Some(rect.center())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {name}"))
        };
        let click = |doc: &mut Reader, at| {
            draw(doc, vec![Event::PointerMoved(at), pointer(at, true)]);
            draw(doc, vec![pointer(at, false)]);
            draw(doc, vec![]);
            draw(doc, vec![])
        };
        draw(&mut doc, vec![]);
        for (target, continuous, enabled, cover) in [
            ("對頁", false, true, false),
            ("封面獨立顯示", false, true, true),
            ("連續對頁", true, true, true),
            ("單頁", false, false, true),
            ("連續捲動", true, false, true),
            ("連續對頁", true, true, true),
            ("封面獨立顯示", true, true, false),
        ] {
            let view = label(&draw(&mut doc, vec![]), "檢視");
            let popup = click(&mut doc, view);
            label(&popup, "框選快照");
            let item = label(&popup, target);
            click(&mut doc, item);
            assert_eq!(doc.page, 2);
            assert_eq!(
                (doc.continuous, doc.facing),
                (continuous, Facing { enabled, cover }),
                "{target}"
            );
            if enabled {
                let other = if cover { 1 } else { 3 };
                assert_eq!(sheet(&doc, other).top(), sheet(&doc, 2).top());
            }
        }
        // The first row has identical geometry in both modes, but each
        // ScrollArea has a different id. Keep the right-hand page in view.
        doc.navigate(1);
        doc.zoom_to(1.375);
        draw(&mut doc, vec![]);
        let mut place = doc.current_place();
        place.y = 0.3;
        place.x = 0.6;
        doc.restore_place(place);
        draw(&mut doc, vec![]);
        let before = sheet(&doc, 1);
        for target in ["對頁", "連續對頁"] {
            let view = label(&draw(&mut doc, vec![]), "檢視");
            let popup = click(&mut doc, view);
            let item = label(&popup, target);
            click(&mut doc, item);
            let after = sheet(&doc, 1);
            assert_eq!(doc.page, 1, "{target}: {before:?} -> {after:?}");
            assert!(
                (after.min - before.min).length() < 1.,
                "{target}: {before:?} -> {after:?}"
            );
        }
    }
}

#[test]
fn ordinary_pan_follows_the_visible_column_and_scroll_only_turns_continuous_rows() {
    for continuous in [true, false] {
        let (mut doc, _requests) = document(continuous, false, 6);
        let ctx = Context::default();
        doc.zoom_to(1.375);
        frame(&mut doc, &ctx, vec![]);
        let scroll = |doc: &mut Reader, delta| {
            frame(
                doc,
                &ctx,
                vec![
                    Event::PointerMoved(pos2(340., 351.)),
                    Event::MouseWheel {
                        unit: MouseWheelUnit::Point,
                        delta,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
            for _ in 0..32 {
                frame(doc, &ctx, vec![]);
            }
            assert_eq!(doc.magnification(), Some(1.375));
        };
        scroll(&mut doc, vec2(-1500., 0.));
        assert_eq!(doc.page, 1, "{:?}", doc.scroll_offset);
        scroll(&mut doc, vec2(0., -1570.));
        let active = if continuous { 3 } else { 1 };
        assert_eq!(doc.page, active, "{:?}", doc.scroll_offset);
        scroll(&mut doc, vec2(1500., 0.));
        assert_eq!(doc.page, active - 1, "{:?}", doc.scroll_offset);
    }
}

#[test]
fn thumbnails_can_jump_to_the_second_sheet_even_when_the_first_is_already_visible() {
    for continuous in [false, true] {
        let (mut doc, _requests) = document(continuous, true, 6);
        doc.panel = Panel::Pages;
        doc.navigate(1);
        let ctx = Context::default();
        let draw = |doc: &mut Reader, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, TEST_VIEW)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    let _ = doc.sidebar(ctx);
                    doc.canvas(ctx);
                },
            )
        };
        draw(&mut doc, vec![]);
        for number in ["3", "2", "1", "3"] {
            let output = draw(&mut doc, vec![]);
            let at = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == number => {
                        let at = t.visual_bounding_rect().center();
                        assert!(s.clip_rect.contains(at));
                        Some(at)
                    }
                    _ => None,
                })
                .unwrap();
            // Hover first so the simulated jump between rows isn't a drag
            // on the thumbnail list's touch scrolling surface.
            draw(&mut doc, vec![Event::PointerMoved(at)]);
            draw(&mut doc, vec![pointer(at, true)]);
            draw(&mut doc, vec![pointer(at, false)]);
            draw(&mut doc, vec![]);
            let expected = number.parse::<i32>().unwrap() - 1;
            assert_eq!(doc.page, expected);
            let view = doc.page_view.unwrap();
            assert_eq!(view.index, expected);
            let page = sheet(&doc, expected as usize);
            assert!(Rect::from_min_size(Pos2::ZERO, view.viewport).contains_rect(page));
            if expected == 2 {
                assert!(page.left() > view.viewport.x * 0.5);
            }
        }
    }
}

#[test]
fn tabs_and_reopen_restore_layout_page_and_fixed_zoom_and_respect_launch_mode() -> anyhow::Result<()>
{
    let temp = tempfile::tempdir()?;
    let load = || library::Library::load(Some(temp.path()));
    let info = |id| Info {
        pages: 8,
        path: Some(temp.path().join(format!("對頁{id}.pdf"))),
        ..reader().0.info.unwrap()
    };
    let (mut doc, _requests) = reader();
    doc.library = load();
    let ctx = Context::default();
    doc.select_tab(Some((1, info(1))), None);
    assert!(doc.continuous && !doc.facing.enabled);
    doc.continuous = false;
    doc.facing = facing(true);
    doc.navigate(4);
    doc.zoom_to(1.375);
    frame(&mut doc, &ctx, vec![]);
    let mut saved = doc.current_place();
    saved.y = 0.35;
    doc.restore_place(saved);
    frame(&mut doc, &ctx, vec![]);
    let saved = doc.current_place();
    let before = sheet(&doc, 4);
    doc.select_tab(Some((2, info(2))), None);
    assert!(doc.continuous && !doc.facing.enabled);
    doc.facing = facing(false);
    frame(&mut doc, &ctx, vec![]);
    doc.select_tab(Some((1, info(1))), None);
    frame(&mut doc, &ctx, vec![]);
    assert_eq!(doc.current_place(), saved);
    assert_eq!(sheet(&doc, 4), before);
    doc.save_positions();
    for force_view in [false, true] {
        let (mut reopened, _requests) = reader();
        reopened.library = load();
        reopened.force_view = force_view;
        reopened.select_tab(Some((1, info(1))), None);
        frame(&mut reopened, &Context::default(), vec![]);
        assert_eq!(reopened.page, 4);
        assert_eq!(reopened.zoom, 1.375);
        if force_view {
            assert!(reopened.continuous && !reopened.facing.enabled);
        } else {
            assert!(!reopened.continuous && reopened.facing == facing(true));
            assert!((sheet(&reopened, 4).min - before.min).length() < 1.);
        }
    }
    Ok(())
}

#[test]
fn rendering_accepts_both_sheets_and_ignores_worker_results_for_stale_rows() {
    let (mut doc, requests) = document(false, true, 8);
    let ctx = Context::default();
    let (events, rx) = std::sync::mpsc::channel();
    doc.rx = rx;
    doc.navigate(2);
    frame(&mut doc, &ctx, vec![]);
    let mut keys = Vec::new();
    for request in requests.try_iter() {
        if let Request::Draw(key) = request {
            keys.push(key);
        }
    }
    assert_eq!(keys.iter().map(|k| k.page).collect::<Vec<_>>(), [1, 2]);
    let width = keys[0].width;
    let key = |page| Render { page, width };
    for page in 0..=3 {
        let image = ColorImage::filled([4, 5], Color32::WHITE);
        events.send(PdfEvent::Drawn(key(page), Ok(image))).unwrap();
        events
            .send(PdfEvent::TextLayer(
                page,
                Ok(layer(doc.page_sizes[page as usize])),
            ))
            .unwrap();
    }
    doc.process_events(&ctx);
    assert!(doc.pending.is_empty());
    for page in 0..=3 {
        let keep = page == 1 || page == 2;
        assert_eq!(doc.textures.contains_key(&key(page)), keep);
        assert_eq!(doc.page_text.contains_key(&page), keep);
    }
    doc.navigate(6);
    doc.fit_page();
    frame(&mut doc, &ctx, vec![]);
    assert!(doc.textures.is_empty());
    assert!(doc.page_text.is_empty());
    assert!(doc.pending.len() <= 3);
}

#[test]
fn offscreen_sheet_uses_the_existing_32_mib_cache_budget() {
    let (mut doc, _requests) = document(true, false, 7);
    let ctx = Context::default();
    let texture = ctx.load_texture(
        "16 MiB",
        ColorImage::filled([2048, 2048], Color32::WHITE),
        TextureOptions::LINEAR,
    );
    let key = |page| Render { page, width: 2048 };
    for page in 0..7 {
        doc.textures.insert(key(page), texture.clone());
    }
    doc.retain_visible(2..4, |page| page == 3);
    assert!(doc.textures.contains_key(&key(3)));
    assert!(!doc.textures.contains_key(&key(6)));
    assert_eq!(doc.textures.len(), 3);
}
