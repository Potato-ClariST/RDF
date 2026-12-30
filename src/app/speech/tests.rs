//! Exercise the controller with explicit completions and no audio backend.
use super::*;
use crate::app::interaction_tests::reader;
use crate::page_text::Glyph;
use std::sync::mpsc;

fn key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn point(output: &FullOutput, text: &str) -> Pos2 {
    output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(shape) if shape.galley.text() == text => {
                let rect = shape.visual_bounding_rect();
                assert!(
                    s.clip_rect.expand(1.).contains_rect(rect),
                    "{text} clipped by {:?}",
                    s.clip_rect
                );
                Some(rect.center())
            }
            _ => None,
        })
        .unwrap_or_else(|| {
            let labels = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Text(shape) => Some(shape.galley.text()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            panic!("missing {text} among {labels:?}")
        })
}

impl Harness {
    fn frame(&self, doc: &mut Reader, events: Vec<Event>) -> FullOutput {
        self.window_frame(doc, events, true)
    }
    fn window_frame(&self, doc: &mut Reader, events: Vec<Event>, focused: bool) -> FullOutput {
        self.ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(620., 470.))),
                events,
                focused,
                ..Default::default()
            },
            |ctx| {
                doc.shortcuts(ctx);
                doc.toolbar(ctx);
                doc.speech_tick(ctx);
                doc.speech_bar(ctx);
                doc.footer(ctx);
                doc.sidebar(ctx);
                doc.canvas(ctx);
            },
        )
    }
    fn click(&self, doc: &mut Reader, pos: Pos2) -> FullOutput {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(doc, vec![Event::PointerMoved(pos), button(true)]);
        self.frame(doc, vec![button(false)]);
        self.frame(doc, vec![]);
        self.frame(doc, vec![])
    }
}

#[test]
fn automatic_page_turns_keep_the_target_visible_in_each_canvas_layout() {
    for continuous in [true, false] {
        for facing in [true, false] {
            let (mut doc, h) = setup(&["one", "two", "three"]);
            doc.continuous = continuous;
            doc.facing = Facing {
                enabled: facing,
                cover: false,
            };
            doc.zoom_to(if continuous { 0.1 } else { 1.5 });
            h.frame(&mut doc, vec![]);
            h.frame(&mut doc, vec![key(Key::F8, Modifiers::NONE)]);
            for (n, text) in ["one", "two", "three"].into_iter().enumerate() {
                let page = n as i32;
                doc.page_text.insert(page, Some(layer(text)));
                h.frame(&mut doc, vec![]);
                h.frame(&mut doc, vec![]);
                assert_eq!(doc.page, page);
                let view = doc.page_view.unwrap();
                assert_eq!(view.index, page);
                let viewport = Rect::from_min_size(doc.scroll_offset.to_pos2(), view.viewport);
                assert!(view.bounds.intersects(viewport));
                let ticket = h.preparing(text);
                h.events.send(Notice::Ready(ticket, None)).unwrap();
                h.frame(&mut doc, vec![]);
                assert!(matches!(h.calls.try_recv(),Ok(Command::Play(t)) if t==ticket));
                h.events.send(Notice::Finished(ticket)).unwrap();
                h.frame(&mut doc, vec![]);
            }
            h.stopped();
            assert_eq!(doc.speech.message, "已讀完文件");
            assert_eq!(doc.continuous, continuous);
            assert_eq!(doc.facing.enabled, facing);
        }
    }
}

#[test]
fn speech_accessibility_announces_shortcuts_and_rate_while_keyboard_controls_are_active() {
    let (mut doc, h) = setup(&["First line\nSecond"]);
    h.ctx.enable_accesskit();
    h.frame(&mut doc, vec![key(Key::F8, Modifiers::ALT)]);
    assert!(!doc.speech.visible);
    h.frame(&mut doc, vec![key(Key::F8, Modifiers::NONE)]);
    let out = h.frame(&mut doc, vec![]);
    let tree = out.platform_output.accesskit_update.as_ref().unwrap();
    for (name, shortcut) in [
        ("暫停朗讀", Some("F8")),
        ("停止朗讀", Some("Shift+F8")),
        ("停止並關閉朗讀", Some("Ctrl+F8")),
        ("朗讀語音 · Hanhan · zh-TW", None),
        ("朗讀語速 · 100%", None),
    ] {
        let node = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(name))
            .unwrap_or_else(|| panic!("no {name}"));
        assert_eq!(node.1.keyboard_shortcut(), shortcut);
    }
    let rate = tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("朗讀語速 · 100%"))
        .unwrap()
        .0;
    h.frame(
        &mut doc,
        vec![Event::AccessKitActionRequest(accesskit::ActionRequest {
            action: accesskit::Action::Focus,
            target: rate,
            data: None,
        })],
    );
    let out = h.frame(&mut doc, vec![]);
    assert_eq!(out.platform_output.accesskit_update.unwrap().focus, rate);
    h.frame(&mut doc, vec![key(Key::Enter, Modifiers::NONE)]);
    h.frame(&mut doc, vec![]);
    assert!(Popup::is_any_open(&h.ctx));
    h.frame(&mut doc, vec![key(Key::ArrowDown, Modifiers::NONE)]);
    assert_eq!(doc.speech.rate, 125);
    h.frame(&mut doc, vec![key(Key::F8, Modifiers::SHIFT)]);
    assert!(doc.speech.job.is_none());
}

#[test]
fn delayed_voice_list_keeps_tab_on_speech_choices_and_away_from_thumbnails() {
    let (mut doc, h) = setup(&["one", "two", "three"]);
    h.ctx.enable_accesskit();
    let voices = std::mem::take(&mut doc.speech.voices);
    h.frame(&mut doc, vec![]);
    h.frame(&mut doc, vec![key(Key::F8, Modifiers::COMMAND)]);
    for _ in 0..8 {
        h.frame(&mut doc, vec![]);
    }
    h.events.send(Notice::Voices(voices, "TW".into())).unwrap();
    for _ in 0..72 {
        h.frame(&mut doc, vec![]);
    }
    let press = |doc: &mut Reader, k, modifiers| {
        h.frame(doc, vec![key(k, modifiers)]);
        let out = h.frame(doc, vec![]);
        focused_label(&out)
    };
    assert_eq!(focused_label(&h.frame(&mut doc, vec![])), "播放朗讀");
    assert_eq!(
        press(&mut doc, Key::Tab, Modifiers::NONE),
        "朗讀語音 · Hanhan · zh-TW"
    );
    assert_eq!(
        press(&mut doc, Key::ArrowDown, Modifiers::NONE),
        "朗讀語音 · Reader · en-US"
    );
    assert_eq!(
        press(&mut doc, Key::Tab, Modifiers::NONE),
        "朗讀語速 · 100%"
    );
    assert_eq!(
        press(&mut doc, Key::ArrowDown, Modifiers::NONE),
        "朗讀語速 · 125%"
    );
    assert_eq!(
        press(&mut doc, Key::Tab, Modifiers::SHIFT),
        "朗讀語音 · Reader · en-US"
    );
    assert_eq!(press(&mut doc, Key::Tab, Modifiers::SHIFT), "播放朗讀");
    assert_eq!(doc.speech.voice, "US");
    assert_eq!(doc.speech.rate, 125);
    assert_eq!(doc.page, 0);
    assert!(doc.speech.job.is_none());
}

#[test]
fn paused_accesskit_focus_then_arrow_changes_voice_rate_without_enter() {
    for (same_frame, foreground) in [(false, true), (false, false), (true, true), (true, false)] {
        let (mut doc, h) = setup(&["One", "Two", "Three"]);
        h.ctx.enable_accesskit();
        h.frame(&mut doc, vec![key(Key::F8, Modifiers::NONE)]);
        let ticket = h.preparing("One");
        h.events.send(Notice::Ready(ticket, None)).unwrap();
        h.frame(&mut doc, vec![]);
        h.frame(&mut doc, vec![key(Key::F8, Modifiers::NONE)]);
        assert!(doc.speech.job.as_ref().unwrap().paused);
        h.frame(&mut doc, vec![key(Key::F4, Modifiers::NONE)]);
        h.frame(&mut doc, vec![key(Key::F4, Modifiers::NONE)]);
        let out = h.frame(&mut doc, vec![]);
        let tree = out.platform_output.accesskit_update.as_ref().unwrap();
        let rate = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("朗讀語速 · 100%"))
            .unwrap()
            .0;
        let focus = Event::AccessKitActionRequest(accesskit::ActionRequest {
            action: accesskit::Action::Focus,
            target: rate,
            data: None,
        });
        let down = key(Key::ArrowDown, Modifiers::NONE);
        if same_frame {
            h.window_frame(&mut doc, vec![focus, down], foreground);
        } else {
            h.window_frame(&mut doc, vec![focus], foreground);
            for _ in 0..26 {
                h.window_frame(&mut doc, vec![], foreground);
            }
            h.window_frame(&mut doc, vec![down], foreground);
        }
        let out = h.frame(&mut doc, vec![]);
        assert_eq!(
            focused_label(&out),
            "朗讀語速 · 125%",
            "same frame = {same_frame}, foreground = {foreground}"
        );
        assert_eq!(doc.speech.rate, 125);
        assert_eq!(doc.page, 0);
        assert!(doc.speech.job.as_ref().unwrap().paused);
    }
}

#[test]
fn speech_tab_exits_both_ways_and_skips_unavailable_controls() {
    let (mut doc, h) = setup(&["One", "Two", "Three"]);
    h.ctx.enable_accesskit();
    let voices = std::mem::take(&mut doc.speech.voices);
    h.frame(&mut doc, vec![]);
    h.frame(&mut doc, vec![key(Key::F8, Modifiers::COMMAND)]);
    let press = |doc: &mut Reader, k, m| {
        h.frame(doc, vec![key(k, m)]);
        focused_label(&h.frame(doc, vec![]))
    };
    assert_eq!(
        press(&mut doc, Key::Tab, Modifiers::NONE),
        "朗讀語速 · 100%"
    );
    h.events.send(Notice::Voices(voices, "TW".into())).unwrap();
    assert_eq!(focused_label(&h.frame(&mut doc, vec![])), "朗讀語速 · 100%");
    assert_eq!(
        press(&mut doc, Key::Tab, Modifiers::SHIFT),
        "朗讀語音 · Hanhan · zh-TW"
    );
    assert_eq!(press(&mut doc, Key::Tab, Modifiers::SHIFT), "播放朗讀");
    press(&mut doc, Key::Tab, Modifiers::SHIFT);
    let outside = |doc: &Reader| {
        h.ctx.memory(|m| {
            m.focused()
                .is_some_and(|id| !doc.speech.tab_order.contains(&id))
        })
    };
    assert!(outside(&doc));
    assert_eq!(press(&mut doc, Key::Tab, Modifiers::NONE), "播放朗讀");
    assert_eq!(
        press(&mut doc, Key::ArrowRight, Modifiers::NONE),
        "朗讀語音 · Hanhan · zh-TW"
    );
    press(&mut doc, Key::Enter, Modifiers::NONE);
    assert!(Popup::is_any_open(&h.ctx));
    assert_eq!(
        press(&mut doc, Key::Tab, Modifiers::NONE),
        "朗讀語速 · 100%"
    );
    assert!(!Popup::is_any_open(&h.ctx));
    assert_eq!(
        press(&mut doc, Key::End, Modifiers::NONE),
        "朗讀語速 · 200%"
    );
    assert_eq!(
        press(&mut doc, Key::ArrowDown, Modifiers::NONE),
        "朗讀語速 · 200%"
    );
    assert_eq!(
        press(&mut doc, Key::Home, Modifiers::NONE),
        "朗讀語速 · 50%"
    );
    assert_eq!(
        press(&mut doc, Key::ArrowUp, Modifiers::NONE),
        "朗讀語速 · 50%"
    );
    assert_eq!(
        press(&mut doc, Key::Tab, Modifiers::NONE),
        "從本頁朗讀至文件結尾"
    );
    assert_eq!(press(&mut doc, Key::Tab, Modifiers::NONE), "停止並關閉朗讀");
    press(&mut doc, Key::Tab, Modifiers::NONE);
    assert!(outside(&doc));
    assert_eq!(doc.page, 0);
    assert!(doc.speech.job.is_none());
    assert!(doc.keyboard.caret.is_none());
}

fn focused_label(out: &FullOutput) -> String {
    let update = out.platform_output.accesskit_update.as_ref().unwrap();
    update
        .nodes
        .iter()
        .find(|(id, _)| *id == update.focus)
        .and_then(|(_, n)| n.label())
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn ctrl_f8_focus_tab_voice_speed_and_close_without_playback() {
    let (mut doc, h) = setup(&["One"]);
    h.ctx.enable_accesskit();
    h.frame(&mut doc, vec![]);
    h.frame(&mut doc, vec![key(Key::F8, Modifiers::COMMAND)]);
    let mut out = h.frame(&mut doc, vec![]);
    let focused = focused_label;
    assert_eq!(focused(&out), "播放朗讀");
    for _ in 0..6 {
        if focused(&out).starts_with("朗讀語音") {
            break;
        }
        h.frame(&mut doc, vec![key(Key::Tab, Modifiers::NONE)]);
        out = h.frame(&mut doc, vec![]);
    }
    assert_eq!(focused(&out), "朗讀語音 · Hanhan · zh-TW");
    h.frame(&mut doc, vec![key(Key::ArrowDown, Modifiers::NONE)]);
    assert_eq!(doc.speech.voice, "US");
    h.frame(&mut doc, vec![key(Key::Tab, Modifiers::NONE)]);
    out = h.frame(&mut doc, vec![]);
    assert_eq!(focused(&out), "朗讀語速 · 100%");
    h.frame(&mut doc, vec![key(Key::ArrowUp, Modifiers::NONE)]);
    assert_eq!(doc.speech.rate, 75);
    assert!(doc.speech.job.is_none());
    h.frame(&mut doc, vec![key(Key::F8, Modifiers::COMMAND)]);
    out = h.frame(&mut doc, vec![]);
    assert_eq!(focused(&out), "PDF 第 1 頁，共 1 頁");
    assert!(!doc.speech.visible);
    assert!(
        h.calls
            .try_iter()
            .all(|cmd| !matches!(cmd, Command::Play(_)))
    );
}

#[test]
fn compact_real_font_bar_opens_and_controls_current_paragraph_and_rate() {
    let (mut doc, h) = setup(&["First line\nNext line", "end"]);
    h.ctx.set_fonts(crate::fonts::load());
    appearance::configure(&h.ctx);
    appearance::apply(&h.ctx, ThemePreference::Dark);
    h.frame(&mut doc, vec![]);
    let start = h.frame(&mut doc, vec![]);
    let menu = h.click(&mut doc, point(&start, "檢視"));
    point(&menu, "框選快照");
    let bar = h.click(&mut doc, point(&menu, "朗讀"));
    for name in [
        "播放",
        "停止",
        "從本頁",
        "所選文字",
        "Hanhan · zh-TW",
        "語速 100%",
        "關閉",
        "靜音驗證",
    ] {
        point(&bar, name);
    }
    let voices = h.click(&mut doc, point(&bar, "Hanhan · zh-TW"));
    let voice = h.click(&mut doc, point(&voices, "Reader · en-US"));
    assert_eq!(doc.speech.voice, "US");
    let rate = h.click(&mut doc, point(&voice, "語速 100%"));
    point(&rate, "200%");
    let fast = h.click(&mut doc, point(&rate, "150%"));
    point(&fast, "語速 150%");
    let playing = h.click(&mut doc, point(&fast, "播放"));
    point(&playing, "暫停");
    point(&playing, "First line");
    let id = h.preparing("First line");
    h.events
        .send(Notice::Ready(
            id,
            Some(Wave {
                bytes: 112_886,
                duration: Duration::from_secs(3),
                nonzero: true,
            }),
        ))
        .unwrap();
    let started = h.frame(&mut doc, vec![]);
    point(&started, "朗讀中 · 第 1 頁 · 第 1/2 段");
    assert!(matches!(h.calls.try_recv(),Ok(Command::Play(t)) if t==id));
    let pause = h.frame(&mut doc, vec![key(Key::F8, Modifiers::NONE)]);
    point(&pause, "繼續");
    assert!(matches!(h.calls.try_recv(),Ok(Command::Pause(t)) if t==id));
    let play = h.click(&mut doc, point(&pause, "繼續"));
    point(&play, "暫停");
    assert!(matches!(h.calls.try_recv(),Ok(Command::Play(t)) if t==id));
    let stopped = h.frame(&mut doc, vec![key(Key::F8, Modifiers::SHIFT)]);
    point(&stopped, "播放");
    h.stopped();
    h.click(&mut doc, point(&stopped, "關閉"));
    assert!(!doc.speech.visible);
}

#[test]
fn single_column_selection_read_by_shortcut_stops_without_next_page_or_copy() {
    let (mut doc, h) = setup(&["Read only this", "not this"]);
    appearance::configure(&h.ctx);
    h.frame(&mut doc, vec![]);
    let start = h.frame(&mut doc, vec![]);
    let menu = h.click(&mut doc, point(&start, "檢視"));
    let view = h.click(&mut doc, point(&menu, "單欄閱讀"));
    point(&view, "朗讀");
    h.frame(&mut doc, vec![key(Key::A, Modifiers::COMMAND)]);
    assert_eq!(doc.reading.column_selection(), Some("Read only this"));
    let speaking = h.frame(&mut doc, vec![key(Key::F8, Modifiers::NONE)]);
    assert!(
        !speaking
            .platform_output
            .commands
            .iter()
            .any(|c| matches!(c, OutputCommand::CopyText(_)))
    );
    h.finish(&mut doc, "Read only this");
    h.stopped();
    assert_eq!(doc.page, 0);
    assert_eq!(doc.speech.message, "已讀完所選文字");
}

struct Harness {
    ctx: Context,
    pdf: Receiver<Request>,
    calls: Receiver<Command>,
    events: Sender<Notice>,
}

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
                bounds: (!text.is_whitespace()).then_some(bounds),
            })
            .collect(),
        tilted: vec![],
        runs: vec![],
        objects: vec![],
        annotations: vec![],
        fields: vec![],
    }
}

fn setup(pages: &[&str]) -> (Reader, Harness) {
    let (mut doc, pdf) = reader();
    doc.info.as_mut().unwrap().pages = pages.len() as i32;
    doc.page_sizes = vec![vec2(600., 800.); pages.len()];
    doc.active_tab = Some(12);
    for (page, text) in pages.iter().enumerate() {
        doc.page_text.insert(page as i32, Some(layer(text)));
    }
    let (tx, calls) = mpsc::channel();
    let (events, rx) = mpsc::channel();
    doc.speech.client = Some(Client { tx, rx });
    let voices = vec![
        Voice {
            id: "TW".into(),
            name: "Microsoft Hanhan".into(),
            language: "zh-TW".into(),
        },
        Voice {
            id: "US".into(),
            name: "Reader".into(),
            language: "en-US".into(),
        },
    ];
    doc.speech.process(Notice::Voices(voices, "TW".into()));
    (
        doc,
        Harness {
            ctx: Context::default(),
            pdf,
            calls,
            events,
        },
    )
}

impl Harness {
    fn tick(&self, doc: &mut Reader) {
        doc.speech_tick(&self.ctx);
    }
    fn start(&self, doc: &mut Reader) {
        doc.speech_toggle(&self.ctx);
        self.tick(doc);
    }
    fn preparing(&self, expected: &str) -> u64 {
        let Command::Prepare { ticket, text, .. } = self.calls.try_recv().unwrap() else {
            panic!("missing prepare")
        };
        assert_eq!(text, expected);
        ticket
    }
    fn finish(&self, doc: &mut Reader, expected: &str) -> u64 {
        let id = self.preparing(expected);
        self.events.send(Notice::Ready(id, None)).unwrap();
        self.tick(doc);
        assert!(matches!(self.calls.try_recv(),Ok(Command::Play(t)) if t==id));
        self.events.send(Notice::Finished(id)).unwrap();
        self.tick(doc);
        id
    }
    fn stopped(&self) {
        assert!(matches!(self.calls.try_recv(), Ok(Command::Stop)));
        assert!(self.calls.try_recv().is_err());
    }
}

#[test]
fn splits_long_lines_at_sentence_boundaries_and_bounds_unbroken_unicode() {
    let run = "繁".repeat(515);
    let parts = paragraphs(&format!("  A. B.\r\n  \n{run}\nend"));
    assert_eq!(parts[0], "A. B.");
    assert_eq!(parts[1..=3].concat(), run);
    assert_eq!(parts[4], "end");
    assert!(
        parts
            .iter()
            .all(|p| p.chars().count() <= 200 && !p.trim().is_empty())
    );
    assert!(paragraphs("\n \r\n").is_empty());
}

#[test]
fn reverse_selection_crosses_evicted_pages_in_document_order_and_stops_at_the_last_glyph() {
    let (mut doc, h) = setup(&["ABC", "middle", "🍀中文", "not selected"]);
    doc.page = 2;
    doc.selection = Some(TextSpan {
        anchor: (2, 1),
        end: (0, 1),
    });
    doc.page_text.remove(&1);
    h.start(&mut doc);
    assert_eq!(doc.page, 0);
    h.finish(&mut doc, "BC");
    assert_eq!(doc.page, 1);
    h.tick(&mut doc);
    assert!(matches!(h.pdf.try_recv(), Ok(Request::ReadText(1))));
    assert!(h.calls.try_recv().is_err());
    doc.pending_text = None;
    doc.page_text.insert(1, Some(layer("middle")));
    h.tick(&mut doc);
    h.finish(&mut doc, "middle");
    assert_eq!(doc.page, 2);
    h.tick(&mut doc);
    h.finish(&mut doc, "🍀中");
    h.stopped();
    assert!(doc.speech.job.is_none());
    assert_eq!(doc.speech.message, "已讀完所選文字");
    assert_eq!(doc.page, 2);
    assert!(h.pdf.try_recv().is_err());
}

#[test]
fn facing_mode_reads_each_page_skips_blank_pages_and_ignores_duplicate_completions() {
    let (mut doc, h) = setup(&["line 1\r\nline 2", "", "page 3"]);
    doc.facing = Facing {
        enabled: true,
        cover: false,
    };
    h.start(&mut doc);
    let old = h.finish(&mut doc, "line 1");
    h.events.send(Notice::Finished(old)).unwrap();
    h.tick(&mut doc);
    h.finish(&mut doc, "line 2");
    assert_eq!(doc.page, 1);
    h.tick(&mut doc);
    assert_eq!(doc.page, 2);
    h.tick(&mut doc);
    h.finish(&mut doc, "page 3");
    assert!(doc.speech.job.is_none());
    assert!(doc.speech.message.contains("跳過 1 頁"));
    h.stopped();
    assert!(doc.facing.enabled && !doc.dirty());
}

#[test]
fn pause_before_ready_and_speed_or_voice_change_do_not_play_stale_audio() {
    let (mut doc, h) = setup(&["First paragraph\nNext paragraph"]);
    h.start(&mut doc);
    let first = h.preparing("First paragraph");
    doc.speech_toggle(&h.ctx);
    h.events.send(Notice::Ready(first, None)).unwrap();
    h.tick(&mut doc);
    assert!(h.calls.try_recv().is_err());
    doc.speech_toggle(&h.ctx);
    assert!(matches!(h.calls.try_recv(),Ok(Command::Play(t)) if t==first));
    doc.speech_toggle(&h.ctx);
    assert!(matches!(h.calls.try_recv(),Ok(Command::Pause(t)) if t==first));
    doc.speech.voice = "US".into();
    doc.speech.rate = 150;
    doc.speech.changed_voice();
    h.stopped();
    h.events.send(Notice::Finished(first)).unwrap();
    h.events.send(Notice::Ready(first, None)).unwrap();
    h.tick(&mut doc);
    assert!(h.calls.try_recv().is_err());
    doc.speech_toggle(&h.ctx);
    h.tick(&mut doc);
    let Command::Prepare {
        ticket,
        text,
        voice,
        rate,
    } = h.calls.try_recv().unwrap()
    else {
        panic!()
    };
    assert_ne!(ticket, first);
    assert_eq!(voice, "US");
    assert_eq!(rate, 150);
    assert_eq!(text, "First paragraph");
    h.events
        .send(Notice::Failed(Some(first), "stale".into()))
        .unwrap();
    h.tick(&mut doc);
    assert!(doc.speech.job.is_some());
    doc.speech.stop();
    h.stopped();
    h.events.send(Notice::Ready(ticket, None)).unwrap();
    h.tick(&mut doc);
    assert!(h.calls.try_recv().is_err());
}

#[test]
fn permission_manual_page_change_tab_switch_close_and_edits_cancel_the_job() {
    for case in 0..6 {
        let (mut doc, h) = setup(&["Secret text", "page 2"]);
        h.start(&mut doc);
        let id = h.preparing("Secret text");
        match case {
            0 => doc.info.as_mut().unwrap().access.copy = false,
            1 => doc.navigate(1),
            2 => {
                doc.request(Request::SelectTab(25));
            }
            3 => doc.close_tab(),
            4 => doc.invalidate_rendering(pdf::Refresh::Layout),
            _ => {
                let (mut other, _) = reader();
                doc.select_tab(Some((87, other.info.take().unwrap())), Some(12));
            }
        }
        h.events.send(Notice::Ready(id, None)).unwrap();
        h.tick(&mut doc);
        h.stopped();
        assert!(doc.speech.job.is_none());
        if case == 0 {
            doc.speech_toggle(&h.ctx);
            assert!(h.calls.try_recv().is_err());
            assert!(doc.status.contains("不允許"));
        }
    }
}

#[test]
fn missing_selection_never_falls_back_to_reading_the_whole_page() {
    let (mut doc, h) = setup(&["not selected"]);
    doc.speech.selection_only = Some(true);
    h.start(&mut doc);
    assert!(doc.speech.job.is_none());
    assert!(h.calls.try_recv().is_err());
    assert!(doc.speech.message.contains("請先選取"));
}

#[test]
fn blank_scans_and_read_errors_do_not_send_text_to_the_synthesizer() {
    for failed in [true, false] {
        let (mut doc, h) = setup(&[""]);
        if failed {
            doc.page_text.insert(0, None);
        }
        h.start(&mut doc);
        h.stopped();
        assert!(doc.speech.job.is_none());
        assert!(doc.speech.message.contains(if failed {
            "未能讀取"
        } else {
            "沒有可朗讀"
        }));
    }
}
