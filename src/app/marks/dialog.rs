use super::*;

pub(super) enum Action {
    Keep,
    Close,
    Ready(Pending),
    Contact(Secret),
    Stored(Slot),
}

/// No slot means the built-in symbols. These require no user data or storage.
pub(super) struct Dialog {
    slot: Option<Slot>,
    for_form: bool,
    remember: bool,
    original: Option<(zeroize::Zeroizing<Vec<u8>>, bool)>,
    unreadable: bool,
    art: Option<(Arc<Art>, TextureHandle)>,
    strokes: Vec<Vec<Pos2>>,
    contact: Secret,
    symbol: Symbol,
    icons: Vec<TextureHandle>,
    error: Option<String>,
    delete: bool,
}

impl Dialog {
    pub(super) fn new(ctx: &Context, store: &Store, slot: Option<Slot>, for_form: bool) -> Self {
        let mut d = Self {
            slot,
            for_form,
            remember: false,
            original: None,
            unreadable: false,
            art: None,
            strokes: vec![],
            contact: Secret::default(),
            symbol: Symbol::Check,
            icons: vec![],
            error: None,
            delete: false,
        };
        if let Some(slot) = slot {
            if let Err(error) = d.read(ctx, store, slot) {
                d.unreadable = true;
                d.error = Some(format!("{error:#}"));
            }
        } else {
            d.icons = Symbol::ALL
                .iter()
                .map(|(s, _)| texture(ctx, &s.art()))
                .collect();
        }
        d
    }

    fn read(&mut self, ctx: &Context, store: &Store, slot: Slot) -> Result<()> {
        self.original = store.snapshot(slot)?;
        let Some(record) = self.original.as_ref() else {
            return Ok(());
        };
        let bytes = Store::reveal(slot, record)?;
        if Slot::CONTACTS.contains(&slot) {
            let text = std::str::from_utf8(&bytes)?;
            ensure!(
                text.chars().count() <= 180 && !text.chars().any(char::is_control),
                "常用資料格式無效"
            );
            self.contact.push_str(text);
        } else {
            let art = Art::decode(&bytes)?;
            let tex = texture(ctx, &art);
            self.art = Some((Arc::new(art), tex));
        }
        self.remember = record.1;
        Ok(())
    }

    fn is_contact(&self) -> bool {
        self.slot.is_some_and(|s| Slot::CONTACTS.contains(&s))
    }

    fn ready(&self) -> bool {
        if self.unreadable {
            return false;
        }
        if self.is_contact() {
            !self.contact.trim().is_empty()
        } else {
            self.slot.is_none() || self.art.is_some() || !self.strokes.is_empty()
        }
    }

    fn check_current(&self, store: &Store, slot: Slot) -> Result<()> {
        ensure!(
            store.snapshot(slot)? == self.original,
            "此項已在另一視窗更新，請重新開啟再確認。"
        );
        Ok(())
    }

    fn save(&self, store: &mut Store, slot: Slot, data: &[u8]) -> Result<()> {
        self.check_current(store, slot)?;
        if let Some(record) = &self.original
            && self.remember == record.1
            && Store::reveal(slot, record)?.as_slice() == data
        {
            return Ok(());
        }
        store.put(slot, data, self.remember)
    }

    fn apply(&mut self, ctx: &Context, store: &mut Store) -> Result<Action> {
        if let Some(slot) = self.slot {
            if self.is_contact() {
                let text = self.contact.trim();
                ensure!(
                    !text.is_empty() && !text.chars().any(char::is_control),
                    "請輸入一行常用資料"
                );
                self.save(store, slot, text.as_bytes())?;
                return Ok(if self.for_form {
                    Action::Contact(Secret::new(text.to_owned()))
                } else {
                    Action::Stored(slot)
                });
            }
            let art = match &self.art {
                Some((art, _)) => art.clone(),
                None => Arc::new(Art::draw(&self.strokes)?),
            };
            self.save(store, slot, &art.png()?)?;
            return Ok(Action::Ready(Pending {
                name: slot.label(),
                width: if slot == Slot::Signature { 125. } else { 54. },
                texture: texture(ctx, &art),
                art,
            }));
        }
        let art = Arc::new(self.symbol.art());
        Ok(Action::Ready(Pending {
            name: "填表符號",
            width: self.symbol.width(),
            texture: texture(ctx, &art),
            art,
        }))
    }

    fn pad(&mut self, ui: &mut Ui, colors: Palette) {
        let width = ui.available_width().min(450.);
        let size = PAD * (width / PAD.x);
        let (area, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 6., Color32::WHITE);
        painter.rect_stroke(
            area,
            6.,
            Stroke::new(1.0_f32, colors.border),
            StrokeKind::Inside,
        );
        if let Some((_, texture)) = &self.art {
            let size = texture.size_vec2();
            let fitted = size * (area.shrink(10.).size() / size).min_elem();
            painter.image(
                texture.id(),
                Rect::from_center_size(area.center(), fitted),
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
        } else {
            let position = |p: Pos2| {
                ((area.clamp(p) - area.min) / area.size() * PAD)
                    .min(PAD)
                    .to_pos2()
            };
            if response.drag_started_by(PointerButton::Primary)
                && let Some(start) = ui.input(|i| i.pointer.press_origin())
            {
                self.strokes.push(vec![position(start)]);
                self.error = None;
            }
            if (response.dragged_by(PointerButton::Primary)
                || response.drag_stopped_by(PointerButton::Primary))
                && let Some(at) = response.interact_pointer_pos()
                && let Some(path) = self.strokes.last_mut()
            {
                let p = position(at);
                if path.last().is_none_or(|prev| prev.distance(p) > 0.5) {
                    path.push(p);
                }
            } else if response.clicked_by(PointerButton::Primary)
                && let Some(point) = response.interact_pointer_pos()
            {
                self.strokes.push(vec![position(point)]);
            }
            if self.strokes.is_empty() {
                painter.text(
                    area.center(),
                    Align2::CENTER_CENTER,
                    "在這裡手寫，或匯入簽名圖片",
                    FontId::proportional(16.),
                    Color32::from_gray(92),
                );
            }
            let pen = Stroke::new(7. * width / PAD.x, Color32::from_rgb(18, 32, 52));
            for path in &self.strokes {
                let points = path
                    .iter()
                    .map(|p| area.min + p.to_vec2() * (width / PAD.x))
                    .collect::<Vec<_>>();
                if points.len() == 1 {
                    painter.circle_filled(points[0], pen.width * 0.5, pen.color);
                } else {
                    painter.add(Shape::line(points, pen));
                }
            }
            if let Some(point) = response.hover_pos() {
                paint_cursor(&painter, point, PageCursor::Crosshair);
                ui.ctx().set_cursor_icon(CursorIcon::None);
            }
        }
        ui.horizontal(|ui| {
            if ui
                .button("匯入圖片…")
                .on_hover_text("白底或透明背景的 PNG / JPEG，最多 8 MiB")
                .clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("PNG / JPEG", &["png", "jpg", "jpeg"])
                    .pick_file()
            {
                match Art::import(&path) {
                    Ok(art) => {
                        let tex = texture(ui.ctx(), &art);
                        self.art = Some((Arc::new(art), tex));
                        self.strokes.clear();
                        self.error = None;
                    }
                    Err(error) => self.error = Some(format!("{error:#}")),
                }
            }
            if ui
                .add_enabled(!self.strokes.is_empty(), button("復原一筆"))
                .clicked()
            {
                self.strokes.pop();
            }
            if ui
                .add_enabled(
                    self.art.is_some() || !self.strokes.is_empty(),
                    button("重寫"),
                )
                .clicked()
            {
                self.art = None;
                self.strokes.clear();
                self.error = None;
            }
        });
    }

    fn symbols(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 4. * ui.spacing().item_spacing.x) / 5.;
            for ((symbol, label), handle) in Symbol::ALL.into_iter().zip(&self.icons) {
                ui.vertical(|ui| {
                    ui.set_width(width);
                    let (rect, _) = ui.allocate_exact_size(vec2(width, 56.), Sense::hover());
                    ui.painter().rect_filled(rect, 5., Color32::WHITE);
                    let area = Rect::from_center_size(rect.center(), Vec2::splat(36.));
                    ui.painter().image(
                        handle.id(),
                        area,
                        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                        Color32::WHITE,
                    );
                    let response = ui.add_sized(
                        [width, 28.],
                        Button::selectable(self.symbol == symbol, label),
                    );
                    if response.clicked()
                        || ui
                            .interact(rect, response.id.with("preview"), Sense::click())
                            .clicked()
                    {
                        self.symbol = symbol;
                    }
                });
            }
        });
        ui.label("放置前可調整寬度，放置後可移動或拖曳角點縮放。");
    }

    fn choose(&mut self, ui: &mut Ui, store: &Store, can_place: bool) {
        let contacts = self.is_contact();
        let mut next = self.slot;
        if !self.for_form {
            ui.horizontal(|ui| {
                for (slot, label) in [
                    (Some(Slot::Signature), "簽名"),
                    (Some(Slot::Initials), "簡簽"),
                    (None, "填表符號"),
                    (Some(Slot::Name), "常用資料"),
                ] {
                    let selected = if slot == Some(Slot::Name) {
                        contacts
                    } else {
                        slot == self.slot
                    };
                    let enabled = can_place
                        || slot == Some(Slot::Name)
                        || slot.is_some_and(|s| store.contains(s));
                    if ui
                        .add_enabled(enabled, Button::selectable(selected, label))
                        .clicked()
                        && !selected
                    {
                        next = slot;
                    }
                }
            });
        }
        if contacts {
            ui.horizontal(|ui| {
                for slot in Slot::CONTACTS {
                    if ui
                        .selectable_label(self.slot == Some(slot), slot.label())
                        .clicked()
                    {
                        next = Some(slot);
                    }
                }
            });
        }
        if next != self.slot {
            *self = Self::new(ui.ctx(), store, next, self.for_form);
        }
    }

    pub(super) fn show(
        &mut self,
        ctx: &Context,
        store: &mut Store,
        can_place: bool,
        can_fill: bool,
    ) -> Action {
        let colors = Palette::current(ctx);
        let mut submit = false;
        let mut dismiss = false;
        let mut remove = false;
        let modal = Modal::new(Id::new("fill_and_sign")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 76.).clamp(340., 460.));
            ui.spacing_mut().item_spacing = vec2(7., 5.);
            ui.heading(if self.for_form {
                "選用常用資料"
            } else {
                "填寫與簽名"
            });
            self.choose(ui, store, can_place);
            ui.separator();
            let contact = self.is_contact();
            ScrollArea::vertical()
                .id_salt(("mark_content", self.slot.map(|s| s as usize)))
                .max_height((ctx.content_rect().height() - 196.).max(165.))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    match self.slot {
                        None => self.symbols(ui),
                        Some(slot) if contact => {
                            let label = ui.label(slot.label());
                            ui.add(
                                TextEdit::singleline(&mut *self.contact)
                                    .char_limit(180)
                                    .desired_width(f32::INFINITY)
                                    .hint_text("輸入這一項常用資料"),
                            )
                            .labelled_by(label.id);
                            ui.label(if self.for_form {
                                "先放入目前欄位，核對後按「套用」才會填入 PDF。"
                            } else {
                                "填寫文字欄位時，按「選用常用資料」逐欄填入。"
                            });
                        }
                        Some(_) => {
                            self.pad(ui, colors);
                            ui.label(
                                RichText::new("圖像可被複製。需要驗證身分請使用憑證簽署。")
                                    .size(14.)
                                    .color(colors.muted),
                            );
                        }
                    }
                    if self.slot.is_some() {
                        if store.can_save() {
                            check_option(
                                ui,
                                true,
                                &mut self.remember,
                                "在此 Windows 帳戶加密保存此項",
                                colors,
                            );
                        }
                        let note = if self.original.as_ref().is_some_and(|(_, saved)| *saved)
                            && !self.remember
                        {
                            "確認後移除本機副本，這次仍可使用。"
                        } else if self.remember {
                            "僅在本機重用，不會上傳。可在這裡刪除。"
                        } else {
                            "只暫存至關閉 RDF。已寫入 PDF 的內容會保留。"
                        };
                        ui.label(RichText::new(note).size(14.).color(colors.muted));
                    }
                    if let Some(error) = &self.error {
                        ui.colored_label(colors.error, error);
                    }
                });
            ui.separator();
            if self.delete {
                ui.label("刪除此項常用資料？已加入 PDF 的內容會保留。");
                ui.horizontal(|ui| {
                    remove = ui.button("確認刪除").clicked();
                    if ui.button("返回").clicked() {
                        self.delete = false;
                    }
                });
            } else {
                let can_apply = if contact {
                    !self.for_form || can_fill
                } else {
                    can_place
                };
                let accept = if self.for_form {
                    "放入目前欄位"
                } else if contact {
                    "確認本項"
                } else {
                    "放到頁面"
                };
                ui.horizontal(|ui| {
                    submit = ui
                        .add_enabled(can_apply && self.ready(), primary(accept, colors))
                        .clicked();
                    dismiss = ui.button("取消").clicked();
                    if let Some(slot) = self.slot
                        && store.contains(slot)
                    {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("刪除此項…").clicked() {
                                self.delete = true;
                            }
                        });
                    }
                });
            }
        });
        if dismiss || modal.should_close() {
            return Action::Close;
        }
        if remove && let Some(slot) = self.slot {
            match self
                .check_current(store, slot)
                .and_then(|_| store.forget(slot))
            {
                Ok(()) => *self = Self::new(ctx, store, Some(slot), self.for_form),
                Err(error) => {
                    self.delete = false;
                    self.error = Some(format!("{error:#}"));
                }
            }
        }
        if submit {
            match self.apply(ctx, store) {
                Ok(action) => return action,
                Err(error) => self.error = Some(format!("{error:#}")),
            }
        }
        Action::Keep
    }
}
