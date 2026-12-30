//! Off-screen native-dialog substitute. Never invoke a real file chooser.
use super::*;
use egui::accesskit::{Action as A, ActionRequest, NodeId, Role};

const LABELS: [&str; 5] = ["選擇原檔…", "選擇新檔…", "交換兩檔", "開始比較", "取消"];
const OLD: &str = "Old.pdf";
const NEW: &str = "New.pdf";

#[derive(Default)]
struct Picker {
    calls: Vec<usize>,
    replies: VecDeque<Option<PathBuf>>,
    sources: Vec<Option<PathBuf>>,
}

struct Harness {
    ctx: Context,
    reader: Reader,
    rx: Receiver<Request>,
    size: Vec2,
    ids: [NodeId; 5],
    picker: Picker,
}
fn action(kind: A, target: NodeId) -> Event {
    Event::AccessKitActionRequest(ActionRequest {
        action: kind,
        target,
        data: None,
    })
}

fn key_up(k: Key) -> Event {
    let mut up = key(k);
    if let Event::Key { pressed, .. } = &mut up {
        *pressed = false;
    }
    up
}

fn controls(out: &FullOutput) -> [NodeId; 5] {
    let tree = out.platform_output.accesskit_update.as_ref().unwrap();
    LABELS.map(|label| {
        let ids = tree
            .nodes
            .iter()
            .filter_map(|(id, node)| {
                (node.role() == Role::Button && node.label() == Some(label)).then_some(*id)
            })
            .collect::<Vec<_>>();
        assert_eq!(ids.len(), 1, "expected one button {label}");
        ids[0]
    })
}

impl Harness {
    fn new(size: Vec2) -> Self {
        let (mut reader, rx) = crate::app::interaction_tests::reader();
        reader.tools.compare = Some(Dialog::default());
        let ctx = Context::default();
        appearance::configure(&ctx);
        ctx.enable_accesskit();
        let mut h = Self {
            ctx,
            reader,
            rx,
            size,
            ids: [0u64.into(); 5],
            picker: Picker::default(),
        };
        h.frame(true, vec![]);
        let out = h.frame(true, vec![]);
        h.ids = controls(&out);
        assert_eq!(h.ids.iter().copied().collect::<HashSet<_>>().len(), 5);
        h
    }
    fn frame(&mut self, focused: bool, events: Vec<Event>) -> FullOutput {
        self.ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                events,
                focused,
                ..Default::default()
            },
            |ctx| {
                self.reader.compare_dialog_with(ctx, |side, source| {
                    self.picker.calls.push(side);
                    self.picker.sources.push(source.map(Path::to_owned));
                    self.picker.replies.pop_front().flatten()
                });
            },
        )
    }
    fn click(&mut self, index: usize) {
        self.frame(true, vec![action(A::Click, self.ids[index])]);
    }
    fn pointer_click(&mut self, index: usize) {
        let point = visible(&self.frame(true, vec![]), LABELS[index]);
        self.frame(true, vec![Event::PointerMoved(point)]);
        for pressed in [true, false] {
            self.frame(
                true,
                vec![Event::PointerButton {
                    pos: point,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
    }
    fn focus(&mut self, index: usize) {
        let out = self.frame(true, vec![action(A::Focus, self.ids[index])]);
        assert_eq!(
            out.platform_output.accesskit_update.unwrap().focus,
            self.ids[index]
        );
    }
    fn choices(&self) -> &Dialog {
        self.reader.tools.compare.as_ref().unwrap()
    }
    fn return_to_app(&mut self) {
        self.frame(false, vec![Event::WindowFocused(false)]);
        self.frame(true, vec![Event::WindowFocused(true)]);
        let out = self.frame(true, vec![]);
        assert_eq!(controls(&out), self.ids);
    }
    fn select(&mut self, index: usize, value: Option<&str>) {
        self.picker.replies.push_back(value.map(PathBuf::from));
        self.focus(index);
        self.click(index);
        self.return_to_app();
    }
    fn ready(&mut self) {
        self.select(0, Some(OLD));
        self.select(1, Some(NEW));
        assert_eq!(self.picker.calls, [0, 1]);
        assert_eq!(self.picker.sources, [None, Some(OLD.into())]);
        assert_eq!(self.choices().paths, [Some(OLD.into()), Some(NEW.into())]);
    }
    fn swapped(&self) {
        assert_eq!(self.picker.calls, [0, 1], "file picker reopened");
        assert_eq!(self.choices().paths, [Some(NEW.into()), Some(OLD.into())]);
    }
}

#[test]
fn uia_click_swap_targets_only_the_requested_button_after_picker_return() {
    for size in [vec2(620., 470.), vec2(1280., 850.)] {
        let mut h = Harness::new(size);
        h.ready();
        h.click(2);
        h.swapped();
        for _ in 0..12 {
            let out = h.frame(true, vec![]);
            assert_eq!(controls(&out), h.ids);
            let first = visible(&out, NEW);
            let second = visible(&out, OLD);
            assert!(first.y < second.y);
        }
        h.swapped();
        h.focus(2);
        h.click(2);
        assert_eq!(h.choices().paths, [Some(OLD.into()), Some(NEW.into())]);
        h.select(1, None);
        assert_eq!(h.choices().paths, [Some(OLD.into()), Some(NEW.into())]);
        h.click(2);
        h.click(3);
        let Request::Compare(Task::Start { paths, .. }) = h.rx.try_recv().unwrap() else {
            unreachable!()
        };
        assert_eq!(paths, [PathBuf::from(NEW), PathBuf::from(OLD)]);
        assert_eq!(h.picker.calls, [0, 1, 1]);
        assert_eq!(h.picker.sources.last(), Some(&Some(NEW.into())));
        assert!(h.rx.try_recv().is_err());
    }
}

#[test]
fn uia_swap_click_with_old_picker_enter_in_same_pass_only_swaps() {
    let mut h = Harness::new(vec2(620., 470.));
    h.ready();
    h.frame(true, vec![key(Key::Enter), action(A::Click, h.ids[2])]);
    h.swapped();
}

#[test]
fn uia_swap_focus_plus_enter_in_one_pass_does_not_reactivate_old_picker() {
    let mut h = Harness::new(vec2(620., 470.));
    h.ready();
    h.frame(true, vec![action(A::Focus, h.ids[2]), key(Key::Enter)]);
    h.swapped();
}

#[test]
fn repeated_activation_key_after_picker_return_does_not_open_it_again() {
    for activation in [Key::Enter, Key::Space] {
        let mut h = Harness::new(vec2(620., 470.));
        h.ready();
        h.frame(true, vec![key(activation)]);
        assert_eq!(h.picker.calls, [0, 1, 1]);
        h.frame(true, vec![key(activation)]);
        assert_eq!(h.picker.calls, [0, 1, 1]);
        h.frame(true, vec![key_up(activation)]);
        h.frame(true, vec![key(activation)]);
        assert_eq!(h.picker.calls, [0, 1, 1, 1]);
    }
}

#[test]
fn uia_pick_and_swap_batched_run_only_the_last_requested_action() {
    let mut h = Harness::new(vec2(620., 470.));
    h.ready();
    h.frame(
        true,
        vec![action(A::Click, h.ids[1]), action(A::Click, h.ids[2])],
    );
    h.swapped();
}

#[test]
fn escape_closes_before_opening_any_picker_and_disabled_start_is_ignored() {
    let mut h = Harness::new(vec2(620., 470.));
    h.select(0, Some(OLD));
    h.frame(true, vec![key(Key::Enter), action(A::Click, h.ids[3])]);
    h.frame(true, vec![action(A::Focus, h.ids[3]), key(Key::Space)]);
    assert!(h.rx.try_recv().is_err());
    h.frame(true, vec![action(A::Click, h.ids[1]), key(Key::Escape)]);
    assert_eq!(h.picker.calls, [0]);
    assert!(h.reader.tools.compare.is_none());
}

#[test]
fn pointer_pick_cancel_swap_and_cancel_still_work() {
    let mut h = Harness::new(vec2(620., 470.));
    h.ready();
    h.pointer_click(2);
    h.swapped();
    h.pointer_click(0);
    h.return_to_app();
    assert_eq!(h.picker.calls, [0, 1, 0]);
    assert_eq!(h.choices().paths, [Some(NEW.into()), Some(OLD.into())]);
    h.pointer_click(4);
    assert!(h.reader.tools.compare.is_none());
    assert!(h.rx.try_recv().is_err());
}

#[test]
fn key_in_same_batch_as_window_reactivation_does_not_reopen_picker() {
    let mut h = Harness::new(vec2(620., 470.));
    h.ready();
    h.frame(false, vec![Event::WindowFocused(false)]);
    h.frame(true, vec![Event::WindowFocused(true), key(Key::Enter)]);
    assert_eq!(h.picker.calls, [0, 1]);
    h.frame(true, vec![key_up(Key::Enter)]);
    h.frame(true, vec![key(Key::Enter)]);
    assert_eq!(h.picker.calls, [0, 1, 1]);
    h.frame(false, vec![Event::WindowFocused(false)]);
    h.frame(
        true,
        vec![Event::WindowFocused(true), action(A::Click, h.ids[2])],
    );
    assert_eq!(h.choices().paths, [Some(NEW.into()), Some(OLD.into())]);
    assert_eq!(h.picker.calls, [0, 1, 1]);
}

#[test]
fn late_chooser_actions_cannot_target_the_pending_or_review_controls() {
    let mut h = Harness::new(vec2(620., 470.));
    h.ready();
    h.click(3);
    assert!(h.choices().pending.is_some());
    for pending in [true, false] {
        if !pending {
            h.reader.compare_reply(&h.ctx, sample_reply());
        }
        h.frame(true, vec![]);
        let out = h.frame(true, vec![]);
        let tree = out.platform_output.accesskit_update.unwrap();
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.role() == Role::Button)
        );
        for (id, node) in tree.nodes {
            if node.role() == Role::Button {
                assert!(
                    !h.ids.contains(&id),
                    "reused chooser id for {:?}",
                    node.label()
                );
            }
        }
    }
}
