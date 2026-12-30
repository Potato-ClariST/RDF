use super::*;

impl Reader {
    // Resolve a UIA SetFocus before the document or fullscreen shortcuts see
    // the next key. Windows can deliver both together in a single egui pass.
    pub(in crate::app) fn speech_control_keys(&self, ctx: &Context) -> bool {
        if !self.speech.visible {
            return false;
        }
        let order = &self.speech.tab_order;
        let request = ctx.input(|i| {
            i.events.iter().rev().find_map(|e| match e {
                Event::AccessKitActionRequest(r) if r.action == accesskit::Action::Focus => {
                    Some(r.target)
                }
                _ => None,
            })
        });
        let id = if let Some(target) = request {
            let Some(&id) = order
                .iter()
                .find(|id| accesskit::NodeId::from(id.value()) == target)
            else {
                return false;
            };
            ctx.memory_mut(|m| m.request_focus(id));
            id
        } else if let Some(id) = ctx.memory(|m| m.focused()) {
            id
        } else {
            return false;
        };
        let Some(index) = order.iter().position(|&entry| entry == id) else {
            return false;
        };
        if Popup::is_any_open(ctx) && !ComboBox::is_open(ctx, id) {
            return false;
        }
        let Some((key, shift)) = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                Event::Key {
                    key,
                    modifiers: m,
                    pressed: true,
                    ..
                } if !m.alt
                    && !m.ctrl
                    && !m.mac_cmd
                    && !m.command
                    && (!m.shift || *key == Key::Tab) =>
                {
                    Some((*key, m.shift))
                }
                _ => None,
            })
        }) else {
            return false;
        };
        match key {
            Key::Tab | Key::ArrowLeft | Key::ArrowRight => {
                let backward = shift || key == Key::ArrowLeft;
                let next = if backward {
                    index.checked_sub(1)
                } else {
                    Some(index + 1)
                };
                if let Some(&id) = next.and_then(|n| order.get(n)) {
                    keyboard::take(ctx, key, false, shift);
                    if Popup::is_any_open(ctx) {
                        Popup::close_all(ctx);
                    }
                    ctx.memory_mut(|m| m.request_focus(id));
                } else if key != Key::Tab {
                    keyboard::take(ctx, key, false, shift);
                }
                // At either end, leave Tab to egui so focus exits the bar.
                true
            }
            Key::ArrowUp | Key::ArrowDown | Key::Home | Key::End => {
                // Leave the actual key to step_choice, but suppress egui's
                // simultaneous spatial focus movement into the page list.
                ctx.memory_mut(|m| m.move_focus(FocusDirection::None));
                true
            }
            Key::Enter | Key::Space => true,
            _ => false,
        }
    }

    pub(in crate::app) fn speech_shortcuts(&mut self, ctx: &Context) -> bool {
        if keyboard::take(ctx, Key::F8, false, true) {
            self.speech.stop();
            return true;
        }
        if !Popup::is_any_open(ctx) && keyboard::take(ctx, Key::F8, true, false) {
            if self.speech.visible {
                self.speech.close();
                self.reading_focus();
            } else if self.can_speak() {
                self.speech.visible = true;
                self.speech.connect(ctx);
                self.keyboard.wanted = Some(FocusTarget::Speech);
            } else {
                self.status = "此文件目前不允許朗讀".into();
            }
            return true;
        }
        if !Popup::is_any_open(ctx) && keyboard::take(ctx, Key::F8, false, false) {
            self.speech_toggle(ctx);
            return true;
        }
        false
    }

    pub(in crate::app) fn speech_button(&mut self, ui: &mut Ui, menu: bool) {
        let speech = ui
            .add_enabled(
                self.can_speak(),
                Button::selectable(self.speech.visible, "朗讀"),
            )
            .on_hover_text("Ctrl+F8 開關控制列 · F8 播放或暫停 · Shift+F8 停止")
            .on_disabled_hover_text(if self.access().copy {
                "完成目前操作後即可朗讀"
            } else {
                "此文件不允許擷取文字朗讀"
            });
        keyboard::named(&speech, "朗讀控制列", "Ctrl+F8");
        if speech.clicked() {
            if self.speech.visible {
                self.speech.close();
            } else {
                self.speech.visible = true;
                self.speech.connect(ui.ctx());
            }
            if menu {
                ui.close();
            }
        }
    }

    pub(in crate::app) fn speech_bar(&mut self, ctx: &Context) {
        if !self.speech.visible {
            return;
        }
        let colors = Palette::current(ctx);
        let running = self.speech.job.is_some();
        let selected = self.only_selection();
        let enabled = self.has_spoken_selection();
        TopBottomPanel::top("speech-controls")
            .frame(surface(colors.surface, 8, colors.border))
            .show(ctx, |ui| {
                let compact = ui.available_width() < 820.;
                if compact {
                    ui.spacing_mut().button_padding.x = 6.;
                    ui.spacing_mut().item_spacing.x = 4.;
                }
                ui.spacing_mut().item_spacing.y = 4.;
                ui.horizontal(|ui| {
                    ui.strong("朗讀");
                    let action = match self.speech.job.as_ref() {
                        Some(job) if job.paused => "繼續",
                        Some(_) => "暫停",
                        None => "播放",
                    };
                    let play = ui
                        .add_enabled(running || !selected || enabled, primary(action, colors))
                        .on_hover_text("F8 · 播放、暫停或繼續")
                        .on_disabled_hover_text("請先選取要朗讀的文字");
                    keyboard::named(&play, &format!("{action}朗讀"), "F8");
                    if play.enabled() {
                        self.keyboard.track(&play, FocusTarget::Speech);
                    }
                    if play.clicked() {
                        self.speech_toggle(ctx);
                    }
                    let stop = ui
                        .add_enabled(running, button("停止"))
                        .on_hover_text("Shift+F8");
                    keyboard::named(&stop, "停止朗讀", "Shift+F8");
                    if stop.clicked() {
                        self.speech.stop();
                    }
                    ui.separator();
                    let from_page = ui
                        .add_enabled(!running, Button::selectable(!selected, "從本頁"))
                        .on_hover_text("從本頁讀到文件結尾，自動翻頁");
                    keyboard::named(&from_page, "從本頁朗讀至文件結尾", "");
                    if !play.enabled() {
                        self.keyboard.track(&from_page, FocusTarget::Speech);
                    }
                    if from_page.clicked() {
                        self.speech.selection_only = Some(false);
                    }
                    let selection = ui
                        .add_enabled(
                            !running && enabled,
                            Button::selectable(selected, "所選文字"),
                        )
                        .on_hover_text("只讀取選取範圍")
                        .on_disabled_hover_text("停止播放後，拖曳選取要朗讀的文字");
                    keyboard::named(&selection, "只朗讀所選文字", "");
                    if selection.clicked() {
                        self.speech.selection_only = Some(true);
                    }
                    if !compact {
                        ui.separator();
                    }
                    let (voice, rate) = self.speech.voice_controls(ui, compact);
                    let close = ui
                        .with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let close = ui.button("關閉").on_hover_text("停止並關閉朗讀");
                            keyboard::named(&close, "停止並關閉朗讀", "Ctrl+F8");
                            if close.clicked() {
                                self.speech.close();
                                self.reading_focus();
                            }
                            close
                        })
                        .inner;
                    if self.speech.visible {
                        // Keep the two settings next to Play in the keyboard
                        // order, even when voices arrive after the bar opened.
                        let (first, scope) = if play.enabled() {
                            (&play, &from_page)
                        } else {
                            (&from_page, &play)
                        };
                        let order = &mut self.speech.tab_order;
                        order.clear();
                        order.extend(
                            [first, &voice, &rate, &stop, scope, &selection, &close]
                                .into_iter()
                                .filter(|r| r.enabled())
                                .map(|r| r.id),
                        );
                    }
                });
                ui.horizontal(|ui| {
                    if engine::memory_only() {
                        let test = match self.speech.wave {
                            Some(wave) => format!(
                                "靜音驗證 · WAV {} KiB{}",
                                wave.bytes.div_ceil(1024),
                                if wave.nonzero { "" } else { " · 無訊號" }
                            ),
                            None => "靜音驗證".to_owned(),
                        };
                        ui.small(RichText::new(test).color(colors.muted));
                    }
                    self.speech.indicator(ui, colors);
                });
            });
    }
}

impl Speech {
    fn voice_controls(&mut self, ui: &mut Ui, compact: bool) -> (Response, Response) {
        let name = self
            .voices
            .iter()
            .find(|v| v.id == self.voice)
            .map(voice_label)
            .unwrap_or_else(|| "本機語音".into());
        let mut changed = false;
        let voice = ui
            .add_enabled_ui(!self.voices.is_empty(), |ui| {
                let voice = ComboBox::from_id_salt("speech-voice")
                    .width(if compact { 148. } else { 232. })
                    .truncate()
                    .selected_text(&name)
                    .show_ui(ui, |ui| {
                        for voice in &self.voices {
                            changed |= ui
                                .selectable_value(
                                    &mut self.voice,
                                    voice.id.clone(),
                                    voice_label(voice),
                                )
                                .changed();
                        }
                    })
                    .response
                    .on_hover_text(format!("Windows 本機語音 · {name} · 上下鍵切換"));
                keyboard::named(&voice, &format!("朗讀語音 · {name}"), "");
                if let Some(i) = step_choice(
                    &voice,
                    self.voices
                        .iter()
                        .position(|v| v.id == self.voice)
                        .unwrap_or(0),
                    self.voices.len(),
                ) {
                    self.voice = self.voices[i].id.clone();
                    changed = true;
                }
                voice
            })
            .inner;
        const RATES: [u16; 7] = [50, 75, 100, 125, 150, 175, 200];
        let rate = ComboBox::from_id_salt("speech-rate")
            .width(if compact { 100. } else { 112. })
            .height(260.)
            .truncate()
            .selected_text(format!("語速 {}%", self.rate))
            .show_ui(ui, |ui| {
                for rate in RATES {
                    changed |= ui
                        .selectable_value(&mut self.rate, rate, format!("{rate}%"))
                        .changed();
                }
            })
            .response
            .on_hover_text("語速 · 上下鍵切換，調整後會重新讀取目前段落");
        keyboard::named(&rate, &format!("朗讀語速 · {}%", self.rate), "");
        if let Some(i) = step_choice(
            &rate,
            RATES.iter().position(|&r| r == self.rate).unwrap_or(2),
            RATES.len(),
        ) {
            self.rate = RATES[i];
            changed = true;
        }
        if changed {
            self.changed_voice();
            ui.ctx().request_repaint();
        }
        (voice, rate)
    }

    fn indicator(&self, ui: &mut Ui, colors: Palette) {
        let status = if let Some(job) = &self.job {
            let state = if job.paused {
                "已暫停"
            } else if matches!(job.stage, Stage::Ready(_)) {
                "朗讀中"
            } else {
                "準備中"
            };
            let page = job.page + 1;
            if let Some(part) = job.paragraphs.get(job.index) {
                let index = job.index + 1;
                let total = job.paragraphs.len();
                let label = ui.label(
                    RichText::new(format!("{state} · 第 {page} 頁 · 第 {index}/{total} 段"))
                        .color(colors.accent),
                );
                ui.add(Label::new(part).truncate().selectable(false))
                    .on_hover_text(part);
                label
            } else {
                ui.label(format!("{state} · 第 {page} 頁"))
            }
        } else {
            let tip = if self.message.is_empty() {
                "F8 播放或暫停 · Shift+F8 停止 · 僅使用已安裝的本機語音"
            } else {
                &self.message
            };
            ui.add(Label::new(RichText::new(tip).color(colors.muted)).truncate())
                .on_hover_text(tip)
        };
        ui.ctx()
            .accesskit_node_builder(status.id, |node| node.set_live(accesskit::Live::Polite));
    }
}

fn step_choice(response: &Response, current: usize, len: usize) -> Option<usize> {
    // UIA can focus a control before the window itself gains foreground
    // focus. An explicit key delivered to that control still belongs to it.
    if !response.enabled() || len == 0 || !response.ctx.memory(|m| m.has_focus(response.id)) {
        return None;
    }
    let plain = |key| keyboard::take(&response.ctx, key, false, false);
    let next = if plain(Key::ArrowUp) {
        current.saturating_sub(1)
    } else if plain(Key::ArrowDown) {
        (current + 1).min(len - 1)
    } else if plain(Key::Home) {
        0
    } else if plain(Key::End) {
        len - 1
    } else {
        return None;
    };
    (next != current).then_some(next)
}

fn voice_label(voice: &Voice) -> String {
    let name = voice.name.strip_prefix("Microsoft ").unwrap_or(&voice.name);
    format!("{name} · {}", voice.language)
}
