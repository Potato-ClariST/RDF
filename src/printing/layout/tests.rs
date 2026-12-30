use super::*;
use eframe::egui::pos2;

fn size(_: i32) -> Result<Vec2> {
    Ok(vec2(600., 800.))
}

fn plan(mode: Mode, count: i32) -> Result<Plan> {
    Plan::new(
        Settings {
            mode,
            ..Settings::all(count)
        },
        count,
        &Job::default(),
        size,
    )
}

#[test]
fn booklet_pads_outer_pages_and_compensates_for_long_edge_duplex() -> Result<()> {
    let layout = |sides, right_binding, flip_long_edge| {
        plan(
            Mode::Booklet {
                sides,
                right_binding,
                flip_long_edge,
            },
            5,
        )
    };
    let all = layout(Sides::Both, false, false)?;
    assert_eq!(all.count, 4);
    assert!(all.sheet.x > all.sheet.y);
    for (n, expected) in [
        [None, Some(0)],
        [Some(1), None],
        [None, Some(2)],
        [Some(3), Some(4)],
    ]
    .into_iter()
    .enumerate()
    {
        let side = all.side(n, size)?;
        assert_eq!(side.pages, expected);
        assert!(
            side.items
                .iter()
                .all(|p| p.turns == 0 && all.content.contains_rect(p.dest))
        );
    }
    let right = layout(Sides::Fronts, true, false)?;
    assert_eq!(right.count, 2);
    assert_eq!(right.side(0, size)?.pages, [Some(0), None]);
    let backs = layout(Sides::Backs, false, true)?;
    assert_eq!(backs.count, 2);
    let back = backs.side(1, size)?;
    assert_eq!(back.pages, [Some(4), Some(3)]);
    assert!(back.items.iter().all(|p| p.turns == 2));
    Ok(())
}

#[test]
fn n_up_keeps_reading_order_rectangles_and_blanks() -> Result<()> {
    for (vertical, reverse, expected) in [
        (false, false, [0, 1, 2, 3]),
        (false, true, [1, 0, 3, 2]),
        (true, false, [0, 2, 1, 3]),
        (true, true, [2, 0, 3, 1]),
    ] {
        let p = plan(
            Mode::Multiple {
                per_sheet: 4,
                vertical,
                reverse,
            },
            5,
        )?;
        assert_eq!(p.count, 2);
        let side = p.side(0, size)?;
        assert_eq!(side.pages, expected.map(Some));
        assert_eq!(side.items.len(), 4);
        for (i, item) in side.items.iter().enumerate() {
            assert!(p.content.contains_rect(item.dest));
            assert!(
                side.items[..i]
                    .iter()
                    .all(|other| !other.dest.intersects(item.dest))
            );
        }
        let last = p.side(1, size)?;
        assert_eq!(last.items.len(), 1);
        assert_eq!(last.items[0].page, 4);
    }
    Ok(())
}

#[test]
fn poster_keeps_exact_scale_and_overlap_with_a_partial_last_tile() -> Result<()> {
    let mut settings = Settings::all(1);
    settings.paper.width_mm = 100.;
    settings.paper.height_mm = 120.;
    settings.mode = Mode::Poster {
        scale_percent: 200,
        overlap_mm: 10.,
    };
    let size = |_| Ok(vec2(90., 60.) * MM);
    let p = Plan::new(settings, 1, &Job::default(), size)?;
    assert_eq!(p.count, 6);
    let tile = |n| p.side(n, size).unwrap().items[0];
    assert_eq!(tile(0).area.min, Pos2::ZERO);
    assert_eq!(tile(5).area.max, pos2(1., 1.));
    assert!(((tile(0).area.max.x - tile(1).area.min.x) * 180. - 10.).abs() < 0.001);
    assert!(((tile(0).area.max.y - tile(3).area.min.y) * 120. - 10.).abs() < 0.001);
    for n in 0..p.count {
        let part = tile(n);
        assert!((part.dest.size() - part.area.size() * size(0)? * 2.).length() < 0.001);
    }
    Ok(())
}

#[test]
fn region_is_bounded_and_never_silently_falls_back_to_a_full_page() -> Result<()> {
    let area = Rect::from_min_max(pos2(0.73, 0.4), pos2(1., 0.8));
    let p = plan(Mode::Region { page: 2, area }, 5)?;
    assert_eq!(p.count, 1);
    let one = p.side(0, size)?;
    assert_eq!(one.items[0].area, area);
    assert_eq!(one.items[0].page, 2);
    for area in [
        UNIT.expand(0.01),
        Rect::NOTHING,
        Rect::from_min_size(Pos2::ZERO, Vec2::ZERO),
    ] {
        assert!(plan(Mode::Region { page: 2, area }, 5).is_err());
    }
    assert!(plan(Mode::Region { page: 5, area }, 5).is_err());
    Ok(())
}
