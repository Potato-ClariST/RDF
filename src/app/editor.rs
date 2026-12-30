use super::*;

pub(super) const MARKUP_TOOLS: [(Markup, &str); 3] = [
    (Markup::Highlight, "螢光筆"),
    (Markup::Underline, "底線"),
    (Markup::Strikeout, "刪除線"),
];

fn control(ui: &Ui, count: usize, label: &'static str, selected: bool) -> Button<'static> {
    let width =
        (ui.available_width() - ui.spacing().item_spacing.x * (count - 1) as f32) / count as f32;
    let height = if ui.ctx().content_rect().height() < 530. {
        26.
    } else {
        30.
    };
    Button::new(label)
        .min_size(vec2(width.floor(), height))
        .selected(selected)
}

impl Reader {
    pub(super) fn editor(&mut self, ctx: &Context) {
        if !self.editing || self.count() == 0 {
            return;
        }
        let colors = Palette::current(ctx);
        SidePanel::right("editor")
            .resizable(false)
            .show_separator_line(false)
            .exact_width(220.0)
            .frame(surface(colors.surface, 14, colors.border))
            .show(ctx, |ui| {
                let compact = ctx.content_rect().height() < 625.;
                ui.spacing_mut().item_spacing = vec2(6.0, if compact { 3. } else { 6. });
                ui.spacing_mut().button_padding = vec2(4.0, if compact { 2. } else { 5. });
                // Switching sections never hides a pending tool or an undo action.
                let selected = if self.tool == PageTool::Field {
                    2
                } else {
                    usize::from(self.page_tools_open)
                };
                let tabs = std::array::from_fn::<_, 3, _>(|i| {
                    control(ui, 3, ["內容", "頁面", "表單"][i], i == selected)
                });
                ui.horizontal(|ui| {
                    for (index, button) in tabs.into_iter().enumerate() {
                        if ui.add_enabled(!self.busy, button).clicked() && selected != index {
                            self.page_tools_open = index == 1;
                            self.set_tool(if index == 2 {
                                PageTool::Field
                            } else {
                                PageTool::Select
                            });
                        }
                    }
                });
                let undo = self.info.as_ref().is_some_and(|info| info.can_undo);
                let redo = self.info.as_ref().is_some_and(|info| info.can_redo);
                let [left, right] = ["復原", "重做"].map(|label| control(ui, 2, label, false));
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(undo && !self.busy, left)
                        .on_hover_text("Ctrl+Z")
                        .clicked()
                    {
                        self.request(Request::Undo);
                    }
                    if ui
                        .add_enabled(redo && !self.busy, right)
                        .on_hover_text("Ctrl+Y")
                        .clicked()
                    {
                        self.request(Request::Redo);
                    }
                });
                ui.separator();
                ScrollArea::vertical()
                    .id_salt(("editor_tools", selected))
                    .show(ui, |ui| {
                        if self.tool == PageTool::Field {
                            self.form_panel(ui, colors);
                        } else if self.page_tools_open {
                            self.manage_pages(ui, colors);
                        } else {
                            self.content_tools(ui, colors);
                        }
                    });
            });
    }

    fn tool_row<const N: usize>(&mut self, ui: &mut Ui, tools: [(PageTool, &'static str); N]) {
        let buttons = tools.map(|(tool, label)| (tool, control(ui, N, label, self.tool == tool)));
        ui.horizontal(|ui| {
            for (tool, button) in buttons {
                let response = ui.add_enabled(!self.busy, button);
                if let PageTool::Markup(kind) = tool {
                    let color = paint::rgb(self.paint.markup(kind));
                    let center = response.rect.center_bottom() - vec2(0.0, 3.0);
                    let half = vec2(12.0, 0.0);
                    ui.painter()
                        .line_segment([center - half, center + half], Stroke::new(2.0_f32, color));
                    if response.clicked() && self.selection.is_some() {
                        self.mark_selection(kind);
                        continue;
                    }
                }
                if response.clicked() {
                    self.toggle_tool(tool);
                }
            }
        });
    }

    fn content_tools(&mut self, ui: &mut Ui, colors: Palette) {
        let compact = ui.ctx().content_rect().height() < 625.;
        if !compact {
            ui.label(RichText::new("文字與圖片").strong());
        }
        self.tool_row(
            ui,
            [(PageTool::Text, "新增文字"), (PageTool::Object, "選取物件")],
        );
        self.tool_row(
            ui,
            [
                (PageTool::Image, "放置圖片"),
                (PageTool::Comment, "文字註解"),
            ],
        );
        if ui
            .add_enabled(
                !self.busy && self.access().edit,
                control(ui, 1, "填寫與簽名", self.tool == PageTool::Mark),
            )
            .clicked()
        {
            self.open_marks(ui.ctx());
        }
        if self.tool == PageTool::Mark {
            self.mark_controls(ui, colors);
            return;
        }
        if self.tool == PageTool::Object {
            ui.add_space(3.0);
            self.object_panel(ui, colors);
            return;
        }
        if let Some(mark) = self.selected_mark() {
            let current = mark.color;
            let palette = if mark.highlight || mark.note.is_some() {
                paint::Swatches::Marker
            } else if matches!(mark.geometry, Some(AnnotationGeometry::Ink(_))) {
                paint::Swatches::Ink
            } else {
                paint::Swatches::Pen
            };
            let (index, edit, note, movable) =
                (mark.index, mark.editable, mark.note.clone(), mark.movable);
            ui.separator();
            if let Some(ref text) = note {
                ui.label(
                    RichText::new(if edit {
                        "文字註解"
                    } else {
                        "文字註解 · 已鎖定"
                    })
                    .strong(),
                );
                ScrollArea::vertical()
                    .id_salt("comment_body")
                    .max_height(72.0)
                    .show(ui, |ui| {
                        ui.add(Label::new(text).wrap());
                    });
            } else if !edit {
                ui.label("此標記已鎖定");
            } else if movable {
                ui.label(RichText::new("拖曳圖形可移動，拖曳角點可調整大小。").color(colors.muted));
            } else {
                ui.label("已選取標記");
            }
            if edit {
                if let Some(color) = ui
                    .add_enabled_ui(!self.busy, |ui| {
                        paint::picker(ui, "標記顏色", palette, current)
                    })
                    .inner
                {
                    self.recolor(index, color);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if let Some(text) = note {
                        if ui.button("編輯").clicked() {
                            self.draft = Some(TextDraft {
                                target: TextTarget::ExistingComment(index),
                                value: text,
                                focus: true,
                            });
                        }
                        if ui.button("移動").clicked() {
                            self.set_tool(PageTool::MoveAnnotation(index));
                        }
                    }
                    if ui.add_enabled(!self.busy, button("移除標記")).clicked() {
                        self.request(Request::Edit(self.page, Edit::RemoveAnnotation(index)));
                    }
                });
            }
            if ui.button("取消選取").on_hover_text("Esc").clicked() {
                self.selected_annotation = None;
            }
            return;
        }
        if !compact {
            ui.add_space(4.0);
            ui.label(RichText::new("繪圖與標記").strong());
        }
        self.tool_row(
            ui,
            [
                (PageTool::Ink, "手寫"),
                (PageTool::Shape(Outline::Rectangle), "方框"),
                (PageTool::Shape(Outline::Ellipse), "橢圓"),
            ],
        );
        self.tool_row(
            ui,
            MARKUP_TOOLS.map(|(tool, name)| (PageTool::Markup(tool), name)),
        );
        ui.separator();
        self.tool_palette(ui);
        ui.add_space(2.0);
        let hint = match self.tool {
            PageTool::Object | PageTool::Crop | PageTool::Redact | PageTool::Field => return,
            PageTool::Text | PageTool::Comment => "在頁面上點一下，再輸入文字。",
            PageTool::Image => "點擊放置位置，再選擇圖片或簽名圖檔。",
            PageTool::Mark => return,
            PageTool::Snapshot => "拖曳框選快照，放開即複製。按 Esc 取消。",
            PageTool::Shape(_) => "在頁面拖曳以繪製圖形。按 Esc 取消。",
            PageTool::Ink => "拖曳以手寫或簽名。按 Esc 結束。",
            PageTool::Markup(_) => "拖曳選取文字可連續標記。按 Esc 結束。",
            PageTool::MoveAnnotation(_) => "點擊標記的新位置。",
            PageTool::Select if self.selection.is_some() => {
                "選擇標記工具，或按 Ctrl+C 複製所選文字。"
            }
            PageTool::Select => "雙擊文字可修改。拖曳選取文字後，點選標記工具。",
        };
        ui.label(RichText::new(hint).color(colors.muted));
    }

    fn manage_pages(&mut self, ui: &mut Ui, colors: Palette) {
        if ui.available_height() < 285.0 {
            ui.spacing_mut().item_spacing.y = 3.0;
        }
        let [arrange, merge, split] =
            ["重排", "合併", "分割"].map(|name| control(ui, 3, name, false));
        ui.horizontal(|ui| {
            for (choice, mode) in [
                (arrange, organizer::Mode::Reorder),
                (merge, organizer::Mode::Merge),
                (split, organizer::Mode::Split),
            ] {
                let enabled = self.can_organize()
                    && (mode == organizer::Mode::Reorder
                        || pdf::organizer_io::permitted(self.access()));
                if ui
                    .add_enabled(enabled, choice)
                    .on_disabled_hover_text("文件正忙，或權限不允許這項操作")
                    .clicked()
                {
                    self.open_organizer(mode);
                }
            }
        });
        ui.label(
            RichText::new(format!("第 {} 頁 / 共 {} 頁", self.page + 1, self.count())).strong(),
        );
        let [up, down] = ["上移", "下移"].map(|name| control(ui, 2, name, false));
        ui.horizontal(|ui| {
            if ui.add_enabled(!self.busy && self.page > 0, up).clicked() {
                self.request(Request::Edit(self.page, Edit::Move(self.page - 1)));
            }
            if ui
                .add_enabled(!self.busy && self.page + 1 < self.count(), down)
                .clicked()
            {
                self.request(Request::Edit(self.page, Edit::Move(self.page + 1)));
            }
        });
        let [rotate, crop] = [
            ("順時針旋轉", false),
            ("裁切本頁", self.tool == PageTool::Crop),
        ]
        .map(|(name, active)| control(ui, 2, name, active));
        ui.horizontal(|ui| {
            if ui.add_enabled(!self.busy, rotate).clicked() {
                self.request(Request::Edit(self.page, Edit::Rotate));
            }
            if ui.add_enabled(!self.busy, crop).clicked() {
                self.toggle_tool(PageTool::Crop);
            }
        });
        if self.tool == PageTool::Crop {
            ui.label(RichText::new("拖曳以保留所框選的範圍。按 Esc 取消。").color(colors.muted));
        }
        ui.add_space(2.0);
        ui.label(RichText::new("在本頁後插入").strong());
        let [blank, import] = ["空白頁", "其他 PDF"].map(|name| control(ui, 2, name, false));
        ui.horizontal(|ui| {
            if ui.add_enabled(!self.busy, blank).clicked() {
                self.start_paper(true);
            }
            if ui.add_enabled(!self.busy, import).clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("PDF", &["pdf"])
                    .pick_file()
            {
                self.request(Request::Edit(self.page, Edit::Import(path)));
            }
        });
        ui.add_space(2.0);
        ui.label(RichText::new("匯出與移除").strong());
        let [extract, split, png, remove] = ["擷取頁面", "快速分兩份", "匯出 PNG", "刪除本頁"]
            .map(|name| control(ui, 2, name, false));
        ui.horizontal(|ui| {
            let allowed = !self.busy && pdf::organizer_io::permitted(self.access());
            if ui
                .add_enabled(allowed, extract)
                .on_hover_text("擷取指定範圍的頁面")
                .clicked()
            {
                self.extract_range = Some((self.page + 1, self.page + 1));
            }
            if ui
                .add_enabled(allowed && self.page + 1 < self.count(), split)
                .on_hover_text("在本頁後分成兩份 PDF")
                .clicked()
                && let Some(directory) = rfd::FileDialog::new()
                    .set_title("選擇輸出資料夾")
                    .pick_folder()
            {
                self.request(Request::Split {
                    after: self.page + 1,
                    directory,
                });
            }
        });
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!self.busy && self.access().copy, png)
                .on_hover_text("將本頁匯出為圖片")
                .clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("PNG", &["png"])
                    .set_file_name(format!("RDF-page-{}.png", self.page + 1))
                    .save_file()
            {
                if path
                    .extension()
                    .is_none_or(|ext| ext.eq_ignore_ascii_case("png"))
                {
                    self.request(Request::ExportImage {
                        page: self.page,
                        path: path.with_extension("png"),
                    });
                } else {
                    self.error = Some("請使用 .png 副檔名".into());
                }
            }
            if ui
                .add_enabled(self.count() > 1 && !self.busy, remove)
                .clicked()
            {
                self.delete_prompt = true;
            }
        });
    }
}
