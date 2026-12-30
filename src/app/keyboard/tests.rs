use super::*;
use crate::app::interaction_tests::reader;
use crate::page_text::Glyph;

fn request(
    action: accesskit::Action,
    target: accesskit::NodeId,
    data: Option<accesskit::ActionData>,
) -> Event {
    Event::AccessKitActionRequest(accesskit::ActionRequest {
        action,
        target,
        data,
    })
}

#[test]
fn screen_reader_moves_selection_but_cannot_select_outside_a_line_or_without_permission() {
    let (ctx, mut doc, _rx) = setup(1);
    let text = format!("A B\r\n{}", "繁".repeat(301));
    doc.page_text.insert(0, Some(layer(&text)));
    frame(&ctx, &mut doc, vec![]);
    let out = frame(&ctx, &mut doc, vec![]);
    let update = tree(&out);
    let page = update
        .nodes
        .iter()
        .find(|(_, n)| n.role() == accesskit::Role::Document)
        .unwrap()
        .0;
    let row = update
        .nodes
        .iter()
        .find(|(_, n)| n.value() == Some("A B\n"))
        .unwrap()
        .0;
    let long = &update
        .nodes
        .iter()
        .find(|(_, n)| n.value().is_some_and(|v| v.starts_with('繁')))
        .unwrap()
        .1;
    assert_eq!(
        long.word_lengths()
            .iter()
            .map(|&length| length as usize)
            .sum::<usize>(),
        301
    );
    let choose = |end| {
        request(
            accesskit::Action::SetTextSelection,
            page,
            Some(accesskit::ActionData::SetTextSelection(
                accesskit::TextSelection {
                    anchor: accesskit::TextPosition {
                        node: row,
                        character_index: 0,
                    },
                    focus: accesskit::TextPosition {
                        node: row,
                        character_index: end,
                    },
                },
            )),
        )
    };
    frame(&ctx, &mut doc, vec![choose(usize::MAX)]);
    assert!(doc.selection.is_none());
    frame(&ctx, &mut doc, vec![choose(3)]);
    // UI Automation can set the focused PDF range while another native
    // window is active. An intervening repaint must preserve that range.
    let out = ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(620., 470.))),
            focused: false,
            ..Default::default()
        },
        |ctx| {
            doc.toolbar(ctx);
            doc.footer(ctx);
            doc.sidebar(ctx);
            doc.canvas(ctx);
        },
    );
    let (_, node) = tree(&out).nodes.iter().find(|(id, _)| *id == page).unwrap();
    let range = node
        .text_selection()
        .expect("accessible selection on an inactive window");
    assert_eq!(
        (range.anchor.character_index, range.focus.character_index),
        (0, 3)
    );
    let out = frame(&ctx, &mut doc, vec![Event::Copy]);
    assert_eq!(copied(&out), Some("A B"));
    press(&ctx, &mut doc, Key::Escape);
    doc.info.as_mut().unwrap().access.copy = false;
    frame(&ctx, &mut doc, vec![choose(3)]);
    assert!(doc.selection.is_none());
    assert_eq!(copied(&frame(&ctx, &mut doc, vec![Event::Copy])), None);
}

#[test]
fn image_only_page_links_are_reachable_and_web_links_still_need_confirmation() {
    let (ctx, mut doc, _rx) = setup(3);
    let mut image = layer("");
    let bounds = Rect::from_min_max(pos2(0.1, 0.1), pos2(0.8, 0.2));
    image.links.push(Link {
        bounds,
        quads: vec![],
        target: LinkTarget::Page {
            page: 2,
            top: 0.,
            view: DestinationView::Page,
        },
    });
    image.links.push(Link {
        bounds: bounds.translate(vec2(0., 0.4)),
        quads: vec![],
        target: LinkTarget::Web("https://example.org/".parse().unwrap()),
    });
    doc.page_text.insert(0, Some(image));
    frame(&ctx, &mut doc, vec![]);
    press(&ctx, &mut doc, Key::F7);
    let out = frame(&ctx, &mut doc, vec![]);
    assert!(doc.keyboard.caret.is_some());
    assert!(doc.selection.is_none() && focus(&out).text_selection().is_none());
    assert_eq!(focus(&out).description(), Some("本頁沒有可讀取的文字"));
    let web = tree(&out)
        .nodes
        .iter()
        .find(|(_, n)| {
            n.role() == accesskit::Role::Link
                && n.label().is_some_and(|s| s.contains("example.org"))
        })
        .unwrap()
        .0;
    let out = press(&ctx, &mut doc, Key::Tab);
    assert_eq!(name(&out), "前往第 3 頁");
    frame(
        &ctx,
        &mut doc,
        vec![request(accesskit::Action::Click, web, None)],
    );
    assert!(doc.website.is_some());
    doc.website = None;
    press(&ctx, &mut doc, Key::Enter);
    assert_eq!(doc.page, 2);
}

#[test]
fn close_request_overrides_reading_commands_and_blank_outline_has_a_named_exit() {
    let (ctx, mut doc, _rx) = setup(2);
    frame(&ctx, &mut doc, vec![]);
    press(&ctx, &mut doc, Key::F5);
    let out = frame(&ctx, &mut doc, vec![]);
    assert_eq!(name(&out), "此文件沒有內嵌目錄");
    press(&ctx, &mut doc, Key::F5);
    assert!(doc.panel == Panel::Hidden);
    let mut input = RawInput {
        events: vec![
            key(Key::F4, Modifiers::NONE),
            key(Key::R, Modifiers::COMMAND | Modifiers::SHIFT),
        ],
        ..Default::default()
    };
    input
        .viewports
        .get_mut(&ViewportId::ROOT)
        .unwrap()
        .events
        .push(ViewportEvent::Close);
    let _ = ctx.run(input, |ctx| doc.shortcuts(ctx));
    assert!(doc.panel == Panel::Hidden);
    assert!(!doc.reading.single_column());
}

#[test]
fn restoring_previous_position_starts_one_page_down_from_that_position_only() -> anyhow::Result<()>
{
    let profile = tempfile::tempdir()?;
    let info = || Info {
        pages: 6,
        path: Some(profile.path().join("Reopen.pdf")),
        ..reader().0.info.unwrap()
    };
    let open = || {
        let (ctx, mut doc, rx) = setup(6);
        doc.library = library::Library::load(Some(profile.path()));
        doc.select_tab(Some((1, info())), None);
        doc.page_sizes = vec![vec2(600., 800.); 6];
        for page in 0..6 {
            doc.page_text.insert(page, Some(layer("Short text")));
        }
        (ctx, doc, rx)
    };
    let (_, mut saved, _rx) = open();
    saved.restore_place(Place {
        page: 1,
        continuous: true,
        facing: Facing {
            enabled: true,
            cover: false,
        },
        fit: Fit::Width,
        zoom: 1.,
        x: 0.5,
        y: 0.31,
    });
    saved.save_positions();
    let (ctx, mut doc, _rx) = open();
    frame(&ctx, &mut doc, vec![]);
    frame(&ctx, &mut doc, vec![]);
    assert_eq!(doc.page, 1);
    frame(
        &ctx,
        &mut doc,
        vec![key(Key::R, Modifiers::COMMAND | Modifiers::SHIFT)],
    );
    press(&ctx, &mut doc, Key::PageDown);
    assert_eq!(doc.page, 2);
    for k in [Key::Plus, Key::Plus, Key::Plus, Key::Plus, Key::Num0] {
        frame(&ctx, &mut doc, vec![key(k, Modifiers::COMMAND)]);
        assert_eq!(doc.page, 2);
    }
    Ok(())
}

#[test]
fn column_page_down_then_four_larger_commands_and_reset_never_turns_twice() {
    for continuous in [false, true] {
        for facing in [false, true] {
            let (ctx, mut doc, _rx) = setup(6);
            doc.continuous = continuous;
            doc.facing = Facing {
                enabled: facing,
                cover: facing,
            };
            let long_text = "Lorem ipsum, paragraph text 內文。\r\n".repeat(50);
            for page in 0..6 {
                doc.page_text.insert(page, Some(layer(&long_text)));
            }
            frame(&ctx, &mut doc, vec![]);
            let enter = key(Key::R, Modifiers::COMMAND | Modifiers::SHIFT);
            frame(&ctx, &mut doc, vec![enter]);
            frame(&ctx, &mut doc, vec![]);
            press(&ctx, &mut doc, Key::PageDown);
            assert_eq!(doc.page, 1);
            for (n, (k, mask)) in [
                (Key::Plus, Modifiers::COMMAND),
                (Key::Equals, Modifiers::COMMAND | Modifiers::SHIFT),
                (Key::Plus, Modifiers::COMMAND | Modifiers::SHIFT),
                (Key::Equals, Modifiers::COMMAND),
                (Key::Num0, Modifiers::COMMAND),
            ]
            .into_iter()
            .enumerate()
            {
                frame(&ctx, &mut doc, vec![key(k, mask)]);
                let out = frame(&ctx, &mut doc, vec![]);
                assert_eq!(doc.page, 1);
                assert!(doc.reading.single_column());
                let size = if n == 4 { 20 } else { 22 + n * 2 };
                let expected = format!("還原字級 · 目前 {size}");
                assert!(
                    tree(&out)
                        .nodes
                        .iter()
                        .any(|(_, node)| node.label() == Some(&expected)),
                    "missing {expected}"
                );
                assert_eq!(name(&out), "單欄閱讀正文");
            }
        }
    }
}

#[test]
fn column_can_recover_focus_across_pages_and_unreadable_text() {
    let (ctx, mut doc, _rx) = setup(3);
    for (page, text) in ["Read", "", "Next"].into_iter().enumerate() {
        doc.page_text.insert(page as i32, Some(layer(text)));
    }
    let toggle = key(Key::R, Modifiers::COMMAND | Modifiers::SHIFT);
    frame(&ctx, &mut doc, vec![toggle.clone()]);
    let out = frame(&ctx, &mut doc, vec![]);
    assert_eq!(name(&out), "單欄閱讀正文");
    let out = press(&ctx, &mut doc, Key::PageDown);
    assert!(name(&out).contains("沒有可讀取的文字"));
    press(&ctx, &mut doc, Key::PageDown);
    let out = frame(&ctx, &mut doc, vec![]);
    assert_eq!(name(&out), "單欄閱讀正文");
    assert_eq!(
        copied(&frame(&ctx, &mut doc, vec![Event::Copy])),
        Some("Next")
    );
    frame(&ctx, &mut doc, vec![toggle]);
    let out = frame(&ctx, &mut doc, vec![]);
    assert_eq!(name(&out), "PDF 第 3 頁，共 3 頁");
}

fn layer(text: &str) -> PageText {
    let mut x = 0.1;
    let mut y = 0.1;
    let glyphs = text
        .chars()
        .map(|text| {
            let bounds = Rect::from_min_size(pos2(x, y), vec2(0.025, 0.03));
            if text == '\n' {
                x = 0.1;
                y += 0.05;
            } else {
                x += 0.025;
            }
            Glyph {
                text,
                bounds: (!text.is_whitespace() && !matches!(text, '\u{301}' | 'ﬁ'))
                    .then_some(bounds),
            }
        })
        .collect();
    PageText {
        links: vec![],
        pictures: vec![],
        size: vec2(600., 800.),
        glyphs,
        tilted: vec![],
        runs: vec![],
        objects: vec![],
        annotations: vec![],
        fields: vec![],
    }
}

fn setup(count: i32) -> (Context, Reader, Receiver<Request>) {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let (mut doc, rx) = reader();
    doc.info.as_mut().unwrap().pages = count;
    doc.page_sizes = vec![vec2(600., 800.); count as usize];
    (ctx, doc, rx)
}

fn frame(ctx: &Context, doc: &mut Reader, events: Vec<Event>) -> FullOutput {
    ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(620., 470.))),
            events,
            ..Default::default()
        },
        |ctx| {
            doc.shortcuts(ctx);
            doc.toolbar(ctx);
            #[cfg(windows)]
            doc.speech_bar(ctx);
            doc.footer(ctx);
            doc.sidebar(ctx);
            doc.canvas(ctx);
        },
    )
}

fn key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}
fn press(ctx: &Context, doc: &mut Reader, k: Key) -> FullOutput {
    frame(ctx, doc, vec![key(k, Modifiers::NONE)])
}

fn tree(out: &FullOutput) -> &accesskit::TreeUpdate {
    out.platform_output.accesskit_update.as_ref().unwrap()
}
fn focus(out: &FullOutput) -> &accesskit::Node {
    let update = tree(out);
    &update
        .nodes
        .iter()
        .find(|(id, _)| *id == update.focus)
        .unwrap()
        .1
}
fn name(out: &FullOutput) -> &str {
    focus(out).label().unwrap_or_default()
}
fn copied(out: &FullOutput) -> Option<&str> {
    out.platform_output.commands.iter().find_map(|c| match c {
        OutputCommand::CopyText(s) => Some(s.as_str()),
        _ => None,
    })
}

#[test]
fn caret_exposes_pdf_text_geometry_graphemes_and_native_selection_in_both_layouts() {
    for continuous in [false, true] {
        let (ctx, mut doc, _rx) = setup(3);
        doc.continuous = continuous;
        doc.facing.enabled = continuous;
        doc.page_text.insert(0, Some(layer("甲 e\u{301}\r\nﬁle")));
        frame(&ctx, &mut doc, vec![]);
        press(&ctx, &mut doc, Key::F7);
        let out = frame(&ctx, &mut doc, vec![]);
        assert_eq!(name(&out), "PDF 第 1 頁，共 3 頁");
        let page = focus(&out);
        assert_eq!(page.role(), accesskit::Role::Document);
        assert!(page.is_read_only());
        let text = tree(&out)
            .nodes
            .iter()
            .find(|(_, node)| node.value() == Some("甲 e\u{301}\n"))
            .expect("first text run");
        assert!(text.1.bounds().unwrap().width() > 5.);
        assert_eq!(text.1.character_positions().unwrap().len(), 5);
        assert!(
            tree(&out)
                .nodes
                .iter()
                .any(|(_, n)| n.value() == Some("ﬁle"))
        );
        for expected in ["甲", "甲 ", "甲 e\u{301}"] {
            let out = frame(&ctx, &mut doc, vec![key(Key::ArrowRight, Modifiers::SHIFT)]);
            let selection = focus(&out).text_selection().unwrap();
            assert_eq!(selection.focus.character_index, expected.chars().count());
        }
        let copy = frame(&ctx, &mut doc, vec![Event::Copy]);
        assert_eq!(copied(&copy), Some("甲 e\u{301}"));
        press(&ctx, &mut doc, Key::ArrowDown);
        press(&ctx, &mut doc, Key::Home);
        frame(&ctx, &mut doc, vec![key(Key::End, Modifiers::SHIFT)]);
        assert_eq!(
            copied(&frame(&ctx, &mut doc, vec![Event::Copy])),
            Some("ﬁle")
        );
        frame(&ctx, &mut doc, vec![key(Key::A, Modifiers::COMMAND)]);
        assert_eq!(
            copied(&frame(&ctx, &mut doc, vec![Event::Copy])),
            Some("甲 e\u{301}\nﬁle")
        );
        press(&ctx, &mut doc, Key::Escape);
        assert!(doc.selection.is_none() && doc.keyboard.caret.is_none());
    }
}

#[test]
fn virtualized_page_list_and_long_outline_follow_focus_and_enter() {
    let (ctx, mut doc, _rx) = setup(93);
    doc.info.as_mut().unwrap().outline = (0..93)
        .map(|index| pdf::OutlineItem {
            index,
            title: format!("Chapter {index}"),
            page: Some(index as i32),
            parent: None,
            depth: 0,
        })
        .collect();
    doc.navigate(64);
    frame(&ctx, &mut doc, vec![]);
    press(&ctx, &mut doc, Key::F4);
    let out = frame(&ctx, &mut doc, vec![]);
    assert!(name(&out).contains("65"), "{}", name(&out));
    press(&ctx, &mut doc, Key::End);
    let out = frame(&ctx, &mut doc, vec![]);
    assert!(name(&out).contains("93"), "{}", name(&out));
    press(&ctx, &mut doc, Key::ArrowUp);
    press(&ctx, &mut doc, Key::Enter);
    assert_eq!(doc.page, 91);
    press(&ctx, &mut doc, Key::F5);
    let out = frame(&ctx, &mut doc, vec![]);
    assert!(name(&out).starts_with("Chapter 0"), "{}", name(&out));
    press(&ctx, &mut doc, Key::End);
    let out = frame(&ctx, &mut doc, vec![]);
    assert!(name(&out).starts_with("Chapter 92"), "{}", name(&out));
    press(&ctx, &mut doc, Key::Enter);
    assert_eq!(doc.page, 92);
    frame(&ctx, &mut doc, vec![key(Key::Home, Modifiers::COMMAND)]);
    assert_eq!(doc.page, 0);
    frame(&ctx, &mut doc, vec![key(Key::End, Modifiers::COMMAND)]);
    assert_eq!(doc.page, 92);
}

#[test]
fn search_arrows_exit_and_return_to_text_box_and_select_an_offscreen_hit() {
    let (ctx, mut doc, _rx) = setup(93);
    doc.query = "needle".into();
    doc.results = Some(
        (0..93)
            .map(|page| Match {
                page,
                count: 1,
                excerpt: format!("needle {page}"),
            })
            .collect(),
    );
    doc.match_count = 93;
    frame(&ctx, &mut doc, vec![key(Key::F, Modifiers::COMMAND)]);
    let out = frame(&ctx, &mut doc, vec![]);
    assert_eq!(name(&out), "搜尋文件內容");
    press(&ctx, &mut doc, Key::ArrowDown);
    let out = frame(&ctx, &mut doc, vec![]);
    assert_eq!(focus(&out).description(), Some("needle 0"));
    press(&ctx, &mut doc, Key::ArrowUp);
    let out = frame(&ctx, &mut doc, vec![]);
    assert_eq!(name(&out), "搜尋文件內容");
    press(&ctx, &mut doc, Key::ArrowUp);
    let out = frame(&ctx, &mut doc, vec![]);
    assert_eq!(focus(&out).description(), Some("needle 92"));
    press(&ctx, &mut doc, Key::Enter);
    assert_eq!(doc.page, 92);
}

#[test]
fn jump_field_accepts_a_full_number_and_cancels_without_partial_navigation() {
    let (ctx, mut doc, _rx) = setup(100);
    frame(&ctx, &mut doc, vec![]);
    for (number, finish) in [("72", Key::Enter), ("3", Key::Escape)] {
        let before = doc.page;
        frame(&ctx, &mut doc, vec![key(Key::G, Modifiers::COMMAND)]);
        let out = frame(&ctx, &mut doc, vec![]);
        assert_eq!(name(&out), "前往頁碼");
        frame(&ctx, &mut doc, vec![Event::Text(number.into())]);
        assert_eq!(doc.page, before);
        press(&ctx, &mut doc, finish);
        frame(&ctx, &mut doc, vec![]);
        assert_eq!(doc.page, 71);
    }
}

#[test]
fn column_toggle_respects_input_fields_edit_tools_alt_f4_and_restricted_copy() {
    let (ctx, mut doc, _rx) = setup(1);
    doc.page_text.insert(0, Some(layer("Read only")));
    doc.info.as_mut().unwrap().access.copy = false;
    frame(&ctx, &mut doc, vec![]);
    let toggle = key(Key::R, Modifiers::COMMAND | Modifiers::SHIFT);
    doc.panel = Panel::Hidden;
    frame(&ctx, &mut doc, vec![key(Key::F4, Modifiers::ALT)]);
    assert!(doc.panel == Panel::Hidden);
    doc.editing = true;
    frame(&ctx, &mut doc, vec![toggle.clone()]);
    assert!(!doc.reading.single_column());
    doc.editing = false;
    frame(&ctx, &mut doc, vec![key(Key::F, Modifiers::COMMAND)]);
    frame(&ctx, &mut doc, vec![toggle.clone()]);
    assert!(!doc.reading.single_column());
    press(&ctx, &mut doc, Key::Escape);
    frame(&ctx, &mut doc, vec![]);
    press(&ctx, &mut doc, Key::F7);
    assert!(doc.keyboard.caret.is_none());
    frame(&ctx, &mut doc, vec![toggle.clone()]);
    let out = frame(&ctx, &mut doc, vec![]);
    assert!(doc.reading.single_column());
    assert_eq!(name(&out), "單欄閱讀正文");
    assert_eq!(focus(&out).value(), Some("Read only"));
    assert!(focus(&out).is_read_only());
    assert_eq!(copied(&frame(&ctx, &mut doc, vec![Event::Copy])), None);
    frame(&ctx, &mut doc, vec![toggle]);
    assert!(!doc.reading.single_column());
}

#[test]
fn previous_and_next_choose_opposite_tabs_and_tabs_have_distinct_accessible_names() {
    let (ctx, mut doc, rx) = setup(1);
    for id in 1..=3 {
        let mut info = reader().0.info.unwrap();
        info.path = Some(PathBuf::from(format!("Document-{id}.pdf")));
        doc.select_tab(Some((id, info)), None);
    }
    doc.page_sizes = vec![vec2(600., 800.)];
    let out = frame(&ctx, &mut doc, vec![]);
    assert!(
        tree(&out)
            .nodes
            .iter()
            .any(|(_, node)| node.role() == accesskit::Role::Tab
                && node.label() == Some("Document-3.pdf"))
    );
    for (modifier, expected) in [
        (Modifiers::COMMAND | Modifiers::SHIFT, 2),
        (Modifiers::COMMAND, 1),
    ] {
        doc.busy = false;
        frame(&ctx, &mut doc, vec![key(Key::Tab, modifier)]);
        let dest = rx.try_iter().find_map(|request| {
            if let Request::SelectTab(id) = request {
                Some(id)
            } else {
                None
            }
        });
        assert_eq!(dest, Some(expected));
    }
    doc.busy = false;
    let info = Info {
        path: Some(PathBuf::from("Document-1.pdf")),
        ..reader().0.info.unwrap()
    };
    doc.select_tab(Some((1, info)), None);
    doc.page_sizes = vec![vec2(600., 800.)];
    frame(&ctx, &mut doc, vec![]);
    let out = frame(&ctx, &mut doc, vec![]);
    assert_eq!(name(&out), "Document-1.pdf");
    press(&ctx, &mut doc, Key::ArrowRight);
    let out = frame(&ctx, &mut doc, vec![]);
    assert_eq!(name(&out), "Document-2.pdf");
}

#[test]
fn narrator_arrows_move_focus_by_passage_then_allow_precise_selection() {
    for continuous in [false, true] {
        let (ctx, mut doc, _rx) = setup(1);
        doc.continuous = continuous;
        doc.page_text.insert(
            0,
            Some(layer("  Title   \r\n\r\n沿岸漫步。\r\nA walk by the water")),
        );
        frame(&ctx, &mut doc, vec![]);
        press(&ctx, &mut doc, Key::F7);
        frame(&ctx, &mut doc, vec![]);
        let mut last = None;
        for (key, expected) in [
            (Key::ArrowRight, "Title"),
            (Key::ArrowRight, "沿岸漫步。"),
            (Key::ArrowRight, "A walk by the water"),
            (Key::ArrowLeft, "沿岸漫步。"),
        ] {
            press(&ctx, &mut doc, key);
            let out = frame(&ctx, &mut doc, vec![]);
            assert_eq!(focus(&out).value(), Some(expected));
            assert_eq!(focus(&out).role(), accesskit::Role::Label);
            assert_ne!(last, Some(tree(&out).focus));
            last = Some(tree(&out).focus);
            assert!(doc.selection.is_none());
        }
        frame(&ctx, &mut doc, vec![key(Key::ArrowRight, Modifiers::SHIFT)]);
        let out = frame(&ctx, &mut doc, vec![Event::Copy]);
        assert_eq!(copied(&out), Some("沿"));
        assert_eq!(focus(&out).role(), accesskit::Role::Document);
        press(&ctx, &mut doc, Key::Escape);
        assert!(doc.keyboard.caret.is_none() && doc.selection.is_none());
        frame(&ctx, &mut doc, vec![key(Key::F7, Modifiers::SHIFT)]);
        press(&ctx, &mut doc, Key::ArrowRight);
        let out = frame(&ctx, &mut doc, vec![]);
        assert_eq!(
            focus(&out).text_selection().unwrap().focus.character_index,
            1
        );
        press(&ctx, &mut doc, Key::Escape);
        doc.info.as_mut().unwrap().access.copy = false;
        frame(&ctx, &mut doc, vec![key(Key::F7, Modifiers::SHIFT)]);
        assert!(doc.keyboard.caret.is_none());
    }
}

#[test]
fn narrator_follows_both_arrows_over_pages_and_back_in_each_layout() {
    for (continuous, facing) in [(false, false), (true, false), (false, true), (true, true)] {
        let (ctx, mut doc, _rx) = setup(3);
        doc.continuous = continuous;
        doc.facing.enabled = facing;
        for (page, body) in [
            "Page one\r\nLast one.",
            "Page two\r\nLast two.",
            "Page three",
        ]
        .into_iter()
        .enumerate()
        {
            doc.page_text.insert(page as i32, Some(layer(body)));
        }
        frame(&ctx, &mut doc, vec![]);
        press(&ctx, &mut doc, Key::F7);
        for (key, page, expected) in [
            (Key::ArrowDown, 0, "Page one"),
            (Key::ArrowDown, 0, "Last one."),
            (Key::ArrowDown, 1, "Page two"),
            (Key::ArrowUp, 0, "Last one."),
            (Key::ArrowRight, 1, "Page two"),
            (Key::ArrowRight, 1, "Last two."),
            (Key::ArrowRight, 2, "Page three"),
            (Key::ArrowDown, 2, "Page three"),
            (Key::ArrowLeft, 1, "Last two."),
            (Key::ArrowUp, 1, "Page two"),
            (Key::ArrowUp, 0, "Last one."),
            (Key::ArrowUp, 0, "Page one"),
            (Key::ArrowUp, 0, "Page one"),
            (Key::PageDown, 1, "Page two"),
            (Key::PageUp, 0, "Page one"),
        ] {
            press(&ctx, &mut doc, key);
            for _ in 0..4 {
                frame(&ctx, &mut doc, vec![]);
            }
            let out = frame(&ctx, &mut doc, vec![]);
            assert_eq!(doc.page, page, "{key:?}, {continuous}, {facing}");
            assert_eq!(
                focus(&out).value(),
                Some(expected),
                "{key:?}, {continuous}, {facing}"
            );
            assert!(doc.selection.is_none());
        }
    }
}

#[test]
fn narrator_waits_for_a_text_layer_and_can_cross_a_blank_or_unavailable_page() {
    let (ctx, mut doc, _rx) = setup(4);
    doc.continuous = true;
    doc.page_text.insert(0, Some(layer("Begin")));
    doc.page_text.insert(2, Some(layer(" \r\n")));
    doc.page_text.insert(3, None);
    frame(&ctx, &mut doc, vec![]);
    press(&ctx, &mut doc, Key::F7);
    press(&ctx, &mut doc, Key::ArrowDown);
    press(&ctx, &mut doc, Key::ArrowDown);
    assert_eq!(doc.page, 1);
    press(&ctx, &mut doc, Key::ArrowDown);
    assert_eq!(doc.page, 1);
    doc.page_text
        .insert(1, Some(layer("Arrival.\r\n跨頁完成。")));
    frame(&ctx, &mut doc, vec![]);
    let out = frame(&ctx, &mut doc, vec![]);
    assert_eq!(focus(&out).value(), Some("Arrival."));
    let mut repeated = key(Key::ArrowDown, Modifiers::NONE);
    if let Event::Key { repeat, .. } = &mut repeated {
        *repeat = true;
    }
    for page in [1, 2, 3, 3] {
        frame(&ctx, &mut doc, vec![repeated.clone()]);
        let out = frame(&ctx, &mut doc, vec![]);
        assert_eq!(doc.page, page);
        assert!(doc.keyboard.caret.is_some());
        if page > 1 {
            assert_eq!(focus(&out).description(), Some("本頁沒有可讀取的文字"));
        }
    }
    press(&ctx, &mut doc, Key::ArrowUp);
    press(&ctx, &mut doc, Key::ArrowUp);
    let out = frame(&ctx, &mut doc, vec![]);
    assert_eq!(doc.page, 1);
    assert_eq!(focus(&out).value(), Some("跨頁完成。"));
    press(&ctx, &mut doc, Key::Escape);
    assert!(doc.keyboard.caret.is_none());
}

// Inspect the actual selected card and its clip, including the page number.
// AccessKit can report a card that is almost entirely outside the scroll area.
fn selected_card(out: &FullOutput) -> Option<(Rect, Rect)> {
    out.shapes.iter().find_map(|s| match &s.shape {
        Shape::Rect(r)
            if r.stroke.width == 1.
                && r.rect.left() < 60.
                && (r.rect.height() - 143.).abs() < 0.1 =>
        {
            Some((r.rect, s.clip_rect))
        }
        _ => None,
    })
}

#[test]
fn narrator_turn_reveals_only_the_clipped_part_of_the_active_thumbnail() {
    for (forward, back) in [
        (Key::ArrowDown, Key::ArrowUp),
        (Key::ArrowRight, Key::ArrowLeft),
        (Key::PageDown, Key::PageUp),
    ] {
        let (ctx, mut doc, _rx) = setup(3);
        doc.panel = Panel::Pages;
        doc.page_text.insert(0, Some(layer("First")));
        doc.page_text.insert(1, Some(layer("Second")));
        frame(&ctx, &mut doc, vec![]);
        press(&ctx, &mut doc, Key::F7);
        press(&ctx, &mut doc, Key::ArrowDown);
        let first = frame(&ctx, &mut doc, vec![]);
        let (initial, clip) = selected_card(&first).expect("first card");
        assert!(clip.contains_rect(initial));
        for (key, page, body) in [(forward, 1, "Second"), (back, 0, "First")] {
            press(&ctx, &mut doc, key);
            for _ in 0..4 {
                frame(&ctx, &mut doc, vec![]);
            }
            let out = frame(&ctx, &mut doc, vec![]);
            assert_eq!(doc.page, page);
            assert_eq!(focus(&out).value(), Some(body));
            assert_eq!(doc.keyboard.current(&ctx), Some(Target::Page));
            let (rect, clip) = selected_card(&out).expect("selected card");
            assert!(
                clip.contains_rect(rect),
                "{key:?}, clipped {rect:?} in {clip:?}"
            );
            if page == 1 {
                assert!(
                    clip.bottom() - rect.bottom() <= 12.,
                    "should not center the card"
                );
            } else {
                assert!((initial.top() - rect.top()).abs() < 1.);
            }
        }
    }
}

fn scroll_cards(ctx: &Context, doc: &mut Reader, clip: Rect, amount: f32) {
    frame(
        ctx,
        doc,
        vec![
            Event::PointerMoved(clip.center()),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0., -amount),
                modifiers: Modifiers::NONE,
            },
        ],
    );
    for _ in 0..35 {
        frame(ctx, doc, vec![]);
    }
}

#[test]
fn manual_thumbnail_scroll_survives_repaints_until_the_next_passage_turn() {
    let (ctx, mut doc, _rx) = setup(30);
    doc.panel = Panel::Pages;
    doc.page_text.insert(0, Some(layer("First\r\nLast")));
    doc.page_text.insert(1, Some(layer("Second")));
    frame(&ctx, &mut doc, vec![]);
    press(&ctx, &mut doc, Key::F7);
    press(&ctx, &mut doc, Key::ArrowDown);
    let out = frame(&ctx, &mut doc, vec![]);
    let (_, clip) = selected_card(&out).expect("first card");
    scroll_cards(&ctx, &mut doc, clip, 2400.);
    press(&ctx, &mut doc, Key::ArrowRight);
    let out = frame(&ctx, &mut doc, vec![]);
    assert_eq!(focus(&out).value(), Some("Last"));
    assert!(selected_card(&out).is_none());

    press(&ctx, &mut doc, Key::ArrowRight);
    for _ in 0..4 {
        frame(&ctx, &mut doc, vec![]);
    }
    let out = frame(&ctx, &mut doc, vec![]);
    assert_eq!(focus(&out).value(), Some("Second"));
    let (card, clip) = selected_card(&out).expect("virtual row back in view");
    assert!(clip.contains_rect(card));
    assert!(card.top() - clip.top() <= 12.);
    press(&ctx, &mut doc, Key::F4);
    let out = frame(&ctx, &mut doc, vec![]);
    assert_eq!(name(&out), "第 2 頁");
    assert!(doc.keyboard.caret.is_none());
}

#[test]
fn returning_from_a_slow_page_reveals_the_first_card_after_scrolling_while_loading() {
    let (ctx, mut doc, _rx) = setup(3);
    doc.panel = Panel::Pages;
    doc.page_text.insert(0, Some(layer("First")));
    frame(&ctx, &mut doc, vec![]);
    press(&ctx, &mut doc, Key::F7);
    press(&ctx, &mut doc, Key::ArrowDown);
    press(&ctx, &mut doc, Key::ArrowDown);
    let out = frame(&ctx, &mut doc, vec![]);
    let (second, clip) = selected_card(&out).expect("second card");
    assert!(
        clip.contains_rect(second),
        "second {second:?} inside {clip:?}"
    );
    scroll_cards(&ctx, &mut doc, clip, 94.);
    doc.page_text.insert(1, Some(layer("Second")));
    let out = frame(&ctx, &mut doc, vec![]);
    assert_eq!(focus(&out).value(), Some("Second"));
    let (scrolled, _) = selected_card(&out).unwrap();
    assert!(scrolled.top() < clip.top() + 40.);
    assert!(scrolled.top() < second.top() - 75.);
    press(&ctx, &mut doc, Key::ArrowUp);
    let out = frame(&ctx, &mut doc, vec![]);
    let (first, clip) = selected_card(&out).expect("first card restored");
    assert!(clip.contains_rect(first), "first {first:?} inside {clip:?}");
    assert_eq!(focus(&out).value(), Some("First"));
}

#[test]
fn f7_reveals_first_page_after_f4_on_page_two_and_previous_toolbar_button() {
    let (ctx, mut doc, _rx) = setup(3);
    doc.panel = Panel::Pages;
    doc.continuous = true;
    doc.page_text
        .insert(0, Some(layer("Heading\r\nParagraph.\r\nLast.")));
    doc.page_text.insert(1, Some(layer("Second page.")));
    doc.navigate(1);
    frame(&ctx, &mut doc, vec![]);
    press(&ctx, &mut doc, Key::F4);
    let out = frame(&ctx, &mut doc, vec![]);
    assert_eq!(name(&out), "第 2 頁");
    let previous = tree(&out)
        .nodes
        .iter()
        .find(|(_, n)| n.role() == accesskit::Role::Button && n.label() == Some("上一頁"))
        .expect("toolbar previous page")
        .0;
    frame(
        &ctx,
        &mut doc,
        vec![request(accesskit::Action::Click, previous, None)],
    );
    frame(&ctx, &mut doc, vec![]);
    assert_eq!(doc.page, 0);
    press(&ctx, &mut doc, Key::F7);
    for body in [None, Some("Heading"), Some("Paragraph."), Some("Last.")] {
        if body.is_some() {
            press(&ctx, &mut doc, Key::ArrowDown);
        }
        let out = frame(&ctx, &mut doc, vec![]);
        let (card, clip) = selected_card(&out).expect("first card visible");
        assert!(
            clip.contains_rect(card),
            "clipped {card:?} in {clip:?} at {body:?}"
        );
        assert_eq!(doc.keyboard.current(&ctx), Some(Target::Page));
        if body.is_some() {
            assert_eq!(focus(&out).value(), body);
        }
    }
    let out = frame(&ctx, &mut doc, vec![]);
    let (_, clip) = selected_card(&out).unwrap();
    scroll_cards(&ctx, &mut doc, clip, 125.);
    press(&ctx, &mut doc, Key::ArrowUp);
    let out = frame(&ctx, &mut doc, vec![]);
    assert_eq!(focus(&out).value(), Some("Paragraph."));
    assert!(!selected_card(&out).is_some_and(|(card, clip)| clip.contains_rect(card)));
    press(&ctx, &mut doc, Key::Escape);
    assert!(doc.keyboard.caret.is_none());
}
