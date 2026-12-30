use super::*;
use layout::MM;

fn device() -> Device {
    // US Letter at 300 × 600 DPI with asymmetric hardware margins.
    Device {
        paper: vec2(2550., 6600.),
        area: vec2(2380., 6360.),
        offset: vec2(70., 155.),
        dpi: vec2(300., 600.),
    }
}

#[test]
fn gdi_mapping_honors_non_square_dots_hardware_offsets_and_booklet_rotation() -> Result<()> {
    let size = |_| Ok(vec2(600., 800.));
    let mut settings = Settings::all(4);
    settings.paper.width_mm = 215.9;
    settings.paper.height_mm = 279.4;
    let device = device();
    let (simple, target) = device.ordinary(0, 3);
    let first = simple.side(1, size)?.items[0];
    assert_eq!(first.page, 1);
    let pixels = target.destination(&simple, first);
    let physical = pixels.size() / device.dpi;
    assert!((physical.x / physical.y - 0.75).abs() < 0.001);
    assert!(pixels.center().distance((device.area * 0.5).to_pos2()) <= 1.);
    for long_edge in [false, true] {
        settings.mode = Mode::Booklet {
            right_binding: false,
            sides: Sides::Both,
            flip_long_edge: long_edge,
        };
        let plan = Plan::new(settings, 4, &Job::default(), size)?;
        let frame = device.frame(&plan)?;
        assert!(frame.rotated);
        assert!((frame.paper.min.to_vec2() + device.offset).length() < 0.01);
        assert!((frame.paper.size() - device.paper).length() < 0.01);
        for n in 0..2 {
            let side = plan.side(n, size)?;
            let positions = side
                .items
                .iter()
                .map(|item| frame.destination(&plan, *item))
                .collect::<Vec<_>>();
            assert_eq!(positions.len(), 2);
            assert!(positions[0].max.y <= positions[1].min.y);
            let printable = Rect::from_min_size(Pos2::ZERO, device.area);
            for (piece, area) in side.items.iter().zip(&positions) {
                assert!(printable.contains_rect(*area));
                let physical = area.size() / device.dpi;
                assert!((physical.y / physical.x - 0.75).abs() < 0.002);
                assert_eq!(piece.turns, if long_edge && n == 1 { 2 } else { 0 });
            }
        }
    }
    Ok(())
}

#[test]
fn poster_printing_cannot_silently_shrink_or_clip_tiles() -> Result<()> {
    let size = |_| Ok(vec2(210., 297.) * MM);
    let mut settings = Settings::all(1);
    settings.mode = Mode::Poster {
        scale_percent: 100,
        overlap_mm: 0.,
    };
    settings.margin_mm = 0.;
    let plan = Plan::new(settings, 1, &Job::default(), size)?;
    assert_eq!(plan.count, 1);
    let device = device();
    assert!(device.frame(&plan).is_err());
    settings.margin_mm = 20.;
    let plan = Plan::new(settings, 1, &Job::default(), size)?;
    let frame = device.frame(&plan)?;
    let measured = frame.paper.size() / device.dpi * 25.4;
    assert!((measured - vec2(210., 297.)).length() < 0.001);
    for i in 0..plan.count {
        let piece = plan.side(i, size)?.items[0];
        let area = frame.destination(&plan, piece);
        assert!(Rect::from_min_size(Pos2::ZERO, device.area).contains_rect(area));
        let inches = area.size() / device.dpi;
        assert!((inches * 72. - piece.area.size() * size(0)?).length() < 0.5);
    }
    Ok(())
}

#[test]
fn invalid_ranges_scale_and_unbounded_posters_never_reach_a_printer() {
    let mut options = Settings::all(2);
    let bad = |settings| Plan::new(settings, 2, &Job::default(), |_| Ok(vec2(100., 100.))).is_err();
    assert!(bad(Settings {
        first: -1,
        ..options
    }));
    assert!(bad(Settings { last: 2, ..options }));
    assert!(bad(Settings {
        margin_mm: f32::NAN,
        ..options
    }));
    assert!(bad(Settings {
        margin_mm: 105.,
        ..options
    }));
    for overlap_mm in [-1., f32::NAN, 200.] {
        options.mode = Mode::Poster {
            scale_percent: 100,
            overlap_mm,
        };
        assert!(bad(options));
    }
    options.mode = Mode::Poster {
        scale_percent: 1000,
        overlap_mm: 1.,
    };
    for extent in [1_000_000., f32::MAX, f32::NAN, 0.] {
        assert!(Plan::new(options, 2, &Job::default(), |_| Ok(Vec2::splat(extent))).is_err());
    }
    let job = Job::default();
    assert!(
        Plan::new(options, 2, &job, |_| {
            job.cancel();
            Ok(Vec2::splat(100.))
        })
        .is_err()
    );
}
