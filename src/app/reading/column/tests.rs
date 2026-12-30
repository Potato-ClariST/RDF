use super::*;
use crate::app::interaction_tests::reader;
use crate::app::reading::tests::{Store, at, label};
use crate::page_text::Glyph;
use eframe::Storage;

fn layer(text: &str) -> PageText {
    let bounds = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
    PageText {
        links: vec![],
        pictures: vec![],
        size: vec2(600., 800.),
        glyphs: text
            .chars()
            .map(|text| Glyph {
                text,
                bounds: (!text.is_whitespace() && !matches!(text, '\u{301}' | 'ﬁ'))
                    .then_some(bounds),
            })
            .collect(),
        tilted: vec![],
        runs: vec![],
        objects: vec![],
        annotations: vec![],
        fields: vec![],
    }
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

fn frame(ctx: &Context, doc: &mut Reader, width: f32, events: Vec<Event>) -> FullOutput {
    ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 470.))),
            events,
            ..Default::default()
        },
        |ctx| {
            doc.shortcuts(ctx);
            doc.toolbar(ctx);
            doc.footer(ctx);
            doc.sidebar(ctx);
            doc.canvas(ctx);
        },
    )
}

fn click(ctx: &Context, doc: &mut Reader, pos: Pos2) -> FullOutput {
    frame(
        ctx,
        doc,
        620.,
        vec![Event::PointerMoved(pos), at(pos, true)],
    );
    frame(ctx, doc, 620., vec![at(pos, false)]);
    frame(ctx, doc, 620., vec![]);
    frame(ctx, doc, 620., vec![])
}

fn copied(frame: &FullOutput) -> Vec<&str> {
    frame
        .platform_output
        .commands
        .iter()
        .filter_map(|command| match command {
            OutputCommand::CopyText(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn column_preserves_native_order_crlf_and_unboxed_combining_marks_and_ligatures() {
    assert_eq!(
        page_text(&layer(
            "繁體中文\r\nﬁle e\u{301}\r\n\r\n123\0\rLine 4  \r\n"
        )),
        "繁體中文\nﬁle e\u{301}\n\n123\nLine 4"
    );
    assert_eq!(page_text(&layer(" \r\n\t\0")), "");
}

#[test]
fn column_font_is_bounded_and_persisted_independently_of_pdf_zoom() {
    let mut settings = Settings::default();
    let mut storage = Store::default();
    for invalid in ["NaN", "inf", "999", "0", "-1", "letters"] {
        storage.set_string(SIZE_KEY, invalid.to_owned());
        settings.load(Some(&storage));
        assert_eq!(settings.column.size, DEFAULT_SIZE);
    }
    for (input, expected) in [(89., MAX_SIZE), (-3., MIN_SIZE), (24.7, 25.)] {
        settings.column.resize(input);
        settings.column.active = true;
        settings.save(&mut storage);
        let mut restored = Settings::default();
        restored.load(Some(&storage));
        assert_eq!(restored.column.size, expected);
        assert!(!restored.single_column());
    }
}

#[test]
fn compact_view_menu_reading_size_and_return_preserve_pdf_position_and_contrast() {
    let ctx = Context::default();
    appearance::configure(&ctx);
    appearance::apply(&ctx, ThemePreference::Dark);
    let (mut doc, _requests) = reader();
    doc.info.as_mut().unwrap().pages = 8;
    doc.facing = Facing {
        enabled: true,
        cover: true,
    };
    doc.page_sizes = vec![vec2(600., 800.); 8];
    doc.navigate(2);
    doc.zoom_to(1.375);
    doc.page_text.insert(2, Some(layer("A short text")));
    doc.change_paper(PaperColors::HighContrast);
    frame(&ctx, &mut doc, 620., vec![]);
    let mut place = doc.current_place();
    place.y = 0.35;
    doc.restore_place(place);
    let start = frame(&ctx, &mut doc, 620., vec![]);
    let original = doc.current_place();
    let menu = click(&ctx, &mut doc, label(&start, "檢視"));
    label(&menu, "框選快照");
    let view = click(&ctx, &mut doc, label(&menu, "單欄閱讀"));
    assert!(doc.reading.single_column());
    label(&view, "字級 20");
    label(&view, "第 3 / 8 頁");
    label(&view, "A short text");
    let enlarged = click(&ctx, &mut doc, label(&view, "A+"));
    label(&enlarged, "字級 22");
    let pointer = label(&enlarged, "A short text");
    let hover = frame(&ctx, &mut doc, 620., vec![Event::PointerMoved(pointer)]);
    assert_eq!(hover.platform_output.cursor_icon, CursorIcon::None);
    let reset = click(&ctx, &mut doc, label(&hover, "字級 22"));
    label(&reset, "字級 20");
    click(&ctx, &mut doc, label(&reset, "返回原頁"));
    assert!(!doc.reading.single_column());
    assert_eq!(doc.current_place(), original);
    assert!(!doc.dirty());
}

#[test]
fn each_turn_is_one_page_even_in_spreads_and_stale_selections_never_cross_pages() {
    let ctx = Context::default();
    let (mut doc, _requests) = reader();
    doc.facing = Facing {
        enabled: true,
        cover: false,
    };
    doc.info.as_mut().unwrap().pages = 9;
    doc.page_sizes = vec![vec2(600., 800.); 9];
    for page in 0..9 {
        doc.page_text
            .insert(page, Some(layer(&format!("page {page}"))));
    }
    doc.enter_column();
    frame(&ctx, &mut doc, 720., vec![]);
    assert!(doc.page_text.len() <= 3);
    frame(&ctx, &mut doc, 720., vec![key(Key::A, Modifiers::COMMAND)]);
    assert_eq!(doc.reading.column.selected(), Some("page 0"));
    let copied_page = frame(&ctx, &mut doc, 720., vec![Event::Copy]);
    assert_eq!(copied(&copied_page), ["page 0"]);
    let turned = frame(
        &ctx,
        &mut doc,
        720.,
        vec![key(Key::PageDown, Modifiers::NONE)],
    );
    assert_eq!(doc.page, 1);
    label(&turned, "page 1");
    assert_eq!(doc.reading.column.selected(), None);
    let copied_page = frame(&ctx, &mut doc, 720., vec![Event::Copy]);
    assert_eq!(copied(&copied_page), ["page 1"]);
    frame(
        &ctx,
        &mut doc,
        720.,
        vec![key(Key::PageUp, Modifiers::NONE)],
    );
    assert_eq!(doc.page, 0);
    frame(
        &ctx,
        &mut doc,
        720.,
        vec![key(Key::Escape, Modifiers::NONE)],
    );
    assert!(!doc.reading.single_column());
    assert!(doc.reading.column.page.is_none());
}

#[test]
fn denied_copy_exposes_accessible_reading_without_clipboard_or_selection() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    let (mut doc, _requests) = reader();
    doc.info.as_mut().unwrap().access.copy = false;
    doc.page_text.insert(0, Some(layer("Accessible reading")));
    doc.enter_column();
    let start = frame(&ctx, &mut doc, 1024., vec![]);
    label(&start, "此文件不允許複製文字");
    label(&start, "Accessible reading");
    let update = start.platform_output.accesskit_update.unwrap();
    assert!(
        update
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some("Accessible reading")
                || node.value() == Some("Accessible reading"))
    );
    let select = frame(&ctx, &mut doc, 1024., vec![key(Key::A, Modifiers::COMMAND)]);
    assert!(copied(&select).is_empty());
    assert!(doc.reading.column.selected().is_none());
    let result = frame(&ctx, &mut doc, 1024., vec![Event::Copy]);
    assert!(copied(&result).is_empty());
    assert_eq!(doc.status, "此文件不允許複製文字");
    assert!(TextEdit::load_state(&ctx, text_id()).is_none());
}

#[test]
fn real_fonts_and_chinese_pointer_selection_work_on_all_paper_colors() {
    let ctx = Context::default();
    ctx.set_fonts(crate::fonts::load());
    ctx.enable_accesskit();
    appearance::configure(&ctx);
    let text = "選取繁體中文與 English";
    for paper in [
        PaperColors::Original,
        PaperColors::Dark,
        PaperColors::HighContrast,
    ] {
        let (mut doc, _requests) = reader();
        doc.info.as_mut().unwrap().pages = 12345;
        doc.page = 12343;
        doc.page_text.insert(doc.page, Some(layer(text)));
        doc.change_paper(paper);
        doc.enter_column();
        frame(&ctx, &mut doc, 620., vec![]);
        let view = frame(&ctx, &mut doc, 620., vec![]);
        label(&view, "返回原頁");
        label(&view, "第 12344 / 12345 頁");
        let tree = view.platform_output.accesskit_update.as_ref().unwrap();
        assert!(
            tree.nodes
                .iter()
                .any(|(_, n)| n.label() == Some("單欄閱讀正文") && n.is_read_only())
        );
        assert!(
            tree.nodes
                .iter()
                .any(|(_, n)| n.value().is_some_and(|v| v.contains("繁體中文")))
        );
        let glyphs = view
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == text => Some(t),
                _ => None,
            })
            .unwrap();
        assert_eq!(glyphs.galley.job.sections[0].format.color, paper.ink());
        let position = |i| {
            glyphs.pos
                + glyphs
                    .galley
                    .pos_from_cursor(CCursor::new(i))
                    .center()
                    .to_vec2()
        };
        let from = position(6);
        let to = position(2);
        frame(
            &ctx,
            &mut doc,
            620.,
            vec![Event::PointerMoved(from), at(from, true)],
        );
        frame(&ctx, &mut doc, 620., vec![Event::PointerMoved(to)]);
        frame(&ctx, &mut doc, 620., vec![at(to, false)]);
        assert_eq!(doc.reading.column.selected(), Some("繁體中文"));
        let marked = frame(&ctx, &mut doc, 620., vec![Event::Copy]);
        assert_eq!(copied(&marked), ["繁體中文"]);
        frame(&ctx, &mut doc, 620., vec![Event::Text("修改".into())]);
        assert_eq!(doc.reading.column.page.as_ref().unwrap().body, text);
        assert!(!doc.dirty());
    }
}

#[test]
fn reflow_keeps_the_first_visible_line_on_width_and_size_changes() {
    for copy in [true, false] {
        let ctx = Context::default();
        let (mut doc, _requests) = reader();
        doc.info.as_mut().unwrap().access.copy = copy;
        let text = "0123456789\n".repeat(220);
        doc.page_text.insert(0, Some(layer(&text)));
        doc.enter_column();
        frame(&ctx, &mut doc, 780., vec![]);
        let scroll = |modifiers, amount| Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0., amount),
            modifiers,
        };
        let pos = Event::PointerMoved(pos2(492., 300.));
        frame(
            &ctx,
            &mut doc,
            780.,
            vec![pos.clone(), scroll(Modifiers::NONE, -740.)],
        );
        for _ in 0..36 {
            frame(&ctx, &mut doc, 780., vec![]);
        }
        let first = |doc: &Reader| {
            doc.reading
                .column
                .page
                .as_ref()
                .unwrap()
                .anchor
                .as_ref()
                .unwrap()
                .cursor
                .index
        };
        let anchor = first(&doc);
        assert!(anchor > 150, "scroll anchor {anchor}");
        frame(&ctx, &mut doc, 780., vec![pos.clone(), Event::Zoom(1.7)]);
        assert_eq!(doc.reading.column.size.round(), 34.);
        for _ in 0..3 {
            frame(&ctx, &mut doc, 780., vec![]);
        }
        assert!(
            first(&doc).abs_diff(anchor) <= 11,
            "after zoom {} expected {anchor}",
            first(&doc)
        );
        for _ in 0..3 {
            frame(&ctx, &mut doc, 620., vec![]);
        }
        assert!(first(&doc).abs_diff(anchor) <= 11);
        frame(
            &ctx,
            &mut doc,
            620.,
            vec![key(Key::Num0, Modifiers::COMMAND)],
        );
        assert_eq!(doc.reading.column.size, DEFAULT_SIZE);
        frame(
            &ctx,
            &mut doc,
            620.,
            vec![pos, scroll(Modifiers::CTRL, 12.)],
        );
        assert!(doc.reading.column.size > DEFAULT_SIZE);
        assert_eq!(doc.zoom, 1.);
    }
}

#[test]
fn edit_mode_and_tab_change_discard_column_text_and_never_expose_stale_content() {
    let ctx = Context::default();
    let (mut doc, _requests) = reader();
    doc.active_tab = Some(1);
    doc.page_text.insert(0, Some(layer("first tab")));
    doc.enter_column();
    let first = frame(&ctx, &mut doc, 620., vec![]);
    click(&ctx, &mut doc, label(&first, "編輯"));
    assert!(doc.editing && !doc.reading.single_column());
    assert!(doc.reading.column.page.is_none());
    doc.enter_column();
    frame(&ctx, &mut doc, 620., vec![]);
    assert!(!doc.editing);
    let (mut other, _) = reader();
    doc.select_tab(Some((2, other.info.take().unwrap())), Some(1));
    assert!(!doc.reading.single_column());
    assert!(doc.reading.column.page.is_none());
    assert!(copied(&frame(&ctx, &mut doc, 620., vec![Event::Copy])).is_empty());
}

#[test]
fn scan_blank_loading_and_error_are_distinct_and_do_not_fake_recognition() {
    let ctx = Context::default();
    let (mut doc, requests) = reader();
    doc.enter_column();
    let loading = frame(&ctx, &mut doc, 1024., vec![]);
    label(&loading, "正在讀取文字…");
    assert!(matches!(requests.try_recv(), Ok(Request::ReadText(0))));
    doc.pending_text = None;
    doc.page_text.insert(0, None);
    label(
        &frame(&ctx, &mut doc, 1024., vec![]),
        "未能讀取本頁文字，請返回原頁查看。",
    );
    doc.page_text.insert(0, Some(layer(" \r\n")));
    label(
        &frame(&ctx, &mut doc, 1024., vec![]),
        "本頁沒有可讀取的文字，請返回原頁查看。",
    );
    let mut scan = layer("");
    scan.pictures.push(Picture {
        index: 0,
        bounds: Rect::EVERYTHING,
    });
    doc.reading.refresh_column();
    doc.page_text.insert(0, Some(scan));
    let view = frame(&ctx, &mut doc, 1024., vec![]);
    label(
        &view,
        "這是掃描或圖片頁，目前沒有可讀取的文字。請返回原頁查看，或先使用文字辨識。",
    );
    assert!(copied(&frame(&ctx, &mut doc, 1024., vec![Event::Copy])).is_empty());
}
