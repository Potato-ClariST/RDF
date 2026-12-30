//! Keyboard entry points and the focus handoff to virtualized document lists.
use super::*;
mod caret;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    PageInput,
    Page,
    Column,
    #[cfg(windows)]
    Speech,
    Thumbnail(usize),
    Bookmark(usize),
    Search,
    Result(usize),
    Tab(usize),
}

#[derive(Default)]
pub(super) struct Keyboard {
    pub wanted: Option<Target>,
    focused: Option<(Id, Target)>,
    pub switching: Option<TabId>,
    pub bookmarks: usize,
    pub caret: Option<caret::Caret>,
}

pub(super) fn named(response: &Response, name: &str, shortcut: &str) {
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_label(name);
        if !shortcut.is_empty() {
            node.set_keyboard_shortcut(shortcut);
        }
    });
}

// egui's consume_key accepts extra Shift or Alt. That would turn Alt+F4
// into a sidebar command, or Ctrl+Shift+Tab into a forward tab switch.
pub(super) fn take(ctx: &Context, key: Key, command: bool, shift: bool) -> bool {
    let used = ctx.input_mut(|input| {
        let old = input.events.len();
        input.events.retain(|event| !matches!(event,
            Event::Key { key:k, pressed:true, modifiers:m, .. }
                if *k==key && !m.alt && m.shift==shift && (m.command || m.ctrl || m.mac_cmd)==command));
        old != input.events.len()
    });
    if used {
        ctx.memory_mut(|m| m.move_focus(FocusDirection::None));
    }
    used
}

impl Keyboard {
    pub(super) fn page_or_unfocused(&self, ctx: &Context) -> bool {
        !ctx.wants_keyboard_input() || self.current(ctx) == Some(Target::Page)
    }

    fn current(&self, ctx: &Context) -> Option<Target> {
        self.focused
            .filter(|(id, _)| ctx.memory(|m| m.has_focus(*id)))
            .map(|(_, target)| target)
    }

    pub(super) fn track(&mut self, response: &Response, target: Target) {
        let requested = self.wanted == Some(target);
        if requested {
            response.request_focus();
            self.wanted = None;
        }
        // The OS may request a text range while a different window is active.
        // Keep the focused widget in the tree between those requests.
        if !response.ctx.memory(|m| m.has_focus(response.id)) {
            return;
        }
        self.focused = Some((response.id, target));
        if (requested || response.gained_focus())
            && !matches!(target, Target::Page | Target::Column)
        {
            response.scroll_to_me(None);
        }
    }

    pub(super) fn prepare_page_input(&mut self, ui: &Ui) {
        if self.wanted == Some(Target::PageInput) {
            self.wanted = None;
            // DragValue uses its auto ID for both button and number editor.
            let id = ui.next_auto_id();
            ui.memory_mut(|memory| memory.request_focus(id));
        }
    }

    pub(super) fn page_changed(&mut self) {
        if let Some(caret) = &mut self.caret {
            caret.reset_position();
            self.wanted = Some(Target::Page);
        }
    }

    pub(super) fn tab(
        &mut self,
        response: &Response,
        index: usize,
        total: usize,
        title: &str,
        dirty: bool,
        active: bool,
    ) {
        self.track(response, Target::Tab(index));
        response.ctx.accesskit_node_builder(response.id, |node| {
            node.set_role(accesskit::Role::Tab);
            node.set_selected(active);
            node.set_label(if dirty {
                format!("{title} · 未儲存")
            } else {
                title.to_owned()
            });
            node.set_position_in_set(index + 1);
            node.set_size_of_set(total);
            node.set_keyboard_shortcut("Ctrl+Tab, Ctrl+Shift+Tab");
        });
    }
}

impl Reader {
    pub(super) fn caret_button(&mut self, ui: &mut Ui) {
        let enabled = !self.busy
            && !self.editing
            && self.tool == PageTool::Select
            && self.redactions.is_none()
            && self.access().copy;
        let toggle = ui
            .add_enabled(
                enabled,
                Button::selectable(self.keyboard.caret.is_some(), "鍵盤選字"),
            )
            .on_hover_text(
                "F7 · 方向鍵逐段跨頁閱讀\nShift+F7 逐字移動 · Shift 配合方向鍵選取 · Ctrl+C 複製",
            )
            .on_disabled_hover_text(if self.access().copy {
                "請先返回閱讀模式"
            } else {
                "此文件不允許複製文字"
            });
        named(&toggle, "鍵盤選字", "F7");
        if toggle.clicked() {
            self.toggle_caret();
            ui.close();
        }
    }

    pub(super) fn reading_focus(&mut self) {
        self.keyboard.wanted = Some(if self.reading.single_column() {
            Target::Column
        } else {
            Target::Page
        });
    }

    pub(super) fn reading_keys(&mut self, ctx: &Context) -> bool {
        if Popup::is_any_open(ctx) {
            return false;
        }
        let plain = |key| take(ctx, key, false, false);
        let command = |key| take(ctx, key, true, false);
        let previous = take(ctx, Key::Tab, true, true);
        if previous || command(Key::Tab) {
            let len = self.tabs.len();
            if len > 1
                && let Some(i) = self
                    .tabs
                    .iter()
                    .position(|tab| Some(tab.id) == self.active_tab)
            {
                let index = if previous {
                    (i + len - 1) % len
                } else {
                    (i + 1) % len
                };
                let id = self.tabs[index].id;
                if self.request(Request::SelectTab(id)) {
                    self.keyboard.switching = Some(id);
                }
            }
            return true;
        }
        if command(Key::G) {
            self.keyboard.caret = None;
            self.keyboard.wanted = Some(Target::PageInput);
            return true;
        }
        let current = self.keyboard.current(ctx);
        if self.list_keys(ctx, current) {
            return true;
        }
        let typing = current != Some(Target::Column)
            && ctx
                .memory(|m| m.focused())
                .is_some_and(|id| TextEdit::load_state(ctx, id).is_some());
        if typing {
            return false;
        }
        if plain(Key::F4) {
            self.keyboard.caret = None;
            if matches!(current, Some(Target::Thumbnail(_))) {
                self.panel = Panel::Hidden;
                self.reading_focus();
            } else {
                self.panel = Panel::Pages;
                self.keyboard.wanted = Some(Target::Thumbnail(self.page as usize));
            }
            return true;
        }
        if plain(Key::F5) {
            self.keyboard.caret = None;
            if matches!(current, Some(Target::Bookmark(_))) {
                self.panel = Panel::Hidden;
                self.reading_focus();
            } else {
                self.panel = Panel::Outline;
                self.keyboard.wanted = Some(Target::Bookmark(0));
            }
            return true;
        }
        let last = command(Key::End);
        if last || command(Key::Home) {
            self.navigate(if last { self.count() - 1 } else { 0 });
            self.reading_focus();
            return true;
        }
        if self.editing || self.tool != PageTool::Select || self.redactions.is_some() {
            return false;
        }
        if take(ctx, Key::R, true, true) {
            self.keyboard.caret = None;
            if self.reading.single_column() {
                self.reading.leave_column();
            } else {
                self.enter_column();
            }
            self.reading_focus();
            return true;
        }
        if !self.reading.single_column() && take(ctx, Key::F7, false, true) {
            self.switch_reading_unit();
            return true;
        }
        if plain(Key::F7) {
            if self.reading.single_column() {
                self.reading_focus();
            } else {
                self.toggle_caret();
            }
            return true;
        }
        self.caret_keys(ctx, current)
    }

    fn list_keys(&mut self, ctx: &Context, current: Option<Target>) -> bool {
        let plain = |key| take(ctx, key, false, false);
        let results = self.results.as_ref().map_or(0, Vec::len);
        let (index, len, make): (usize, usize, fn(usize) -> Target) = match current {
            Some(Target::Search) if self.panel == Panel::Search && results > 0 => {
                let row = if plain(Key::ArrowDown) {
                    0
                } else if plain(Key::ArrowUp) {
                    results - 1
                } else {
                    return false;
                };
                self.keyboard.wanted = Some(Target::Result(row));
                return true;
            }
            Some(Target::Result(i)) if self.panel == Panel::Search => (i, results, Target::Result),
            Some(Target::Thumbnail(i)) if self.panel == Panel::Pages => {
                (i, self.count() as usize, Target::Thumbnail)
            }
            Some(Target::Bookmark(i)) if self.panel == Panel::Outline => {
                (i, self.keyboard.bookmarks, Target::Bookmark)
            }
            Some(Target::Tab(i)) => (i, self.tabs.len(), Target::Tab),
            _ => return false,
        };
        if len == 0 {
            return false;
        }
        let tab = matches!(current, Some(Target::Tab(_)));
        let next = if plain(if tab { Key::ArrowLeft } else { Key::ArrowUp }) {
            if current == Some(Target::Result(0)) {
                self.focus_search = true;
                return true;
            }
            index.saturating_sub(1)
        } else if plain(if tab { Key::ArrowRight } else { Key::ArrowDown }) {
            (index + 1).min(len - 1)
        } else if plain(Key::Home) {
            0
        } else if plain(Key::End) {
            len - 1
        } else {
            return false;
        };
        self.keyboard.wanted = Some(make(next));
        true
    }
}
