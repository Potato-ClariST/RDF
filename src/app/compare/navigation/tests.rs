use super::*;
use crate::pdf::compare::{Confidence, sample_reply};
use egui::Event;

fn changed_pair() -> Reply {
    let mut pair = sample_reply();
    let Reply::View { doc, .. } = &mut pair else {
        unreachable!()
    };
    let box_at = |x, y| Rect::from_center_size(pos2(x, y), vec2(0.1, 0.04));
    Arc::get_mut(doc).unwrap().rows[0].diff.areas = [
        vec![box_at(0.25, 0.25), box_at(0.75, 0.25)],
        vec![box_at(0.25, 0.25), box_at(0.75, 0.75)],
    ];
    pair
}

struct Harness {
    reader: Reader,
    rx: Receiver<Request>,
    ctx: Context,
    screen: Rect,
}

impl Harness {
    fn new(theme: Theme, size: Vec2, reply: Reply) -> Self {
        let (mut reader, rx) = crate::app::interaction_tests::reader();
        let ctx = Context::default();
        appearance::configure(&ctx);
        ctx.set_theme(theme);
        reader.tools.compare = Some(Dialog::default());
        reader.compare_reply(&ctx, reply);
        let mut app = Self {
            reader,
            rx,
            ctx,
            screen: Rect::from_min_size(Pos2::ZERO, size),
        };
        app.frame(vec![]);
        app.frame(vec![]);
        app
    }
    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        self.focus_frame(true, events)
    }
    fn focus_frame(&mut self, focused: bool, events: Vec<Event>) -> FullOutput {
        self.ctx.run(
            RawInput {
                screen_rect: Some(self.screen),
                events,
                focused,
                ..Default::default()
            },
            |ctx| self.reader.tools_dialogs(ctx),
        )
    }
    fn view(&self) -> &View {
        self.reader
            .tools
            .compare
            .as_ref()
            .unwrap()
            .view
            .as_ref()
            .unwrap()
    }
    fn tracks(&mut self) -> Tracks {
        let out = self.frame(vec![]);
        let maps: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|s| {
                if let Shape::Rect(r) = &s.shape
                    && (r.rect.width() - MAP_WIDTH).abs() < 0.5
                    && r.rect.height() >= 185.
                {
                    assert!(s.clip_rect.contains_rect(r.rect));
                    Some(r.rect)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(maps.len(), 2, "missing map {maps:?}");
        let t = Tracks::new(maps[0].min, maps[0].height());
        assert_eq!(maps[1], t.document);
        assert!(self.screen.contains_rect(t.page.union(t.scroll)));
        for label in [
            "本頁",
            "全文",
            "下一項",
            "另存報告…",
            "調整配對…",
            "已覆核",
            "原來金額 [240]",
            "修訂金額 [245]",
        ] {
            let center = text(&out, label);
            assert!(self.screen.contains(center));
        }
        t
    }
    fn press(&mut self, pos: Pos2) {
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![pointer(pos, true)]);
    }
    fn click(&mut self, pos: Pos2) {
        self.press(pos);
        self.frame(vec![pointer(pos, false)]);
    }
    fn key(&mut self, key: Key) {
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
    }
    fn request(&self, expected: usize) {
        let Request::Compare(Task::Show { index, .. }) =
            self.rx.try_recv().expect("no page requested")
        else {
            panic!("not a page change")
        };
        assert_eq!(index, expected);
        assert!(self.rx.try_recv().is_err());
    }
}

fn text(out: &FullOutput, label: &str) -> Pos2 {
    out.shapes
        .iter()
        .find_map(|s| {
            if let Shape::Text(t) = &s.shape
                && t.galley.text() == label
                && s.clip_rect.contains_rect(t.visual_bounding_rect())
            {
                Some(t.visual_bounding_rect().center())
            } else {
                None
            }
        })
        .unwrap_or_else(|| panic!("missing {label}"))
}
fn pointer(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}
fn wheel(unit: MouseWheelUnit, y: f32, modifiers: Modifiers) -> Event {
    Event::MouseWheel {
        unit,
        delta: vec2(0., y),
        modifiers,
    }
}

#[test]
fn compact_and_full_maps_zoom_both_sides_cycle_overlaps_and_preserve_pan() {
    for theme in [Theme::Light, Theme::Dark] {
        for size in [vec2(620., 470.), vec2(1280., 850.)] {
            let mut app = Harness::new(theme, size, changed_pair());
            let t = app.tracks();
            let left = t.page.min + t.page.size() * 0.25;
            let right = t.page.min + t.page.size() * 0.75;
            for (where_, expected) in [
                (left, pos2(0.25, 0.25)),
                (left, pos2(0.75, 0.25)),
                (right, pos2(0.75, 0.75)),
            ] {
                app.click(where_);
                assert_eq!(app.view().zoom, Some(expected));
            }
            app.press(right);
            app.frame(vec![Event::PointerMoved(left)]);
            app.frame(vec![pointer(left, false)]);
            assert_eq!(app.view().zoom, Some(pos2(0.75, 0.25)));
            let output = app.frame(vec![]);
            let panel = output
                .shapes
                .iter()
                .find_map(|s| {
                    if let Shape::Mesh(_) = &s.shape
                        && s.clip_rect.height() == t.page.height()
                    {
                        Some(s.clip_rect)
                    } else {
                        None
                    }
                })
                .unwrap();
            app.press(panel.center());
            let pos = panel.center() - vec2(15., 0.);
            app.frame(vec![Event::PointerMoved(pos)]);
            app.frame(vec![pointer(pos, false)]);
            assert!(app.view().zoom.unwrap().x > 0.75);
            app.click(text(&output, "顯示全頁"));
            assert!(app.view().zoom.is_none());
            app.click(t.document.center_bottom() - vec2(0., 4.));
            app.request(2);
            let pending = app.frame(vec![]);
            text(&pending, "載入中 · Esc 取消");
            app.key(Key::Home);
            assert!(app.rx.try_recv().is_err());
        }
    }
}

#[test]
fn actual_scrollbar_and_overview_drag_submit_once_only_on_release() {
    for scroll in [true, false] {
        let mut app = Harness::new(Theme::Dark, vec2(620., 470.), changed_pair());
        let t = app.tracks();
        let map = if scroll { t.scroll } else { t.document };
        let start = map.center_top() + vec2(0., 3.);
        let end = map.center_bottom() - vec2(0., 6.);
        app.press(start);
        app.frame(vec![Event::PointerMoved(map.center())]);
        let preview = app.frame(vec![Event::PointerMoved(end)]);
        assert!(preview.shapes.iter().any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text().starts_with("原檔 3  →  新檔 3"))));
        assert!(app.rx.try_recv().is_err());
        app.key(Key::Escape);
        app.frame(vec![pointer(end, false)]);
        assert!(app.rx.try_recv().is_err());
        assert!(app.reader.tools.compare.is_some());
        app.press(start);
        app.frame(vec![Event::PointerMoved(end)]);
        assert!(app.rx.try_recv().is_err());
        app.frame(vec![pointer(end, false)]);
        app.request(2);
    }
}

#[test]
fn wheel_respects_filter_and_modifiers_and_aggregates_touchpad() {
    for all in [false, true] {
        let mut app = Harness::new(Theme::Light, vec2(620., 470.), changed_pair());
        let t = app.tracks();
        app.reader.tools.compare.as_mut().unwrap().all = all;
        app.frame(vec![
            Event::PointerMoved(t.scroll.center()),
            wheel(MouseWheelUnit::Line, -3., Modifiers::CTRL),
        ]);
        app.frame(vec![wheel(MouseWheelUnit::Line, 1., Modifiers::NONE)]);
        app.frame(vec![wheel(MouseWheelUnit::Point, -18., Modifiers::NONE)]);
        assert!(app.rx.try_recv().is_err());
        app.frame(vec![wheel(MouseWheelUnit::Point, -18., Modifiers::NONE)]);
        app.request(if all { 1 } else { 2 });
    }
}

#[test]
fn arrows_visit_matching_regions_once_and_pair_edit_does_not_navigate() {
    let mut app = Harness::new(Theme::Light, vec2(620., 470.), changed_pair());
    app.key(Key::Home);
    app.key(Key::PageUp);
    for (key, point) in [
        (Key::ArrowDown, pos2(0.25, 0.25)),
        (Key::ArrowDown, pos2(0.75, 0.25)),
        (Key::ArrowDown, pos2(0.75, 0.75)),
        (Key::ArrowDown, pos2(0.25, 0.25)),
        (Key::ArrowUp, pos2(0.75, 0.75)),
    ] {
        app.key(key);
        assert_eq!(app.view().zoom, Some(point));
    }
    let edit = text(&app.frame(vec![]), "調整配對…");
    app.click(edit);
    assert!(app.view().correction.is_some());
    app.key(Key::ArrowDown);
    app.key(Key::ArrowRight);
    app.key(Key::End);
    app.key(Key::PageDown);
    assert_eq!(app.view().zoom, Some(pos2(0.75, 0.75)));
    assert!(app.rx.try_recv().is_err());
    app.key(Key::Escape);
    app.key(Key::End);
    app.request(2);
}

#[test]
fn dense_repeated_moved_and_unpaired_rows_keep_absolute_positions() {
    let Reply::View { doc, .. } = changed_pair() else {
        unreachable!()
    };
    let mut rows = vec![doc.rows[1].clone(); 400];
    rows[0].link.id.new = None;
    rows[1].link.confidence = Confidence::Repeated;
    rows[178].link.moved = true;
    rows[381].link.id.old = None;
    let items: Vec<_> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, row)| row.interesting().then_some(i))
        .collect();
    assert_eq!(items, [0, 1, 178, 381]);
    let verified = HashSet::from([rows[1].link.id]);
    let guide = Guide {
        rows: &rows,
        items: &items,
        position: 1,
        verified: &verified,
    };
    assert!(guide.describe(1).contains("已覆核"));
    let t = Tracks::new(Pos2::ZERO, 190.);
    for i in items.iter().copied() {
        let y = (i as f32 + 0.5) / 400. * t.document.height();
        assert_eq!(guide.map_index(t.document, y), i);
        let thumb = t.thumb(i, 400);
        assert!(thumb.height() >= 20.);
        assert_eq!(guide.thumb_index(t.scroll, thumb, thumb.center().y), i);
    }
    assert_eq!(guide.map_index(t.document, 250.), 381);
    assert_eq!(guide.map_index(t.document, -20.), 0);
    let single = Guide {
        rows: &rows[..1],
        items: &[0],
        position: 0,
        verified: &verified,
    };
    assert_eq!(t.thumb(0, 1), t.scroll);
    assert_eq!(single.thumb_index(t.scroll, t.scroll, t.scroll.bottom()), 0);
    assert_eq!(single.step(true), 0);
}

#[test]
fn changing_from_an_equal_row_keeps_the_selected_filter_and_cancel_button() {
    let mut reply = changed_pair();
    let Reply::View { index, .. } = &mut reply else {
        unreachable!()
    };
    *index = 1;
    let mut app = Harness::new(Theme::Light, vec2(620., 470.), reply);
    let point = text(&app.frame(vec![]), "差異與覆核");
    app.click(point);
    let Request::Compare(Task::Show { index, job, .. }) = app.rx.try_recv().unwrap() else {
        unreachable!()
    };
    assert_eq!(index, 0);
    let current = app.frame(vec![]);
    assert!(!app.reader.tools.compare.as_ref().unwrap().all);
    app.click(text(&current, "取消"));
    assert!(job.cancelled());
    app.reader.compare_stopped();
    app.reader.busy = false;
    app.frame(vec![]);
    assert!(app.reader.tools.compare.as_ref().unwrap().all);
    assert_eq!(app.view().index, 1);
}

#[test]
fn changed_removed_added_equal_and_repeated_have_distinct_marks_and_correct_sides() {
    for theme in [Theme::Light, Theme::Dark] {
        let mut reply = changed_pair();
        let Reply::View { doc, .. } = &mut reply else {
            unreachable!()
        };
        let rows = &mut Arc::get_mut(doc).unwrap().rows;
        rows.push(rows[1].clone());
        rows.push(rows[1].clone());
        rows[1].link.id.new = None;
        rows[2].link.id.old = None;
        rows[2].link.confidence = Confidence::Unpaired;
        rows[4].link.confidence = Confidence::Repeated;
        let mut app = Harness::new(theme, vec2(620., 470.), reply);
        let t = app.tracks();
        let out = app.frame(vec![]);
        let mark = |map: Rect, side, y| {
            let location = pos2(lane(map, side).center().x, map.top() + map.height() * y);
            out.shapes.iter().any(|s| matches!(&s.shape,Shape::Rect(r) if
                r.rect.contains(location) && s.clip_rect.contains(location) &&
                if side==0 { r.fill.r()>r.fill.g().saturating_add(64) } else {r.fill.g()>r.fill.r().saturating_add(64)}))
        };
        assert!(mark(t.page, 0, 0.25));
        assert!(!mark(t.page, 0, 0.75));
        assert!(mark(t.page, 1, 0.75));
        for (i, expected) in [
            [true, true],
            [true, false],
            [false, true],
            [false, false],
            [false, false],
        ]
        .into_iter()
        .enumerate()
        {
            let y = (i as f32 + 0.5) / 5.;
            assert_eq!([mark(t.document, 0, y), mark(t.document, 1, y)], expected);
        }
        assert!(out.shapes.iter().any(|s|matches!(&s.shape,Shape::Path(p) if p.points.len()==4 &&
            p.points.iter().all(|point| t.document.contains(*point) && point.y>t.document.top()+t.document.height()*0.8))));
    }
}

#[test]
fn tab_focus_and_enter_can_operate_the_maps_without_a_pointer() {
    let mut app = Harness::new(Theme::Dark, vec2(620., 470.), changed_pair());
    let page = Id::new(("compare-rail", "page"));
    app.ctx.memory_mut(|m| m.request_focus(page));
    app.frame(vec![]);
    app.key(Key::Enter);
    assert_eq!(app.view().zoom, Some(pos2(0.25, 0.25)));
    app.key(Key::Tab);
    app.frame(vec![]);
    assert!(
        app.ctx
            .memory(|m| m.has_focus(Id::new(("compare-rail", "document"))))
    );
    app.key(Key::Enter);
    app.request(2);
}

#[test]
fn accesskit_invoke_enter_and_space_ignore_stale_pointer_coordinates() {
    for label in ["本頁差異", "全文差異", "比較捲軸"] {
        for key in [None, Some(Key::Enter), Some(Key::Space)] {
            let mut app = Harness::new(Theme::Light, vec2(620., 470.), changed_pair());
            app.ctx.enable_accesskit();
            app.reader.tools.compare.as_mut().unwrap().all = true;
            let tracks = app.tracks();
            // Hover a different mark: the final row or the last local change.
            let rect = match label {
                "本頁差異" => tracks.page,
                "全文差異" => tracks.document,
                _ => tracks.scroll,
            };
            let pointer = rect.min + rect.size() * 0.75;
            app.frame(vec![Event::PointerMoved(pointer)]);
            let update = app.frame(vec![]).platform_output.accesskit_update.unwrap();
            let (target, node) = update
                .nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label))
                .unwrap_or_else(|| panic!("missing {label}"));
            assert_eq!(node.role(), accesskit::Role::Button);
            assert!(node.description().unwrap().contains("按下"));
            let request = |action| {
                Event::AccessKitActionRequest(accesskit::ActionRequest {
                    action,
                    target: *target,
                    data: None,
                })
            };
            if let Some(key) = key {
                app.frame(vec![request(accesskit::Action::Focus)]);
                assert_eq!(
                    app.frame(vec![])
                        .platform_output
                        .accesskit_update
                        .unwrap()
                        .focus,
                    *target
                );
                app.key(key);
            } else {
                app.frame(vec![request(accesskit::Action::Click)]);
            }
            if label == "本頁差異" {
                assert_eq!(app.view().zoom, Some(pos2(0.25, 0.25)));
                assert!(app.rx.try_recv().is_err());
            } else {
                app.request(1);
            }
        }
    }
}

#[test]
fn escape_cancels_page_map_drag_before_closing_the_review() {
    let mut app = Harness::new(Theme::Light, vec2(620., 470.), changed_pair());
    let map = app.tracks().page;
    let start = map.min + map.size() * 0.25;
    let end = map.min + map.size() * 0.75;
    app.click(start);
    let before = app.view().zoom;
    app.press(start);
    app.frame(vec![Event::PointerMoved(end)]);
    assert_ne!(app.view().zoom, before);
    app.key(Key::Escape);
    assert!(
        app.reader.tools.compare.is_some(),
        "Escape closed the review during drag"
    );
    app.frame(vec![pointer(end, false)]);
    assert_eq!(app.view().zoom, before);
    assert!(app.rx.try_recv().is_err());
    app.key(Key::Escape);
    assert!(app.reader.tools.compare.is_none());
}

#[test]
fn switching_windows_during_a_document_drag_discards_the_preview() {
    for scroll in [true, false] {
        let mut app = Harness::new(Theme::Dark, vec2(620., 470.), changed_pair());
        let t = app.tracks();
        let map = if scroll { t.scroll } else { t.document };
        let start = map.center_top() + vec2(0., 5.);
        let end = map.center_bottom() - vec2(0., 4.);
        app.press(start);
        app.frame(vec![Event::PointerMoved(end)]);
        app.focus_frame(false, vec![Event::WindowFocused(false)]);
        app.frame(vec![Event::WindowFocused(true), pointer(end, false)]);
        assert!(
            app.rx.try_recv().is_err(),
            "changed pages after focus loss, scroll={scroll}"
        );
        assert!(app.reader.tools.compare.is_some());
        app.press(start);
        app.frame(vec![Event::PointerMoved(end)]);
        app.frame(vec![pointer(end, false)]);
        app.request(2);
    }
}

#[test]
fn rail_focus_survives_a_completed_keyboard_turn() {
    let mut app = Harness::new(Theme::Light, vec2(620., 470.), changed_pair());
    let document = Id::new(("compare-rail", "document"));
    app.ctx.memory_mut(|m| m.request_focus(document));
    app.frame(vec![]);
    app.key(Key::Enter);
    app.request(2);
    app.frame(vec![]);
    app.frame(vec![]);
    let mut reply = changed_pair();
    let Reply::View { index, .. } = &mut reply else {
        unreachable!()
    };
    *index = 2;
    app.reader.compare_reply(&app.ctx, reply);
    app.frame(vec![]);
    assert!(app.ctx.memory(|m| m.has_focus(document)), "lost rail focus");
    app.key(Key::Space);
    app.request(0);
}

#[test]
fn simultaneous_page_invoke_and_enter_never_operate_an_old_document_button() {
    let mut app = Harness::new(Theme::Light, vec2(620., 470.), changed_pair());
    app.ctx.enable_accesskit();
    let document = Id::new(("compare-rail", "document"));
    let page = Id::new(("compare-rail", "page"));
    app.ctx.memory_mut(|m| m.request_focus(document));
    app.frame(vec![]);
    app.frame(vec![
        Event::AccessKitActionRequest(accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target: page.value().into(),
            data: None,
        }),
        Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        },
    ]);
    assert_eq!(app.view().zoom, Some(pos2(0.25, 0.25)));
    assert!(app.rx.try_recv().is_err(), "activated both rail buttons");
}

#[test]
fn cancelled_turn_restores_rail_focus_unless_the_user_left_the_window() {
    for switched in [true, false] {
        let mut app = Harness::new(Theme::Dark, vec2(620., 470.), changed_pair());
        let scroll = Id::new(("compare-rail", "scroll"));
        app.ctx.memory_mut(|m| m.request_focus(scroll));
        app.frame(vec![]);
        app.key(Key::ArrowRight);
        let Request::Compare(Task::Show { index, job, .. }) = app.rx.try_recv().unwrap() else {
            unreachable!()
        };
        assert_eq!(index, 2);
        app.frame(vec![]);
        if switched {
            app.focus_frame(false, vec![Event::WindowFocused(false)]);
            app.frame(vec![Event::WindowFocused(true)]);
        }
        app.key(Key::Escape);
        assert!(job.cancelled());
        app.reader.compare_stopped();
        app.reader.busy = false;
        app.frame(vec![]);
        assert_eq!(app.view().index, 0);
        assert_eq!(app.ctx.memory(|m| m.has_focus(scroll)), !switched);
    }
}

#[test]
fn completed_remap_discards_old_zoom_and_verdicts_only_for_displaced_pairs() {
    let mut app = Harness::new(Theme::Light, vec2(620., 470.), changed_pair());
    let old = app.view().doc.rows[0].link.id;
    let keep = app.view().doc.rows[2].link.id;
    app.reader
        .tools
        .compare
        .as_mut()
        .unwrap()
        .verified
        .extend([old, keep]);
    app.key(Key::ArrowDown);
    assert!(app.view().zoom.is_some());
    let edit = text(&app.frame(vec![]), "調整配對…");
    app.click(edit);
    app.reader
        .tools
        .compare
        .as_mut()
        .unwrap()
        .view
        .as_mut()
        .unwrap()
        .correction = Some(2);
    let apply = text(&app.frame(vec![]), "套用");
    app.click(apply);
    assert!(matches!(
        app.rx.try_recv(),
        Ok(Request::Compare(Task::Remap {
            old: 0,
            new: Some(1),
            ..
        }))
    ));
    let mut reply = changed_pair();
    let Reply::View { doc, .. } = &mut reply else {
        unreachable!()
    };
    let rows = &mut Arc::get_mut(doc).unwrap().rows;
    for i in [0, 1] {
        rows[i].link.id.new = Some(1 - i);
        rows[i].link.confidence = Confidence::Manual;
    }
    let center = pos2(0.5, 0.5);
    rows[0].diff.areas = [
        vec![Rect::from_center_size(center, Vec2::splat(0.1))],
        vec![],
    ];
    app.reader.compare_reply(&app.ctx, reply);
    app.frame(vec![]);
    assert!(app.view().correction.is_none() && app.view().zoom.is_none());
    assert_eq!(
        app.reader.tools.compare.as_ref().unwrap().verified,
        HashSet::from([keep])
    );
    app.key(Key::ArrowDown);
    assert_eq!(app.view().zoom, Some(center));
    assert!(app.rx.try_recv().is_err());
}
