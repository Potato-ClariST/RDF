use super::*;
impl Workspace {
    fn choose_target(&mut self, reader: &mut Reader) {
        let dialog = rfd::FileDialog::new();
        let dialog = if let Some(dir) = reader
            .info
            .as_ref()
            .and_then(|d| d.path.as_deref())
            .and_then(Path::parent)
        {
            dialog.set_directory(dir)
        } else {
            dialog
        };
        let selected = match self.mode {
            Mode::Reorder => return,
            Mode::Merge => dialog
                .set_title("選擇合併檔名")
                .set_file_name(format!("{}-合併.pdf", self.stem))
                .add_filter("PDF", &["pdf"])
                .save_file(),
            Mode::Split => dialog.set_title("選擇要放置分割結果的資料夾").pick_folder(),
        };
        let Some(mut path) = selected else {
            return;
        };
        self.result = None;
        reader.error = None;
        reader.status.clear();
        if self.mode == Mode::Merge {
            if path.extension().is_none() {
                path.set_extension("pdf");
            }
            if !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
            {
                reader.error = Some("請使用 .pdf 副檔名".into());
                self.target = None;
                return;
            }
            self.target = Some(path);
        } else {
            self.folder = Some(self.next_folder(&path));
        }
    }

    pub(super) fn next_folder(&self, parent: &Path) -> PathBuf {
        let mut folder = parent.join(format!("{}-分割", self.stem));
        for part in 2..=10000 {
            if !folder.exists() {
                break;
            }
            folder = parent.join(format!("{}-分割-{part}", self.stem));
        }
        folder
    }

    fn export(&mut self, reader: &mut Reader) -> Result<(), String> {
        let stop = Job::default();
        let job = stop.clone();
        let (name, task) = match self.mode {
            Mode::Reorder => return Ok(()),
            Mode::Merge => {
                let pieces = self.parts()?;
                let path = self.target.clone().ok_or("請先選擇輸出檔名")?;
                ("正在合併文件", Task::Merge { pieces, path, job })
            }
            Mode::Split => {
                let outputs = self
                    .split
                    .parts(reader.count() as usize)?
                    .into_iter()
                    .map(|p| Output {
                        filename: p.filename,
                        range: p.range,
                    })
                    .collect();
                let path = self.folder.clone().ok_or("請先選擇資料夾")?;
                ("正在分割文件", Task::Split { outputs, path, job })
            }
        };
        if reader.request(Request::Organize(task)) {
            self.operation = Some(Operation { name, stop });
            self.result = None;
        }
        Ok(())
    }

    pub(super) fn top(
        &mut self,
        reader: &mut Reader,
        ctx: &Context,
        colors: Palette,
        close: &mut bool,
    ) {
        let small = ctx.content_rect().width() < 820.;
        TopBottomPanel::top("arrange-header")
            .frame(surface(
                colors.surface,
                if small { 8 } else { 12 },
                colors.border,
            ))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if small {
                        ui.spacing_mut().item_spacing.x = 5.;
                        ui.spacing_mut().button_padding.x = 7.;
                    }
                    ui.set_min_height(32.);
                    if ui
                        .add_enabled(!reader.busy, button("返回文件"))
                        .on_hover_text("Esc · 保留尚未儲存的修改")
                        .clicked()
                    {
                        *close = true;
                    }
                    ui.separator();
                    if !small {
                        ui.label(RichText::new("整理頁面").strong().size(17.));
                        ui.add_space(5.);
                    }
                    for (mode, name) in [
                        (Mode::Reorder, "重排"),
                        (Mode::Merge, "合併"),
                        (Mode::Split, "分割"),
                    ] {
                        if ui
                            .add_enabled(
                                !reader.busy
                                    && (mode == Mode::Reorder || io::permitted(reader.access())),
                                Button::selectable(mode == self.mode, name),
                            )
                            .on_disabled_hover_text("受限制的文件無法匯出")
                            .clicked()
                            && mode != self.mode
                        {
                            self.mode = mode;
                            self.result = None;
                            reader.status.clear();
                            reader.error = None;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(progress) = &self.operation {
                            if ui
                                .add_enabled(!progress.stop.cancelled(), button("取消"))
                                .clicked()
                            {
                                progress.stop.cancel();
                            }
                            ui.label(if progress.stop.cancelled() {
                                "正在取消".to_owned()
                            } else {
                                format!("{} · {}", progress.name, progress.stop.page().max(1))
                            });
                            ctx.request_repaint_after(Duration::from_millis(150));
                        } else if self.mode == Mode::Reorder {
                            if ui
                                .add_enabled(!reader.busy, primary("另存新檔", colors))
                                .on_hover_text("Ctrl+Shift+S")
                                .clicked()
                            {
                                reader.save(true);
                            }
                            if ui
                                .add_enabled(!reader.busy && reader.dirty(), button("儲存"))
                                .on_hover_text("Ctrl+S")
                                .clicked()
                            {
                                reader.save(false);
                            }
                            ui.separator();
                            for (label, hint, movement) in [
                                ("重做", "重做頁面移動 · Ctrl+Y", Movement::Redo),
                                ("復原", "復原頁面移動 · Ctrl+Z", Movement::Undo),
                            ] {
                                if ui
                                    .add_enabled(
                                        !reader.busy && Self::can_move_back(reader, movement),
                                        button(label),
                                    )
                                    .on_hover_text(hint)
                                    .clicked()
                                {
                                    self.history(reader, movement);
                                }
                            }
                        } else {
                            let summary = self.split.summary(reader.count() as usize);
                            let (enabled, label, choose, path) = if self.mode == Mode::Merge {
                                (
                                    self.seq.invalid.is_none() && self.sources.len() >= 2,
                                    "合併 PDF",
                                    "選擇檔名",
                                    &self.target,
                                )
                            } else {
                                (
                                    summary.is_ok_and(|(parts, left)| parts > 1 || left > 0),
                                    "分割 PDF",
                                    "選擇資料夾",
                                    &self.folder,
                                )
                            };
                            let ready = enabled && path.as_ref().is_some_and(|p| !p.exists());
                            if ui
                                .add_enabled(!reader.busy && ready, primary(label, colors))
                                .on_disabled_hover_text("請先核對頁碼及選擇未被使用的輸出位置")
                                .clicked()
                                && let Err(message) = self.export(reader)
                            {
                                reader.error = Some(message);
                            }
                            if ui.add_enabled(!reader.busy, button(choose)).clicked() {
                                self.choose_target(reader);
                            }
                        }
                    });
                });
            });
    }

    fn can_move_back(reader: &Reader, dir: Movement) -> bool {
        reader.info.as_ref().is_some_and(|info| match dir {
            Movement::Undo => info.can_undo_move,
            Movement::Redo => info.can_redo_move,
        })
    }

    fn history(&self, reader: &mut Reader, dir: Movement) {
        if Self::can_move_back(reader, dir) {
            reader.request(match dir {
                Movement::Undo => Request::Undo,
                Movement::Redo => Request::Redo,
            });
        }
    }

    fn adjust_scale(&mut self, by: f32) {
        self.scale = (((self.scale + by) * 20.).round() / 20.).clamp(0.85, 1.65);
    }

    fn zoom_controls(&mut self, ui: &mut Ui) {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().slider_width = 84.;
            ui.spacing_mut().item_spacing.x = 4.;
            ui.spacing_mut().button_padding.x = 7.;
            if ui
                .add_enabled(self.scale < 1.65, button("＋"))
                .on_hover_text("放大縮圖 · Ctrl++")
                .clicked()
            {
                self.adjust_scale(0.15);
            }
            let hint = format!("縮圖大小 {:.0}% · Ctrl+0 重設", self.scale * 100.);
            let slider = ui
                .scope(|ui| {
                    let palette = Palette::current(ui.ctx());
                    let style = ui.visuals_mut();
                    style.selection.bg_fill = palette.accent;
                    style.widgets.inactive.bg_fill = palette.border;
                    style.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, palette.accent);
                    ui.spacing_mut().interact_size.y = 22.;
                    ui.add(
                        egui::Slider::new(&mut self.scale, 0.85..=1.65)
                            .trailing_fill(true)
                            .handle_shape(egui::style::HandleShape::Circle)
                            .smart_aim(false)
                            .show_value(false),
                    )
                })
                .inner;
            if slider.on_hover_text(hint).double_clicked() {
                self.scale = 1.;
            }
            if ui
                .add_enabled(self.scale > 0.85, button("−"))
                .on_hover_text("縮小縮圖 · Ctrl+−")
                .clicked()
            {
                self.adjust_scale(-0.15);
            }
            if ui.available_width() > 90. {
                let label = format!("縮圖 {:.0}%", self.scale * 100.);
                if ui
                    .add(Button::new(RichText::new(label).size(13.)).frame(false))
                    .on_hover_text("重設縮圖大小 · Ctrl+0")
                    .clicked()
                {
                    self.scale = 1.;
                }
            }
        });
    }

    pub(super) fn commands(&mut self, reader: &mut Reader, ctx: &Context, close: &mut bool) {
        if reader.intent.is_some() {
            return;
        }
        let key = |mods, k| ctx.input_mut(|i| i.consume_key(mods, k));
        if reader.busy {
            if let Some(op) = &self.operation
                && key(Modifiers::NONE, Key::Escape)
            {
                op.stop.cancel();
            }
            return;
        }
        let files = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect::<Vec<_>>()
        });
        if !files.is_empty() {
            if io::permitted(reader.access()) {
                self.add(reader, files);
            } else {
                reader.error = Some("這份文件不能合併".into());
            }
            return;
        }
        if key(Modifiers::COMMAND, Key::Plus) || key(Modifiers::COMMAND, Key::Equals) {
            self.adjust_scale(0.15);
        } else if key(Modifiers::COMMAND, Key::Minus) {
            self.adjust_scale(-0.15);
        } else if key(Modifiers::COMMAND, Key::Num0) {
            self.scale = 1.;
        } else if !self.grid.dragging() && !self.merge_grid.dragging() && !self.list.dragging() {
            let delta = ctx.input(|i| i.zoom_delta());
            if delta.is_finite() && delta > 0. && delta != 1. {
                self.scale = (self.scale * delta).clamp(0.85, 1.65);
            }
        }
        if self.mode == Mode::Reorder {
            if key(Modifiers::COMMAND | Modifiers::SHIFT, Key::S) {
                reader.save(true);
            } else if key(Modifiers::COMMAND, Key::S) && reader.dirty() {
                reader.save(false);
            } else if key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                || key(Modifiers::COMMAND, Key::Y)
            {
                self.history(reader, Movement::Redo);
            } else if key(Modifiers::COMMAND, Key::Z) {
                self.history(reader, Movement::Undo);
            }
        }
        if !self.grid.dragging()
            && !self.merge_grid.dragging()
            && !self.list.dragging()
            && !Popup::is_any_open(ctx)
            && key(Modifiers::NONE, Key::Escape)
        {
            if self.mode != Mode::Reorder
                && ctx
                    .memory(|m| m.focused())
                    .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some())
            {
                if let Some(id) = ctx.memory(|m| m.focused()) {
                    ctx.memory_mut(|m| m.surrender_focus(id));
                }
            } else {
                *close = true;
            }
        }
    }

    pub(super) fn strip(&mut self, reader: &mut Reader, ctx: &Context, colors: Palette) {
        let compact = ctx.content_rect().width() < 820.;
        TopBottomPanel::top("arrange-summary")
            .frame(surface(colors.sidebar, 9, colors.border))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(29.);
                    let count = reader.count() as usize;
                    match self.mode {
                        Mode::Reorder => {
                            let n = self.grid.selected().len();
                            ui.label(RichText::new(format!("已選 {n} / {count} 頁")).strong());
                            ui.separator();
                            let left = self.grid.selected().first().copied().unwrap_or(0);
                            let right = self.grid.selected().last().map_or(count, |p| p + 1);
                            for (name, enabled, gap) in [
                                ("移至最前", left > 0, 0),
                                ("往前", left > 0, left.saturating_sub(1)),
                                ("往後", right < count, (right + 1).min(count)),
                                ("移至最後", right < count, count),
                            ] {
                                if ui
                                    .add_enabled(enabled && !reader.busy, button(name))
                                    .clicked()
                                {
                                    let pages = self.grid.selected().to_vec();
                                    self.move_pages(reader, &pages, gap);
                                }
                            }
                            if ui.available_width() > 505. {
                                ui.separator();
                                ui.label(
                                    RichText::new(
                                        "拖曳重排 · Ctrl 多選 · Shift 連選 · Alt + 方向鍵移動",
                                    )
                                    .size(13.)
                                    .color(colors.muted),
                                );
                            }
                        }
                        Mode::Merge => {
                            if ui.add_enabled(!reader.busy, button("加入 PDF")).clicked()
                                && let Some(paths) = rfd::FileDialog::new()
                                    .add_filter("PDF", &["pdf"])
                                    .pick_files()
                            {
                                self.add(reader, paths);
                            }
                            if !self.sources.iter().any(|s| s.current)
                                && self.sources.len() < io::MAX_SOURCES
                                && ui.add_enabled(!reader.busy, button("加入本檔")).clicked()
                            {
                                self.sources.push(Source {
                                    id: 0,
                                    name: self.title.clone(),
                                    page_count: count,
                                    current: true,
                                    range: String::new(),
                                });
                                self.list.select(0);
                                self.update_list(Some(0));
                                reader.status.clear();
                                reader.error = None;
                            }
                            ui.separator();
                            let count = if self.seq.invalid.is_some() {
                                "檢查頁碼".into()
                            } else {
                                format!("{} 份文件 · {} 頁", self.sources.len(), self.seq.count)
                            };
                            ui.label(RichText::new(count).strong());
                            if !compact && ui.available_width() > 480. {
                                ui.label(
                                    RichText::new("拖入多份 PDF，拖曳左側檔名調整次序。")
                                        .color(colors.muted),
                                );
                            }
                        }
                        Mode::Split => {
                            if let Ok((parts, skipped)) = self.split.summary(count) {
                                ui.label(
                                    RichText::new(format!("{count} 頁 → {parts} 份 PDF")).strong(),
                                );
                                if skipped > 0 {
                                    ui.label(
                                        RichText::new(format!("略過 {skipped} 頁"))
                                            .color(colors.accent),
                                    );
                                }
                            } else {
                                ui.label("請檢查左側設定");
                            }
                            if self.split.mode() == SplitMode::Gaps {
                                let gap = self.grid.active() + 1;
                                let label = if self.split.cuts().contains(&gap) {
                                    "移除分割點"
                                } else {
                                    "在此頁後分割"
                                };
                                if ui
                                    .add_enabled(gap < count && !reader.busy, button(label))
                                    .clicked()
                                {
                                    self.split.toggle_gap(gap, count);
                                }
                            }
                            if !compact && ui.available_width() > 480. {
                                ui.label(
                                    RichText::new("點左側預覽檔名，可定位要輸出的頁面。")
                                        .color(colors.muted),
                                );
                            }
                        }
                    }
                    if ui.available_width() > 152. {
                        self.zoom_controls(ui);
                    }
                });
            });
    }
}
