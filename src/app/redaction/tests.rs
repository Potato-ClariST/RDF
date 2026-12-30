use super::*;

fn visible(out: &FullOutput, label: &str) -> Pos2 {
    out.shapes
        .iter()
        .find_map(|shape| {
            if let Shape::Text(text) = &shape.shape
                && text.galley.text() == label
                && shape.clip_rect.contains_rect(text.visual_bounding_rect())
            {
                Some(text.visual_bounding_rect().center())
            } else {
                None
            }
        })
        .unwrap_or_else(|| panic!("clipped {label}"))
}

fn pointer(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

struct Harness {
    ctx: Context,
    reader: Reader,
    size: Vec2,
    origin: Pos2,
    requests: Receiver<Request>,
}

impl Harness {
    fn new(size: Vec2, theme: Theme) -> Self {
        let (mut reader, requests) = crate::app::interaction_tests::reader();
        let info = reader.info.as_mut().unwrap();
        info.pages = 5;
        info.dirty = true;
        info.path = Some(PathBuf::from("source.pdf"));
        reader.page_sizes = vec![vec2(600., 800.); 5];
        reader.continuous = true;
        reader.fit = Fit::Page;
        let ctx = Context::default();
        appearance::configure(&ctx);
        ctx.set_theme(theme);
        Self {
            ctx,
            reader,
            size,
            origin: Pos2::ZERO,
            requests,
        }
    }
    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        self.focus_frame(true, events)
    }
    fn focus_frame(&mut self, focused: bool, events: Vec<Event>) -> FullOutput {
        let r = &mut self.reader;
        self.ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                focused,
                events,
                ..Default::default()
            },
            |ctx| {
                if !r.dialog_open() {
                    if r.redactions.is_some() {
                        r.redaction_keys(ctx);
                    } else {
                        r.shortcuts(ctx);
                    }
                }
                r.toolbar(ctx);
                r.footer(ctx);
                r.sidebar(ctx);
                self.origin = ctx.available_rect().min;
                r.canvas(ctx);
                r.tools_dialogs(ctx);
                r.redaction_dialog(ctx);
            },
        )
    }
    fn screen(&mut self) -> FullOutput {
        self.frame(vec![]);
        self.frame(vec![])
    }
    fn click(&mut self, label: &str) {
        let pos = visible(&self.screen(), label);
        assert!(
            Rect::from_min_size(Pos2::ZERO, self.size).contains(pos),
            "{label} outside window"
        );
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![pointer(pos, pressed)]);
        }
    }
    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
    }
    fn begin_drag(&mut self, start: Pos2, end: Pos2) -> Pos2 {
        self.screen();
        let reader = &self.reader;
        let page = reader.page;
        let paper = reader
            .strip
            .as_ref()
            .unwrap()
            .page(page as usize)
            .translate(self.origin.to_vec2() - reader.scroll_offset);
        let from = paper.lerp_inside(start.to_vec2());
        let to = paper.lerp_inside(end.to_vec2());
        self.frame(vec![Event::PointerMoved(from), pointer(from, true)]);
        self.frame(vec![Event::PointerMoved(from.lerp(to, 0.5))]);
        assert!(self.reader.drag_box.is_some());
        to
    }
    fn draw_mark(&mut self, start: Pos2, end: Pos2) {
        let page = self.reader.page;
        let to = self.begin_drag(start, end);
        self.frame(vec![Event::PointerMoved(to)]);
        self.frame(vec![pointer(to, false)]);
        let mark = self
            .draft()
            .marks
            .last()
            .expect("drag did not create a mark");
        let expected = Rect::from_two_pos(start, end);
        assert_eq!(mark.page, page);
        assert!((mark.bounds.min - expected.min).length() < 0.001);
        assert!((mark.bounds.max - expected.max).length() < 0.001);
    }
    fn preview(&mut self) {
        self.click("工具");
        self.click("永久遮蔽內容");
        assert_eq!(self.draft().mode, Mode::Image);
        self.draw_mark(pos2(0.12, 0.2), pos2(0.77, 0.4));
        self.reader.navigate(2);
        self.draw_mark(pos2(0.60, 0.62), pos2(0.25, 0.5));
    }
    fn draft(&self) -> &Draft {
        self.reader.redactions.as_ref().unwrap()
    }
    fn check_preview(&self) {
        assert!(!self.reader.redaction_modal());
        assert_eq!(self.draft().marks.len(), 2);
        assert_eq!(self.draft().marks[0].page, 0);
        assert_eq!(self.draft().marks[1].page, 2);
        assert!(self.reader.pending_open.is_empty());
        assert!(self.reader.dirty());
    }
    fn submit(&mut self, name: &str) -> Job {
        let expected = PathBuf::from(name);
        let expected_mode = self.draft().mode;
        self.reader.submit_redaction(Some(expected.clone()));
        assert!(self.reader.busy && self.draft().exporting && self.draft().prompt.is_none());
        let (path, mode, marks, job) = self
            .requests
            .try_iter()
            .find_map(|request| match request {
                Request::Redact {
                    path,
                    mode,
                    marks,
                    job,
                } => Some((path, mode, marks, job)),
                _ => None,
            })
            .expect("worker must receive a redaction request");
        assert_eq!(mode, expected_mode);
        assert_eq!(path, expected);
        assert_eq!(marks.len(), 2);
        assert_eq!((marks[0].page, marks[1].page), (0, 2));
        assert_eq!(marks[0].bounds, self.draft().marks[0].bounds);
        assert_eq!(marks[1].bounds, self.draft().marks[1].bounds);
        job
    }
    fn reply(&mut self, event: PdfEvent) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.reader.rx = rx;
        tx.send(event).unwrap();
        self.reader.process_events(&self.ctx);
        assert!(!self.reader.busy && self.reader.tools.job.is_none());
    }
}

#[test]
fn redaction_exports_the_release_point_even_when_the_last_move_shares_a_frame() {
    let mut h = Harness::new(vec2(1280., 850.), Theme::Light);
    h.reader.start_redaction();
    let a = pos2(0.1, 0.2);
    let c = pos2(0.8, 0.6);
    for (page, start, end) in [(0, a, c), (2, c, a)] {
        h.reader.navigate(page);
        let release = h.begin_drag(start, end);
        h.frame(vec![
            Event::PointerMoved(release),
            pointer(release, false),
            Event::PointerGone,
        ]);
        assert!(h.reader.drag_box.is_none());
        let mark = h.draft().marks.last().unwrap();
        assert_eq!(mark.page, page);
        assert!((mark.bounds.min - a).length() < 0.001, "{mark:?}");
        assert!((mark.bounds.max - c).length() < 0.001, "{mark:?}");
    }
    h.key(Key::S, Modifiers::COMMAND);
    h.submit("release.pdf");
}

#[test]
fn crop_and_shapes_use_the_release_point_and_ignore_cancelled_drags() {
    for tool in [
        PageTool::Crop,
        PageTool::Shape(Outline::Rectangle),
        PageTool::Shape(Outline::Ellipse),
    ] {
        let mut h = Harness::new(vec2(1280., 850.), Theme::Light);
        h.reader.editing = true;
        h.reader.set_tool(tool);
        let start = pos2(0.7, 0.5);
        let end = pos2(0.2, 0.1);
        let release = h.begin_drag(start, end);
        h.focus_frame(false, vec![Event::WindowFocused(false)]);
        h.frame(vec![Event::WindowFocused(true), pointer(release, false)]);
        assert!(h.reader.drag_box.is_none());
        assert!(
            !h.requests
                .try_iter()
                .any(|r| matches!(r, Request::Edit(..)))
        );
        h.reader.set_tool(tool);
        let release = h.begin_drag(start, end);
        h.frame(vec![Event::PointerMoved(release), pointer(release, false)]);
        let mut edits = h.requests.try_iter().filter_map(|request| match request {
            Request::Edit(0, edit) => Some(edit),
            _ => None,
        });
        let area = match (tool, edits.next().unwrap()) {
            (PageTool::Crop, Edit::Crop(area)) => area,
            (PageTool::Shape(kind), Edit::Review(Review::Shape(actual, area), _)) => {
                assert_eq!(kind, actual);
                area
            }
            _ => panic!("unexpected rectangle edit"),
        };
        assert!(edits.next().is_none());
        assert!((area.min - end).length() < 0.001);
        assert!((area.max - start).length() < 0.001);
    }
}

#[test]
fn redaction_interruptions_cancel_only_the_unfinished_rectangle() {
    for interruption in ["pointer", "window", "page", "escape"] {
        let mut h = Harness::new(vec2(620., 470.), Theme::Dark);
        h.preview();
        let release = h.begin_drag(pos2(0.15, 0.3), pos2(0.78, 0.68));
        match interruption {
            "pointer" => {
                h.frame(vec![Event::PointerGone]);
            }
            "window" => {
                h.focus_frame(false, vec![Event::WindowFocused(false)]);
                h.frame(vec![Event::WindowFocused(true)]);
            }
            "page" => {
                h.reader.focus_page(3);
                h.reader.focus_page(2);
            }
            _ => h.key(Key::Escape, Modifiers::NONE),
        }
        assert!(h.reader.drag_box.is_none(), "{interruption} left a preview");
        h.frame(vec![Event::PointerMoved(release)]);
        h.frame(vec![pointer(release, false)]);
        h.check_preview();
        h.draw_mark(pos2(0.2, 0.6), pos2(0.5, 0.8));
        assert_eq!(h.draft().marks.len(), 3);
    }
}

#[test]
fn redaction_compact_menu_and_keyboard_preserve_both_pages_when_returning() {
    for theme in [Theme::Light, Theme::Dark] {
        let mut h = Harness::new(vec2(620., 470.), theme);
        h.preview();
        h.click("復原");
        assert_eq!(h.draft().marks.len(), 1);
        h.click("重做");
        h.check_preview();
        h.key(Key::S, Modifiers::COMMAND);
        assert!(h.reader.redaction_modal());
        h.click("保留可驗證的文字與圖形");
        h.click("返回預覽");
        h.check_preview();
        assert_eq!(h.draft().mode, Mode::Selective);
        h.click("匯出遮蔽副本");
        h.click("整份文件轉成圖片");
        assert_eq!(h.draft().mode, Mode::Image);
        h.key(Key::Escape, Modifiers::NONE);
        h.check_preview();
        h.click("取消");
        visible(&h.screen(), "放棄遮蔽預覽？");
        h.click("返回預覽");
        h.check_preview();
        h.click("匯出遮蔽副本");
        visible(&h.screen(), "另存遮蔽副本");
        assert!(
            h.requests
                .try_iter()
                .all(|r| !matches!(r, Request::Redact { .. } | Request::Save(_)))
        );
    }
}

#[test]
fn redaction_error_can_change_mode_retry_and_return_to_preview() {
    for theme in [Theme::Light, Theme::Dark] {
        let mut h = Harness::new(vec2(620., 470.), theme);
        h.preview();
        h.click("匯出遮蔽副本");
        h.click("保留可驗證的文字與圖形");
        h.submit("retry.pdf");
        let error = "找不到可安全保留的文字或圖形。未寫入副本，請改選整份文件轉成圖片。";
        h.reply(PdfEvent::Failure(error.into()));
        let output = h.screen();
        assert!(h.reader.redaction_modal());
        assert_eq!(h.draft().mode, Mode::Selective);
        visible(&output, error);
        visible(&output, "另存遮蔽副本");
        h.click("整份文件轉成圖片");
        assert!(
            h.reader.error.is_none(),
            "previous mode's error was not cleared"
        );
        h.click("返回預覽");
        h.check_preview();
        h.click("匯出遮蔽副本");
        h.submit("retry-after-error.pdf");
        h.reply(PdfEvent::Failure("重試。".repeat(180)));
        visible(&h.screen(), "另存遮蔽副本");
        h.click("返回預覽");
        assert!(h.reader.error.is_none());
        h.check_preview();
    }
}

#[test]
fn redaction_both_results_can_go_back_change_mode_and_open_only_the_new_copy() {
    for theme in [Theme::Light, Theme::Dark] {
        for size in [vec2(620., 470.), vec2(1280., 850.)] {
            let mut h = Harness::new(size, theme);
            h.preview();
            h.click("匯出遮蔽副本");
            h.submit("image-only.pdf");
            h.reply(PdfEvent::Redacted(PathBuf::from("image-only.pdf"), None));
            assert!(
                h.reader.pending_open.is_empty(),
                "flattened export skipped review"
            );
            let out = h.screen();
            visible(&out, "已建立遮蔽副本");
            visible(&out, "開啟副本");
            visible(&out, "完成");
            visible(&out, "全份 5 頁已轉成圖片，沒有可搜尋文字或向量圖形。");
            h.click("返回預覽");
            h.check_preview();
            h.click("匯出遮蔽副本");
            h.click("保留可驗證的文字與圖形");
            h.submit("selective.pdf");
            let path = PathBuf::from("selective.pdf");
            h.reply(PdfEvent::Redacted(
                path.clone(),
                Some(Summary {
                    pages: 5,
                    reconstructed: 4,
                    characters: 96,
                    drawings: 4,
                }),
            ));
            let out = h.screen();
            visible(&out, "已建立遮蔽副本");
            visible(&out, "可搜尋文字 96 字，向量圖形 4 個。");
            visible(&out, "返回預覽");
            h.click("開啟副本");
            assert!(h.reader.redactions.is_none());
            assert_eq!(h.reader.pending_open.pop_front(), Some(path));
            assert!(h.reader.pending_open.is_empty());
            assert!(h.reader.dirty());
        }
    }
}

#[test]
fn redaction_filename_and_worker_cancellation_retain_choices_and_success_can_finish() {
    let mut h = Harness::new(vec2(620., 470.), Theme::Dark);
    h.reader.editing = true;
    h.preview();
    h.click("匯出遮蔽副本");
    h.click("保留可驗證的文字與圖形");
    h.reader.submit_redaction(None);
    assert!(h.reader.redaction_modal() && !h.reader.busy);
    let error = "請為副本選擇新的檔名";
    h.reader.error = Some(error.into());
    h.reader.submit_redaction(None);
    visible(&h.screen(), error);
    assert!(
        h.requests
            .try_iter()
            .all(|r| !matches!(r, Request::Redact { .. }))
    );
    let job = h.submit("cancel.pdf");
    h.screen();
    h.key(Key::Escape, Modifiers::NONE);
    assert!(job.cancelled());
    h.reply(PdfEvent::Cancelled);
    h.screen();
    h.check_preview();
    assert_eq!(h.draft().mode, Mode::Selective);
    h.click("匯出遮蔽副本");
    h.click("整份文件轉成圖片");
    h.submit("finished.pdf");
    h.reply(PdfEvent::Redacted("finished.pdf".into(), None));
    h.click("完成");
    assert!(h.reader.pending_open.is_empty());
    assert!(h.reader.redactions.is_none() && h.reader.editing && h.reader.dirty());
}

#[test]
fn redaction_requires_edit_and_copy_access() {
    let (mut reader, _) = crate::app::interaction_tests::reader();
    let full = reader.access();
    for denied in [
        crate::protection::Access {
            edit: false,
            ..full
        },
        crate::protection::Access {
            copy: false,
            ..full
        },
        crate::protection::Access {
            signed: true,
            ..full
        },
        crate::protection::Access {
            protected: true,
            ..full
        },
    ] {
        reader.info.as_mut().unwrap().access = denied;
        reader.start_redaction();
        assert!(reader.redactions.is_none());
    }
}
