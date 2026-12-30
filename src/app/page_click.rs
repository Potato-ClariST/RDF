use super::*;

#[derive(Clone, Copy)]
struct PageClick {
    target: Id,
    tool: PageTool,
    editing: bool,
    time: f64,
    screen: Pos2,
    page: Pos2,
}

impl Reader {
    /// egui 0.33 counts releases across the entire window. A click elsewhere
    /// can turn two clicks on a word into a triple, or two unrelated clicks
    /// into a double. Require consecutive clicks on the same part of the PDF.
    pub(super) fn page_double_click(&self, rect: Rect, response: &Response) -> bool {
        let key = Id::new("rdf-previous-page-click");
        let ctx = &response.ctx;
        if !response.clicked_by(PointerButton::Primary) {
            if response.drag_started() || response.clicked_elsewhere() {
                ctx.data_mut(|d| d.remove::<PageClick>(key));
            }
            return false;
        }
        let Some(screen) = response.interact_pointer_pos() else {
            return false;
        };
        let here = PageClick {
            target: response.id.with((self.active_tab, self.page)),
            tool: self.tool,
            editing: self.editing,
            time: ctx.input(|i| i.time),
            screen,
            page: normalized_position(rect, screen),
        };
        let previous = ctx.data_mut(|data| {
            let last = data.get_temp::<PageClick>(key);
            data.insert_temp(key, here);
            last
        });
        if !(response.double_clicked() || response.triple_clicked()) {
            return false;
        }
        let (delay, distance) = ctx.options(|o| {
            (
                o.input_options.max_double_click_delay,
                o.input_options.max_click_dist,
            )
        });
        // Both releases may land in a busy frame, even when the first press
        // occurred in the previous frame. A stray release cannot start click two.
        let earlier = ctx.input(|i| {
            let mut buttons = i.events.iter().rev().filter_map(|event| match event {
                egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    ..
                } => Some((*pos, *pressed)),
                _ => None,
            });
            buttons.find(|&(_, pressed)| !pressed)?;
            let mut second_press = false;
            for (point, pressed) in buttons {
                if !pressed {
                    return Some((point, second_press));
                }
                second_press = true;
            }
            None
        });
        if let Some((point, second_press)) = earlier {
            return second_press && rect.contains(point) && point.distance(screen) <= distance;
        }
        previous.is_some_and(|last| {
            last.target == here.target
                && last.tool == here.tool
                && last.editing == here.editing
                && (0.0..delay).contains(&(here.time - last.time))
                && last.screen.distance(here.screen) <= distance
                && (rect.min + last.page.to_vec2() * rect.size()).distance(screen) <= distance
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page_text::Glyph;

    fn check(clicks: &[(f64, &[f32])], change_tab: bool) -> bool {
        let (mut reader, _requests) = interaction_tests::reader();
        let ctx = Context::default();
        let size = vec2(600., 800.);
        reader.page_text.insert(
            0,
            Some(PageText {
                links: vec![],
                pictures: vec![],
                tilted: vec![],
                size,
                glyphs: "Monday"
                    .chars()
                    .enumerate()
                    .map(|(n, text)| Glyph {
                        text,
                        bounds: Some(Rect::from_center_size(
                            pos2(0.5 + (n as f32 - 2.) * 0.02, 0.5),
                            vec2(0.02, 0.035),
                        )),
                    })
                    .collect(),
                runs: vec![],
                objects: vec![],
                annotations: vec![],
                fields: vec![],
            }),
        );
        let viewport = Rect::from_min_size(Pos2::ZERO, vec2(1024., 768.));
        let draw = |reader: &mut Reader, time: f64, releases: &[f32]| {
            let mut events = Vec::new();
            for x in releases {
                let pos = viewport.center() + vec2(*x, 0.);
                events.push(egui::Event::PointerMoved(pos));
                for pressed in [true, false] {
                    events.push(egui::Event::PointerButton {
                        pos,
                        pressed,
                        button: PointerButton::Primary,
                        modifiers: Modifiers::NONE,
                    });
                }
                events.push(egui::Event::PointerGone);
            }
            let _ = ctx.run(
                RawInput {
                    screen_rect: Some(viewport),
                    events,
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| reader.canvas(ctx),
            );
        };
        draw(&mut reader, 0., &[]);
        for (n, &(time, clicks)) in clicks.iter().enumerate() {
            if change_tab && n == 1 {
                reader.active_tab = Some(2);
                draw(&mut reader, time - 0.01, &[]);
            }
            draw(&mut reader, time, clicks);
        }
        reader
            .selection
            .is_some_and(|span| span.selected_text(0, reader.active_text().unwrap()) == "Monday")
    }

    #[test]
    fn a_click_elsewhere_does_not_steal_the_next_double_click() {
        assert!(check(
            &[(0.1, &[124.]), (0.60, &[0.]), (0.675, &[0.5])],
            false
        ));
        assert!(check(&[(0.1, &[0., 0.5])], false));
        assert!(check(&[(0.1, &[0.]), (0.18, &[0.5])], false));
    }

    #[test]
    fn two_releases_in_one_frame_require_a_second_press() {
        let (reader, _requests) = interaction_tests::reader();
        for (frames, expected) in [
            (["", "duu"], false),
            (["d", "uu"], false),
            (["d", "udu"], true),
            (["", "dudu"], true),
        ] {
            let ctx = Context::default();
            let rect = Rect::from_min_size(pos2(20., 20.), vec2(500., 500.));
            let mut selected = false;
            for frame in ["", frames[0], frames[1]] {
                let events = frame
                    .chars()
                    .map(|button| egui::Event::PointerButton {
                        pos: rect.center(),
                        pressed: button == 'd',
                        button: PointerButton::Primary,
                        modifiers: Modifiers::NONE,
                    })
                    .collect();
                let _ = ctx.run(
                    RawInput {
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default().show(ctx, |ui| {
                            let response =
                                ui.interact(rect, Id::new("page"), Sense::click_and_drag());
                            selected = reader.page_double_click(rect, &response);
                        });
                    },
                );
            }
            assert_eq!(selected, expected, "{frames:?}");
        }
    }

    #[test]
    fn separate_clicks_are_not_double_clicks() {
        assert!(!check(&[(0.1, &[124.]), (0.18, &[0.])], false));
        assert!(!check(&[(0.1, &[124., 0.])], false));
        assert!(!check(&[(0.1, &[0.]), (0.55, &[0.])], false));
        assert!(!check(&[(0.1, &[0.]), (0.18, &[0.])], true));
    }
}
