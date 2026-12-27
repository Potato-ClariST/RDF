use super::*;

impl ChoiceDraft {
    /// Move within the option list while leaving Tab/Shift+Tab available for
    /// the dialog buttons. The custom editor retains its normal caret keys.
    fn keyboard(&mut self, ui: &mut Ui, submit: &mut bool) -> Option<usize> {
        if self.opening {
            return match &self.field.selection {
                ChoiceSelection::Options(values) => Some(values.first().copied().unwrap_or(0)),
                ChoiceSelection::Custom(_) => None,
            };
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
            *submit = true;
            return None;
        }
        let (pos, id) = self.cursor?;
        if !ui.memory(|m| m.has_focus(id)) {
            return None;
        }
        let last = self.field.labels.len().checked_sub(1)?;
        let next = ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                Some((pos + 1).min(last))
            } else if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                Some(pos.saturating_sub(1))
            } else if i.consume_key(Modifiers::NONE, Key::Home) {
                Some(0)
            } else if i.consume_key(Modifiers::NONE, Key::End) {
                Some(last)
            } else if i.consume_key(Modifiers::NONE, Key::Enter) {
                *submit = true;
                Some(pos)
            } else {
                None
            }
        })?;
        // egui also queues directional focus movement at the start of a frame.
        ui.memory_mut(|m| m.move_focus(FocusDirection::None));
        if self.field.kind != ChoiceKind::MultiList {
            self.field.selection = ChoiceSelection::Options(vec![next]);
        }
        Some(next)
    }

    fn options(&mut self, ui: &mut Ui, colors: Palette, submit: &mut bool) {
        let multi = self.field.kind == ChoiceKind::MultiList;
        let goal = self.keyboard(ui, submit);
        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1.0_f32, colors.muted);
        ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
            for (index, label) in self.field.labels.iter().enumerate() {
                let label = if label.is_empty() { "（空白）" } else { label };
                let row = ui.push_id(index, |ui| {
                    if multi {
                        let ChoiceSelection::Options(indices) = &mut self.field.selection else {
                            return ui.label(label);
                        };
                        let mut selected = indices.contains(&index);
                        let response = ui.checkbox(&mut selected, label);
                        if response.changed() {
                            if selected {
                                indices.push(index);
                                indices.sort_unstable();
                            } else {
                                indices.retain(|&item| item != index);
                            }
                        }
                        response
                    } else {
                        let selected = matches!(&self.field.selection,ChoiceSelection::Options(values) if values.as_slice()==[index]);
                        let response = ui.radio(selected, label);
                        if response.clicked() {
                            self.field.selection = ChoiceSelection::Options(vec![index]);
                        }
                        response
                    }
                }).inner;
                if goal == Some(index) || row.clicked() {
                    row.request_focus();
                    row.scroll_to_me(None);
                }
                if row.has_focus() {
                    self.cursor = Some((index,row.id));
                    if row.gained_focus() {
                        row.scroll_to_me(None);
                    }
                }
            }
        });
        if self.field.kind == ChoiceKind::List && ui.button("清除選擇").clicked() {
            self.field.selection = ChoiceSelection::Options(Vec::new());
        }
        if self.field.kind == ChoiceKind::EditableDropdown {
            let custom = matches!(self.field.selection, ChoiceSelection::Custom(_));
            let switch = ui.radio(custom, "自訂文字").clicked() && !custom;
            if switch {
                self.field.selection = ChoiceSelection::Custom(String::new());
            }
            if let ChoiceSelection::Custom(text) = &mut self.field.selection {
                let response = ui.add(
                    TextEdit::singleline(text)
                        .id(ui.id().with("custom-option"))
                        .desired_width(f32::INFINITY)
                        .hint_text("自訂文字"),
                );
                if self.opening || switch {
                    response.request_focus();
                } else if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    *submit = true;
                }
            }
        }
        self.opening = false;
        ui.label(
            RichText::new(if multi {
                "↑ ↓ 移動，空白鍵勾選，Enter 套用"
            } else {
                "↑ ↓ 選擇，Enter 套用"
            })
            .color(colors.muted),
        );
    }
}

impl Reader {
    pub(super) fn choice_dialog(&mut self, ctx: &Context) {
        let Some(draft) = &mut self.choice_draft else {
            return;
        };
        let mut apply = false;
        let mut cancel = false;
        let colors = Palette::current(ctx);
        let modal = Modal::new(Id::new("edit_pdf_choice")).show(ctx, |ui| {
            ui.set_width(326.);
            ui.heading(if draft.name.is_empty() {
                "選擇表單值"
            } else {
                &draft.name
            });
            let mut submit = false;
            let previous = draft.field.selection.clone();
            ui.add_enabled_ui(!self.busy, |ui| {
                draft.options(ui, colors, &mut submit);
            });
            if previous != draft.field.selection {
                self.error = None;
            }
            if let Some(error) = &self.error {
                ui.label(RichText::new(error).color(colors.error));
            }
            ui.horizontal(|ui| {
                let changed = draft.field.selection != draft.original;
                apply = ui
                    .add_enabled(!self.busy && changed, primary("套用", colors))
                    .clicked()
                    || (submit && changed && !self.busy);
                cancel =
                    ui.add_enabled(!self.busy, button("取消")).clicked() || (submit && !changed);
            });
        });
        if !self.busy && (cancel || modal.should_close()) {
            self.focus_form = Some(FormFocus::Field(draft.widget));
            self.choice_draft = None;
            self.error = None;
        } else if apply {
            let mut choice = draft.field.clone();
            if let ChoiceSelection::Custom(text) = &choice.selection
                && let Some(index) = choice.labels.iter().position(|label| label == text)
            {
                choice.selection = ChoiceSelection::Options(vec![index]);
            }
            let widget = draft.widget;
            self.request(Request::Edit(
                self.page,
                Edit::FillForm {
                    widget,
                    value: FormValue::Choice(choice),
                },
            ));
        }
    }
}
