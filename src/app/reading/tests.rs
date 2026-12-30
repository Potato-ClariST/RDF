use super::super::interaction_tests::reader;
use super::*;

#[derive(Default)]
pub(super) struct Store(HashMap<String, String>);

impl eframe::Storage for Store {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.to_owned(), value);
    }
    fn flush(&mut self) {}
}

#[test]
fn paper_preference_is_independent_of_ui_theme_and_unknown_values_fall_back_safely() {
    let (mut doc, _requests) = reader();
    let mut storage = Store::default();
    storage.0.insert(PAPER_KEY.to_owned(), "unknown".to_owned());
    doc.reading.load(Some(&storage));
    assert_eq!(doc.reading.paper, PaperColors::Original);
    for choice in [
        PaperColors::Dark,
        PaperColors::HighContrast,
        PaperColors::Original,
    ] {
        doc.change_paper(choice);
        doc.reading.save(&mut storage);
        assert_eq!(storage.0.len(), 1);
        let mut next = Settings::default();
        next.load(Some(&storage));
        assert_eq!(next.paper, choice);
        assert_eq!(doc.theme, ThemePreference::Light);
    }
}

#[test]
fn changing_paper_keeps_thumbnails_and_ignores_stale_full_page_results() {
    let (mut doc, requests) = reader();
    let ctx = Context::default();
    let (tx, rx) = std::sync::mpsc::channel();
    doc.rx = rx;
    let main = Render {
        page: 0,
        width: 512,
    };
    let thumb = Render {
        page: 0,
        width: THUMB_WIDTH,
    };
    let image = || Ok(ColorImage::filled([4, 4], Color32::WHITE));
    doc.queue_render(main);
    doc.change_paper(PaperColors::Dark);
    doc.queue_render(main);
    doc.queue_render(thumb);
    assert!(matches!(requests.try_recv(),Ok(Request::Draw(k)) if k==main));
    assert!(matches!(requests.try_recv(),Ok(Request::Draw(k)) if k==thumb));
    assert!(requests.try_recv().is_err());
    tx.send(PdfEvent::Drawn(main, image())).unwrap();
    tx.send(PdfEvent::Drawn(thumb, image())).unwrap();
    doc.process_events(&ctx);
    assert_eq!(doc.textures.len(), 1);
    assert!(doc.textures.contains_key(&thumb));
    assert!(doc.pending.is_empty());
    doc.queue_render(main);
    assert!(matches!(requests.try_recv(),Ok(Request::DrawView(k,PaperColors::Dark)) if k==main));
    doc.change_paper(PaperColors::HighContrast);
    tx.send(PdfEvent::ViewDrawn(main, PaperColors::Dark, image()))
        .unwrap();
    doc.process_events(&ctx);
    assert!(!doc.textures.contains_key(&main));
    doc.queue_render(main);
    assert!(
        matches!(requests.try_recv(),Ok(Request::DrawView(k,PaperColors::HighContrast)) if k==main)
    );
    tx.send(PdfEvent::ViewDrawn(
        main,
        PaperColors::HighContrast,
        image(),
    ))
    .unwrap();
    doc.process_events(&ctx);
    assert!(doc.textures.contains_key(&main));
    doc.change_paper(PaperColors::Original);
    assert!(!doc.textures.contains_key(&main));
    assert!(doc.textures.contains_key(&thumb));
    doc.queue_render(main);
    assert!(matches!(requests.try_recv(),Ok(Request::Draw(k)) if k==main));
    assert!(!doc.busy && !doc.dirty());
}

fn luminance(color: Color32) -> f32 {
    let linear = |v: u8| {
        let c = f32::from(v) / 255.;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
}

#[test]
fn text_keeps_contrast_through_selection_and_the_cursor_keeps_both_outlines() {
    let contrast = |a, b| {
        let a = luminance(a) + 0.05;
        let b = luminance(b) + 0.05;
        a.max(b) / a.min(b)
    };
    for paper in [PaperColors::Dark, PaperColors::HighContrast] {
        let settings = Settings {
            paper,
            ..Default::default()
        };
        let background = paper.paper();
        let ink = paper.ink();
        let tint = settings.selection();
        assert!(contrast(ink, background) > 12.);
        assert!(contrast(ink.blend(tint), background.blend(tint)) >= 4.5);
        assert!(contrast(background, background.blend(tint)) > 1.6);
    }
    let ctx = Context::default();
    let out = ctx.run(RawInput::default(), |ctx| {
        let painter = ctx.layer_painter(LayerId::background());
        paint_cursor(&painter, pos2(50., 50.), PageCursor::Text);
    });
    for color in [Color32::WHITE, Color32::BLACK] {
        assert!(
            out.shapes
                .iter()
                .any(|s| matches!(s.shape,Shape::LineSegment{stroke,..} if stroke.color==color))
        );
    }
}

pub(super) fn label(frame: &FullOutput, name: &str) -> Pos2 {
    frame
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == name => {
                let bounds = t.visual_bounding_rect();
                assert!(
                    s.clip_rect.expand(1.).contains_rect(bounds),
                    "{name}: {bounds:?} clipped by {:?}",
                    s.clip_rect
                );
                Some(bounds.center())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing {name}"))
}

pub(super) fn at(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn appearance_menu_keeps_a_zoomed_right_hand_page_in_both_modes() {
    for (continuous, theme) in [
        (true, ThemePreference::Light),
        (false, ThemePreference::Dark),
    ] {
        let (mut doc, _requests) = reader();
        doc.info.as_mut().unwrap().pages = 6;
        doc.continuous = continuous;
        doc.facing = Facing {
            enabled: true,
            cover: true,
        };
        doc.page_sizes = vec![vec2(600., 800.); 6];
        doc.navigate(2);
        doc.zoom_to(1.375);
        let ctx = Context::default();
        appearance::configure(&ctx);
        appearance::apply(&ctx, theme);
        let draw = |doc: &mut Reader, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(620., 470.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    doc.toolbar(ctx);
                    doc.canvas(ctx);
                },
            )
        };
        let click = |doc: &mut Reader, pos| {
            draw(doc, vec![Event::PointerMoved(pos), at(pos, true)]);
            draw(doc, vec![at(pos, false)]);
            draw(doc, vec![]);
            draw(doc, vec![])
        };
        draw(&mut doc, vec![]);
        let mut start = doc.current_place();
        start.y = 0.3;
        doc.restore_place(start);
        draw(&mut doc, vec![]);
        let saved = doc.current_place();
        for (title, paper) in [
            ("深色紙張", PaperColors::Dark),
            ("高對比", PaperColors::HighContrast),
            ("原色", PaperColors::Original),
        ] {
            let menu = label(&draw(&mut doc, vec![]), "外觀");
            let open = click(&mut doc, menu);
            label(&open, "文件顏色");
            let button = label(&open, title);
            let result = click(&mut doc, button);
            assert_eq!(doc.current_place(), saved);
            assert_eq!(doc.reading.paper, paper);
            assert!(result.shapes.iter().any(|s|matches!(&s.shape,Shape::Rect(r) if r.fill==paper.paper() && r.rect.width()>1000.)));
            assert!(doc.pending.len() <= 3);
        }
    }
}
