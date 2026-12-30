use super::*;
use crate::app::interaction_tests::reader;

fn frame(reader: &mut Reader, ctx: &Context, size: Vec2, events: Vec<Event>) -> FullOutput {
    ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            ..Default::default()
        },
        |ctx| reader.dialogs(ctx),
    )
}

fn visible(out: &FullOutput, size: Vec2, text: &str) -> Pos2 {
    for shape in &out.shapes {
        if let Shape::Text(t) = &shape.shape
            && t.galley.text() == text
        {
            let bounds = t.visual_bounding_rect();
            assert!(
                shape.clip_rect.contains_rect(bounds)
                    && Rect::from_min_size(Pos2::ZERO, size).contains_rect(bounds),
                "{text} at {bounds:?} clipped by {:?} inside {size:?}",
                shape.clip_rect
            );
            return bounds.center();
        }
    }
    panic!("{text} missing in {size:?}");
}

fn pointer(pos: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        },
    ]
}

fn ready(reader: &mut Reader, ctx: &Context) {
    reader.printing.as_mut().unwrap().receive(
        ctx,
        Ok(Box::new(Preview {
            image: ColorImage::filled([192, 256], Color32::WHITE),
            index: 0,
            count: 1,
            pages: vec![Some(0)],
            description: "測試頁面".into(),
            page_frame: Some(UNIT),
        })),
    );
}

#[test]
fn print_preview_respects_permissions_and_does_not_open_a_printer_on_ctrl_p() {
    let (mut reader, requests) = reader();
    reader.info.as_mut().unwrap().access.print = false;
    reader.print();
    assert!(reader.printing.is_none() && requests.try_recv().is_err());
    reader.info.as_mut().unwrap().access.print = true;
    let ctx = Context::default();
    let _ = ctx.run(
        RawInput {
            events: vec![Event::Key {
                key: Key::P,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::COMMAND,
            }],
            ..Default::default()
        },
        |ctx| reader.shortcuts(ctx),
    );
    assert!(reader.printing.is_some());
    frame(&mut reader, &ctx, vec2(1280., 850.), vec![]);
    let Request::PrintPreview { job, .. } = requests.try_recv().unwrap() else {
        panic!("preview expected")
    };
    reader.printing = None;
    assert!(job.cancelled());
    assert!(requests.try_recv().is_err());
}

#[test]
fn print_controls_fit_and_reversed_selection_hits_the_same_region_on_the_worker() {
    for size in [vec2(620., 470.), vec2(1280., 850.)] {
        let (mut reader, requests) = reader();
        let ctx = Context::default();
        appearance::configure(&ctx);
        reader.print();
        for _ in 0..5 {
            frame(&mut reader, &ctx, size, vec![]);
        }
        let mut output = frame(&mut reader, &ctx, size, vec![]);
        for label in [
            "一般",
            "每張多頁",
            "書冊",
            "海報分頁",
            "選取區",
            "取消",
            "列印…",
        ] {
            visible(&output, size, label);
        }
        for label in ["每張多頁", "書冊", "海報分頁", "選取區"] {
            let Request::PrintPreview { job, .. } = requests.try_recv().unwrap() else {
                panic!("preview expected")
            };
            let pos = visible(&output, size, label);
            frame(&mut reader, &ctx, size, pointer(pos, true));
            frame(&mut reader, &ctx, size, pointer(pos, false));
            assert!(job.cancelled(), "old preview alive after {label}");
            for _ in 0..4 {
                output = frame(&mut reader, &ctx, size, vec![]);
            }
            visible(&output, size, "取消");
            visible(&output, size, "列印…");
        }
        let Request::PrintPreview { settings, .. } = requests.try_recv().unwrap() else {
            panic!("region source preview expected")
        };
        assert_eq!(
            settings.mode,
            Mode::Region {
                page: 0,
                area: UNIT
            }
        );
        assert!(!settings.auto_rotate);
        ready(&mut reader, &ctx);
        for _ in 0..5 {
            output = frame(&mut reader, &ctx, size, vec![]);
        }
        let image = reader
            .printing
            .as_ref()
            .unwrap()
            .sheet
            .as_ref()
            .unwrap()
            .texture
            .id();
        let panel = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Mesh(mesh) if mesh.texture_id == image => Some(mesh.calc_bounds()),
                _ => None,
            })
            .unwrap();
        let click = visible(&output, size, "列印…");
        frame(&mut reader, &ctx, size, pointer(click, true));
        frame(&mut reader, &ctx, size, pointer(click, false));
        assert!(
            requests.try_recv().is_err(),
            "whole page printed while choosing area"
        );
        let start = panel.min + panel.size() * 0.8;
        let end = panel.min + panel.size() * 0.2;
        frame(&mut reader, &ctx, size, pointer(start, true));
        frame(&mut reader, &ctx, size, vec![Event::PointerMoved(end)]);
        frame(&mut reader, &ctx, size, pointer(end, false));
        let Request::PrintPreview { settings, .. } = requests.try_recv().unwrap() else {
            panic!("cropped preview expected")
        };
        let Mode::Region { area, .. } = settings.mode else {
            panic!("region expected")
        };
        assert!(
            area.min.distance(pos2(0.2, 0.2)) < 0.002 && area.max.distance(pos2(0.8, 0.8)) < 0.002
        );
        ready(&mut reader, &ctx);
        for _ in 0..3 {
            output = frame(&mut reader, &ctx, size, vec![]);
        }
        let click = visible(&output, size, "列印…");
        frame(&mut reader, &ctx, size, pointer(click, true));
        frame(&mut reader, &ctx, size, pointer(click, false));
        let Request::PrintLayout {
            settings: printed,
            job,
            ..
        } = requests.try_recv().unwrap()
        else {
            panic!("print request expected")
        };
        assert_eq!(printed, settings);
        assert!(reader.busy);
        reader.tools.job.as_ref().unwrap().0.cancel();
        assert!(job.cancelled());
    }
}
