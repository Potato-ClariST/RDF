use super::*;
use crate::paper::Paper;

pub(super) struct Dialog {
    paper: Paper,
    after: Option<i32>,
    source: Option<Paper>,
}

impl Reader {
    pub(super) fn start_paper(&mut self, insert: bool) {
        if self.busy || insert && (!self.access().edit || self.info.is_none()) {
            return;
        }
        let source = if insert {
            self.active_text()
                .map(|page| {
                    let mm = |v: f32| (v * 254.0 / 72.0).round() * 0.1;
                    Paper {
                        width_mm: mm(page.size.x),
                        height_mm: mm(page.size.y),
                        count: 1,
                    }
                })
                .filter(|size| size.validate().is_ok())
        } else {
            None
        };
        self.paper_dialog = Some(Dialog {
            paper: source.unwrap_or_default(),
            after: insert.then_some(self.page),
            source,
        });
    }

    pub(super) fn paper_dialog(&mut self, ctx: &Context) {
        let Some(mut state) = self.paper_dialog.take() else {
            return;
        };
        let colors = Palette::current(ctx);
        let paper = &mut state.paper;
        let mut confirm = false;
        let mut cancel = false;
        let enter = !ctx.wants_keyboard_input() && ctx.input(|i| i.key_pressed(Key::Enter));
        let modal = Modal::new(Id::new("paper_size"))
            .frame(Frame::popup(&ctx.style()).inner_margin(16))
            .show(ctx, |ui| {
                ui.set_width(408.0);
                ui.spacing_mut().item_spacing = vec2(8.0, 9.0);
                ui.heading(if state.after.is_some() {
                    "插入空白頁"
                } else {
                    "新增空白 PDF"
                });
                let subhead = match state.after {
                    Some(index) => format!("插入位置　　第 {} 頁之後", index + 1),
                    None => "在新分頁中建立文件".to_owned(),
                };
                ui.label(RichText::new(subhead).color(colors.muted));
                ui.add_space(1.0);
                ui.horizontal(|ui| {
                    for (name, width, height) in Paper::PRESETS {
                        if ui
                            .add(
                                Button::selectable(paper.preset() == Some(name), name)
                                    .min_size(vec2(52.0, 28.0)),
                            )
                            .clicked()
                        {
                            let landscape = paper.landscape();
                            paper.width_mm = width;
                            paper.height_mm = height;
                            paper.set_landscape(landscape);
                        }
                    }
                    if let Some(source) = state.source
                        && ui.button("同本頁").clicked()
                    {
                        *paper = Paper {
                            count: paper.count,
                            ..source
                        };
                    }
                });
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(211.0);
                        Grid::new("paper_fields")
                            .num_columns(2)
                            .spacing(vec2(16.0, 9.0))
                            .show(ui, |ui| {
                                ui.label("方向");
                                ui.horizontal(|ui| {
                                    for (label, landscape) in [("直向", false), ("橫向", true)]
                                    {
                                        if ui
                                            .add(
                                                Button::selectable(
                                                    paper.landscape() == landscape,
                                                    label,
                                                )
                                                .min_size(vec2(58.0, 27.0)),
                                            )
                                            .clicked()
                                        {
                                            paper.set_landscape(landscape);
                                        }
                                    }
                                });
                                ui.end_row();
                                for (label, value) in [
                                    ("寬度", &mut paper.width_mm),
                                    ("高度", &mut paper.height_mm),
                                ] {
                                    let caption = ui.label(label);
                                    ui.add_sized(
                                        vec2(124.0, 27.0),
                                        DragValue::new(value)
                                            .range(Paper::MIN_MM..=Paper::MAX_MM)
                                            .speed(0.5)
                                            .fixed_decimals(1)
                                            .suffix(" mm"),
                                    )
                                    .labelled_by(caption.id);
                                    ui.end_row();
                                }
                                let label = ui.label("頁數");
                                ui.add_sized(
                                    vec2(124.0, 27.0),
                                    DragValue::new(&mut paper.count)
                                        .range(1..=Paper::MAX_COUNT)
                                        .suffix(" 頁"),
                                )
                                .labelled_by(label.id);
                                ui.end_row();
                            });
                    });
                    page_preview(ui, colors, *paper);
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("點選數值即可輸入")
                            .size(13.0)
                            .color(colors.muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = if state.after.is_some() {
                            "插入"
                        } else {
                            "建立"
                        };
                        confirm = ui
                            .add(primary(label, colors).min_size(vec2(86.0, 32.0)))
                            .clicked();
                        cancel = ui.add(button("取消").min_size(vec2(72.0, 32.0))).clicked();
                    });
                });
            });
        if modal.should_close() || cancel {
            return;
        }
        if (confirm || enter) && paper.validate().is_ok() {
            if let Some(page) = state.after {
                self.request(Request::Edit(page, Edit::InsertBlank(*paper)));
            } else {
                self.request(Request::Create(*paper));
            }
        } else {
            self.paper_dialog = Some(state);
        }
    }
}

fn page_preview(ui: &mut Ui, colors: Palette, paper: Paper) {
    let (rect, _) = ui.allocate_exact_size(vec2(184.0, 140.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, colors.workspace);
    let bounds = Rect::from_center_size(rect.center() - vec2(0.0, 10.0), vec2(148.0, 88.0));
    let page = scale_to(bounds, vec2(paper.width_mm, paper.height_mm));
    painter.rect_filled(page.translate(vec2(2.0, 3.0)), 1.0, colors.border);
    painter.rect(
        page,
        1.0,
        Color32::WHITE,
        Stroke::new(1.0_f32, colors.action),
        StrokeKind::Outside,
    );
    if page.width() >= 42.0 && page.height() >= 22.0 {
        painter.text(
            page.center(),
            Align2::CENTER_CENTER,
            paper.preset().unwrap_or("自訂"),
            FontId::proportional(13.0),
            colors.action,
        );
    }
    let size = format!("{:.1} × {:.1} mm", paper.width_mm, paper.height_mm);
    painter.text(
        rect.center_bottom() - vec2(0.0, 7.0),
        Align2::CENTER_BOTTOM,
        size,
        FontId::proportional(13.0),
        colors.text,
    );
}

impl Reader {
    pub(super) fn home(&mut self, ui: &mut Ui, ctx: &Context) {
        let colors = Palette::current(ctx);
        let area = ui.available_rect_before_wrap();
        let width = (area.width() - 36.0).clamp(320.0, 566.0);
        let rows = self
            .recent_count()
            .min(((area.height() - 318.) / 34.).clamp(1., 3.) as usize);
        let extra = if rows > 0 {
            48. + rows as f32 * 34.
        } else {
            0.
        };
        let base = (area.height() - extra - 16.).clamp(262., 310.);
        let card = Rect::from_center_size(area.center(), vec2(width, base + extra));
        let drag = !self.busy && ctx.input(|input| !input.raw.hovered_files.is_empty());
        let painter = ui.painter().clone();
        painter.rect_filled(
            card.translate(vec2(0.0, 4.0)),
            16.0,
            Color32::from_black_alpha(10),
        );
        painter.rect(
            card,
            16.0,
            colors.surface,
            if drag {
                Stroke::new(2.0_f32, colors.accent)
            } else {
                Stroke::new(1.0_f32, colors.border)
            },
            StrokeKind::Inside,
        );
        let content = card.shrink(34.0);
        let left = content.left_top();
        let heading = if drag {
            "放開以開啟文件"
        } else {
            "PDF 閱讀與編輯"
        };
        painter.text(
            left,
            Align2::LEFT_TOP,
            heading,
            FontId::proportional(28.0),
            colors.text,
        );
        painter.text(
            left + vec2(0.0, 52.0),
            Align2::LEFT_TOP,
            "拖放 PDF 或 Office 文件，或建立新文件。",
            FontId::proportional(15.0),
            colors.muted,
        );
        paint_sheet(&painter, content.right_top() + vec2(-46.0, 35.0), colors);
        let button_width = (content.width() - 12.0) * 0.5;
        let compact = base < 303.;
        let top = if compact { 78. } else { 105. };
        let gap = if compact { 47. } else { 58. };
        let control = |ui: &mut Ui, column: usize, row: usize, label: &str, shortcut: &str| {
            let active = row == 0 && column == 0;
            let rect = Rect::from_min_size(
                left + vec2(
                    column as f32 * (button_width + 12.0),
                    top + row as f32 * gap,
                ),
                vec2(button_width, if compact { 38. } else { 45. }),
            );
            let button = if active {
                primary(label, colors)
            } else {
                button(label)
            };
            let response = ui.put(rect, button.corner_radius(7.0));
            if !shortcut.is_empty() {
                painter.text(
                    rect.right_center() - vec2(12.0, 0.0),
                    Align2::RIGHT_CENTER,
                    shortcut,
                    FontId::proportional(12.0),
                    if active {
                        Color32::from_rgb(210, 225, 255)
                    } else {
                        colors.muted
                    },
                );
            }
            response.clicked()
        };
        ui.add_enabled_ui(!self.busy, |ui| {
            if control(ui, 0, 0, "開啟 PDF", "Ctrl+O") {
                self.choose_file();
            }
            if control(ui, 1, 0, "新增空白 PDF", "Ctrl+N") {
                self.start_paper(false);
            }
            if control(ui, 0, 1, "從圖片建立 PDF", "") {
                self.choose_images();
            }
            if control(ui, 1, 1, "從 Office 建立 PDF", "") {
                self.choose_office();
            }
            let example = Rect::from_min_size(
                pos2(content.right() - 92., card.top() + base - 61.),
                vec2(92., 30.),
            );
            if ui
                .put(example, Button::new("開啟範例").frame(false))
                .clicked()
            {
                self.request(Request::Example);
            }
        });
        if rows > 0 {
            let top = card.top() + base - 21.;
            painter.hline(content.x_range(), top, Stroke::new(1.0_f32, colors.border));
            self.recent_home(
                ui,
                Rect::from_min_max(
                    pos2(content.left(), top + 12.),
                    pos2(content.right(), card.bottom() - 12.),
                ),
                rows,
            );
        } else {
            painter.text(
                content.left_bottom() + vec2(0.0, if compact { 0.0 } else { 5.0 }),
                Align2::LEFT_BOTTOM,
                "PDF、PNG、JPEG、DOCX、XLSX、PPTX",
                FontId::proportional(13.0),
                colors.muted,
            );
        }
    }
}

fn paint_sheet(p: &Painter, center: Pos2, colors: Palette) {
    let rect = Rect::from_center_size(center, vec2(53.0, 67.0));
    p.rect_filled(rect.translate(vec2(-14.0, 6.0)), 5.0, colors.selection);
    p.rect_filled(rect.translate(vec2(10.0, -5.0)), 5.0, colors.action);
    p.rect(
        rect,
        5.0,
        Color32::WHITE,
        Stroke::new(1.0_f32, Color32::from_rgb(193, 209, 243)),
        StrokeKind::Inside,
    );
    for (y, width) in [(30.0, 35.0), (38.0, 31.0), (46.0, 35.0), (54.0, 20.0)] {
        p.rect_filled(
            Rect::from_min_size(rect.min + vec2(9.0, y), vec2(width, 2.5)),
            1.0,
            Color32::from_rgb(164, 183, 219),
        );
    }
    p.rect_filled(
        Rect::from_min_size(rect.min + vec2(9.0, 11.0), vec2(14.0, 8.0)),
        1.0,
        colors.action,
    );
}
