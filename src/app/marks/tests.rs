use super::*;
use crate::app::interaction_tests::reader;

struct Surface {
    ctx: Context,
    size: Vec2,
}

impl Surface {
    fn new(size: Vec2) -> Self {
        let ctx = Context::default();
        appearance::configure(&ctx);
        appearance::apply(
            &ctx,
            if size.x < 800. {
                ThemePreference::Light
            } else {
                ThemePreference::Dark
            },
        );
        ctx.style_mut(|s| s.animation_time = 0.);
        Self { ctx, size }
    }

    fn frame(&self, reader: &mut Reader, events: Vec<Event>) -> FullOutput {
        self.ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                events,
                ..Default::default()
            },
            |ctx| {
                reader.dialogs(ctx);
            },
        )
    }

    fn at(&self, reader: &mut Reader, label: &str) -> Pos2 {
        self.frame(reader, vec![]);
        let frame = self.frame(reader, vec![]);
        frame
            .shapes
            .iter()
            .find_map(|s| {
                if let Shape::Text(t) = &s.shape
                    && t.galley.text() == label
                    && s.clip_rect.contains_rect(t.visual_bounding_rect())
                    && Rect::from_min_size(Pos2::ZERO, self.size)
                        .contains_rect(t.visual_bounding_rect())
                {
                    Some(t.visual_bounding_rect().center())
                } else {
                    None
                }
            })
            .unwrap_or_else(|| panic!("missing or clipped {label} at {:?}", self.size))
    }

    fn click(&self, reader: &mut Reader, label: &str) {
        let pos = self.at(reader, label);
        for pressed in [true, false] {
            self.frame(
                reader,
                vec![Event::PointerMoved(pos), pointer(pos, pressed)],
            );
        }
    }

    fn sign(&self, reader: &mut Reader) {
        let center = self.at(reader, "在這裡手寫，或匯入簽名圖片");
        let start = center - vec2(75., 14.);
        self.frame(
            reader,
            vec![Event::PointerMoved(start), pointer(start, true)],
        );
        self.frame(reader, vec![Event::PointerMoved(center + vec2(-25., 26.))]);
        let end = center + vec2(85., -22.);
        self.frame(reader, vec![Event::PointerMoved(end), pointer(end, false)]);
    }
}

fn pointer(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn drawn_signature_and_symbols_fit_compact_and_full_window() {
    for size in [vec2(620., 470.), vec2(1280., 850.)] {
        let surface = Surface::new(size);
        let (mut app, requests) = reader();
        app.open_marks(&surface.ctx);
        for label in [
            "簽名",
            "簡簽",
            "填表符號",
            "常用資料",
            "匯入圖片…",
            "放到頁面",
            "取消",
        ] {
            surface.at(&mut app, label);
        }
        surface.sign(&mut app);
        surface.click(&mut app, "放到頁面");
        assert!(app.tool == PageTool::Mark);
        assert!(app.marks.store.contains(Slot::Signature));
        assert!(!app.marks.store.contains(Slot::Initials));
        assert!(requests.try_recv().is_err());
        app.place_mark(pos2(0.99, 0.01));
        let Request::Edit(0, Edit::PlaceMark(placement)) = requests.try_recv().unwrap() else {
            panic!("wrong edit")
        };
        assert_eq!(placement.bounds.right(), 1.);
        assert_eq!(placement.bounds.top(), 0.);
        placement.validate(app.pdf_size().unwrap()).unwrap();
        app.busy = false;
        app.open_marks(&surface.ctx);
        surface.click(&mut app, "簡簽");
        surface.sign(&mut app);
        surface.click(&mut app, "取消");
        assert!(!app.marks.store.contains(Slot::Initials));
        assert!(app.tool == PageTool::Select);
        app.open_marks(&surface.ctx);
        surface.click(&mut app, "填表符號");
        for (_, label) in Symbol::ALL {
            surface.click(&mut app, label);
        }
        surface.click(&mut app, "放到頁面");
        assert_eq!(
            app.marks.pending.as_ref().unwrap().width,
            Symbol::Dash.width()
        );
        app.info.as_mut().unwrap().access.edit = false;
        app.place_mark(pos2(0.5, 0.5));
        assert!(requests.try_recv().is_err());
        app.set_tool(PageTool::Select);
        assert!(app.marks.pending.is_none());
    }
}

#[test]
fn no_contact_is_applied_without_a_second_field_specific_confirmation() -> Result<()> {
    let surface = Surface::new(vec2(620., 470.));
    let (mut app, requests) = reader();
    app.info.as_mut().unwrap().access.edit = false;
    app.marks.store.put(Slot::Name, b"Synthetic name", false)?;
    app.marks
        .store
        .put(Slot::Email, b"user@example.invalid", false)?;
    app.draft = Some(TextDraft {
        target: TextTarget::Form {
            widget: 7,
            name: "Mail".into(),
            multiline: false,
        },
        value: "unchanged".into(),
        focus: true,
    });
    surface.click(&mut app, "選用常用資料…");
    surface.click(&mut app, "電郵");
    surface.click(&mut app, "取消");
    assert_eq!(app.draft.as_ref().unwrap().value, "unchanged");
    surface.click(&mut app, "選用常用資料…");
    surface.click(&mut app, "電郵");
    surface.click(&mut app, "放入目前欄位");
    assert_eq!(app.draft.as_ref().unwrap().value, "user@example.invalid");
    assert!(requests.try_recv().is_err());
    surface.click(&mut app, "套用");
    assert!(
        matches!(requests.try_recv(),Ok(Request::Edit(0,Edit::FillForm{
        widget:7,value:FormValue::Text{value,..}
    })) if value=="user@example.invalid")
    );
    assert!(requests.try_recv().is_err());
    Ok(())
}

#[cfg(windows)]
#[test]
fn signature_opt_in_cancel_and_deletion_are_explicit() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let profile = Some(dir.path());
    let surface = Surface::new(vec2(620., 470.));
    let (mut app, requests) = reader();
    app.marks = Marks::new(profile);
    app.open_marks(&surface.ctx);
    surface.sign(&mut app);
    surface.click(&mut app, "在此 Windows 帳戶加密保存此項");
    surface.click(&mut app, "取消");
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 0);
    app.open_marks(&surface.ctx);
    surface.sign(&mut app);
    surface.click(&mut app, "在此 Windows 帳戶加密保存此項");
    surface.click(&mut app, "放到頁面");
    let (png, saved) = Store::new(profile).get(Slot::Signature)?.unwrap();
    assert!(saved);
    Art::decode(&png)?;
    app.marks = Marks::new(profile);
    app.open_marks(&surface.ctx);
    surface.click(&mut app, "刪除此項…");
    surface.click(&mut app, "返回");
    assert!(Store::new(profile).contains(Slot::Signature));
    surface.click(&mut app, "刪除此項…");
    surface.click(&mut app, "確認刪除");
    assert!(!Store::new(profile).contains(Slot::Signature));
    surface.at(&mut app, "在這裡手寫，或匯入簽名圖片");
    assert!(requests.try_recv().is_err());
    Ok(())
}

#[cfg(windows)]
#[test]
fn another_windows_changes_are_neither_overwritten_nor_deleted() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let profile = Some(dir.path());
    let mut other = Store::new(profile);
    other.put(Slot::Name, b"Old name", true)?;
    let surface = Surface::new(vec2(620., 470.));
    let (mut app, _) = reader();
    app.info.as_mut().unwrap().access.edit = false;
    app.marks = Marks::new(profile);
    app.open_marks(&surface.ctx);
    other.put(Slot::Name, b"Updated name", true)?;
    surface.click(&mut app, "確認本項");
    assert!(app.marks.showing());
    surface.click(&mut app, "刪除此項…");
    surface.click(&mut app, "確認刪除");
    assert_eq!(
        other.get(Slot::Name)?.unwrap().0.as_slice(),
        b"Updated name"
    );
    Ok(())
}

#[cfg(windows)]
#[test]
fn an_unreadable_item_cannot_delete_a_replacement_from_another_window() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let profile = Some(dir.path());
    let mut other = Store::new(profile);
    let path = dir.path().join("fill-and-sign").join("signature.dat");
    std::fs::create_dir_all(path.parent().unwrap())?;
    let surface = Surface::new(vec2(620., 470.));
    let (mut app, _) = reader();
    app.marks = Marks::new(profile);
    let replacement = Symbol::Check.art().png()?;
    for valid in [false, true] {
        std::fs::write(&path, b"unreadable original")?;
        app.open_marks(&surface.ctx);
        surface.click(&mut app, "刪除此項…");
        if valid {
            other.put(Slot::Signature, &replacement, true)?;
        } else {
            std::fs::write(&path, b"different unreadable item")?;
        }
        let expected = std::fs::read(&path)?;
        surface.click(&mut app, "確認刪除");
        assert_eq!(std::fs::read(&path)?, expected);
        if valid {
            assert_eq!(
                other.get(Slot::Signature)?.unwrap().0.as_slice(),
                replacement.as_slice()
            );
        }
        surface.click(&mut app, "取消");
    }
    // A damaged item can still be deleted after a fresh explicit confirmation.
    std::fs::write(&path, b"unchanged unreadable item")?;
    app.open_marks(&surface.ctx);
    surface.click(&mut app, "刪除此項…");
    surface.click(&mut app, "確認刪除");
    assert!(!path.try_exists()?);
    Ok(())
}
