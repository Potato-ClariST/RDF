//! Document review. Keep a snapshot only while the active revision is current.
use super::*;
use crate::page_text::search::{Term, fold};
use crate::pdf::comments::{List, Row, Thread};
use crate::review::Rgb;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Filter {
    query: String,
    options: SearchOptions,
}

impl Filter {
    fn new(query: &str, options: SearchOptions) -> Self {
        Self {
            query: query.trim().to_owned(),
            options,
        }
    }
    fn matcher(&self) -> Option<Term> {
        (!self.query.trim().is_empty()).then(|| self.options.term(&self.query))
    }
    fn show(&mut self, ui: &mut Ui, label: &str) -> bool {
        let old = self.options;
        let entry = ui
            .horizontal(|ui| {
                let space = ui.available_width() - if self.query.is_empty() { 0. } else { 46. };
                let input = ui.add_sized(
                    [space, 28.],
                    TextEdit::singleline(&mut self.query).hint_text(label),
                );
                input.widget_info(|| {
                    WidgetInfo::labeled(WidgetType::TextEdit, input.enabled(), label)
                });
                if !self.query.is_empty() && ui.small_button("清除").clicked() {
                    self.query.clear();
                    input.request_focus();
                    true
                } else {
                    input.changed()
                }
            })
            .inner;
        if !self.query.is_empty() || self.options != SearchOptions::default() {
            find::options_ui(ui, &mut self.options);
        }
        entry || old != self.options
    }
}

fn matches(term: &Term, s: &str) -> bool {
    if term.options.match_case {
        term.ranges(s).next().is_some()
    } else {
        term.ranges(&fold(s)).next().is_some()
    }
}

pub(super) fn bookmark_filter(ui: &mut Ui, filter: &mut Filter, info: &Info) -> Vec<usize> {
    filter.show(ui, "搜尋書籤");
    let term = filter.matcher();
    let indices: Vec<usize> = info
        .outline
        .iter()
        .enumerate()
        .filter(|(_, item)| term.as_ref().is_none_or(|t| matches(t, &item.title)))
        .map(|(i, _)| i)
        .collect();
    if term.is_some() && !info.outline.is_empty() {
        ui.label(format!("{} / {} 個書籤", indices.len(), info.outline.len()));
    }
    indices
}

#[derive(Default)]
struct Facets {
    kinds: BTreeSet<&'static str>,
    authors: BTreeSet<String>,
    colors: BTreeSet<Option<Rgb>>,
}

#[derive(Default)]
struct Filters {
    text: Filter,
    kind: Option<&'static str>,
    author: Option<String>,
    color: Option<Option<Rgb>>,
}

impl Filters {
    fn select(&self, list: &List) -> Vec<usize> {
        let term = self.text.matcher();
        list.threads
            .iter()
            .enumerate()
            .filter_map(|(n, thread)| {
                let root = &thread.root;
                if self.kind.is_some_and(|k| k != root.kind)
                    || self.color.is_some_and(|rgb| rgb != root.color)
                {
                    return None;
                }
                let found = std::iter::once(root).chain(&thread.replies).any(|row| {
                    self.author.as_ref().is_none_or(|a| a == &row.author)
                        && term.as_ref().is_none_or(|t| {
                            [row.author.as_str(), &row.body, row.kind]
                                .iter()
                                .any(|s| matches(t, s))
                        })
                });
                found.then_some(n)
            })
            .collect()
    }

    fn show(&mut self, ui: &mut Ui, facets: &Facets) -> bool {
        let mut changed = self.text.show(ui, "搜尋批註、回覆或作者");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            let width = ((ui.available_width() - 8.) / 3.).floor();
            ui.spacing_mut().combo_width = width;
            let kind = self.kind.unwrap_or("類型");
            ComboBox::from_id_salt("review-kind")
                .selected_text(kind)
                .width(width)
                .truncate()
                .show_ui(ui, |ui| {
                    changed |= ui
                        .selectable_value(&mut self.kind, None, "所有類型")
                        .clicked();
                    for &kind in &facets.kinds {
                        changed |= ui
                            .selectable_value(&mut self.kind, Some(kind), kind)
                            .clicked();
                    }
                })
                .response
                .on_hover_text("按主批註類型篩選");
            let color = self.color.map_or_else(|| "顏色".to_owned(), color_name);
            let response = ComboBox::from_id_salt("review-color")
                .width(width)
                .truncate()
                .selected_text(color)
                .show_ui(ui, |ui| {
                    changed |= ui
                        .selectable_value(&mut self.color, None, "所有顏色")
                        .clicked();
                    for &color in &facets.colors {
                        ui.horizontal(|ui| {
                            swatch(ui, color);
                            changed |= ui
                                .selectable_value(&mut self.color, Some(color), color_name(color))
                                .clicked();
                        });
                    }
                })
                .response;
            response.on_hover_text("按主批註顏色篩選");
            let name = self.author.as_deref().map_or("作者", byline);
            ComboBox::from_id_salt("review-author")
                .selected_text(name)
                .width(width)
                .truncate()
                .show_ui(ui, |ui| {
                    ui.set_max_width(220.);
                    changed |= ui
                        .selectable_value(&mut self.author, None, "所有作者")
                        .clicked();
                    for author in &facets.authors {
                        changed |= ui
                            .selectable_value(
                                &mut self.author,
                                Some(author.clone()),
                                byline(author),
                            )
                            .clicked();
                    }
                })
                .response
                .on_hover_text("按批註或回覆作者篩選");
        });
        changed
    }
}

fn byline(author: &str) -> &str {
    if author.trim().is_empty() {
        "未署名"
    } else {
        author
    }
}
fn color_name(color: Option<Rgb>) -> String {
    color.map_or_else(|| "未指定".into(), paint::color_name)
}
fn swatch(ui: &mut Ui, color: Option<Rgb>) {
    let rect = ui.allocate_exact_size(Vec2::splat(12.), Sense::hover()).0;
    let fill = color.map_or(Color32::TRANSPARENT, paint::rgb);
    ui.painter().circle(
        rect.center(),
        5.5,
        fill,
        Stroke::new(1.0_f32, ui.visuals().weak_text_color()),
    );
}

#[derive(Default)]
pub(super) struct State {
    list: Option<List>,
    requested: bool,
    filters: Filters,
    facets: Facets,
    filtered: Vec<usize>,
    active: Option<usize>,
    pub(super) outline: Filter,
    pub(super) author: String,
}
impl State {
    pub(super) fn invalidate(&mut self) {
        self.list = None;
        self.requested = false;
        self.active = None;
        self.facets = Facets::default();
        self.filtered.clear();
    }

    pub(super) fn received(&mut self, list: List) {
        self.facets = Facets::default();
        for t in &list.threads {
            self.facets.kinds.insert(t.root.kind);
            self.facets.colors.insert(t.root.color);
            for row in std::iter::once(&t.root).chain(&t.replies) {
                self.facets.authors.insert(row.author.clone());
            }
        }
        self.filtered = self.filters.select(&list);
        self.list = Some(list);
    }
    pub(super) fn paint(&self, painter: &Painter, index: i32, page: Rect, colors: Palette) {
        if let Some(i) = self.active
            && let Some(list) = &self.list
            && let Some(t) = list.threads.get(i)
            && t.root.page == index
            && let Some(anchor) = t.root.anchor
        {
            let rect = annotation_pixels(page, anchor).expand(4.);
            painter.rect_stroke(
                rect,
                4.,
                Stroke::new(4.0_f32, Color32::WHITE),
                StrokeKind::Middle,
            );
            painter.rect_stroke(
                rect,
                4.,
                Stroke::new(2.0_f32, colors.accent),
                StrokeKind::Middle,
            );
        }
    }
}

enum Action {
    Follow(usize),
    Reply(usize),
    Remove(i32, usize),
    Export,
}

fn card(
    ui: &mut Ui,
    n: usize,
    thread: &Thread,
    active: bool,
    can_edit: bool,
    colors: Palette,
) -> Option<Action> {
    let mut action = None;
    let root = &thread.root;
    let border = if active { colors.accent } else { colors.border };
    let frame = Frame::new()
        .inner_margin(9)
        .corner_radius(7.)
        .stroke(Stroke::new(1.0_f32, border))
        .fill(colors.surface);
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            swatch(ui, root.color);
            if ui
                .add(egui::Link::new(format!(
                    "第 {} 頁 · {}",
                    root.page + 1,
                    root.kind
                )))
                .on_hover_text("前往批註位置")
                .clicked()
            {
                action = Some(Action::Follow(n));
            }
            if !thread.replies.is_empty() {
                ui.weak(format!("{} 則回覆", thread.replies.len()));
            }
        });
        let render = |ui: &mut Ui, row: &Row| {
            ui.add(Label::new(RichText::new(byline(&row.author)).size(14.).strong()).truncate())
                .on_hover_text(byline(&row.author));
            if row.body.is_empty() {
                return false;
            }
            ui.add(Label::new(&row.body).wrap().sense(Sense::click()))
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
        };
        if render(ui, root) {
            action = Some(Action::Follow(n))
        }
        for row in &thread.replies {
            ui.separator();
            ui.indent(("reply", row.index), |ui| {
                if render(ui, row) {
                    action = Some(Action::Follow(n))
                }
                if can_edit
                    && row.writable
                    && row.kind == "文字註解"
                    && ui.small_button("移除回覆").clicked()
                {
                    action = Some(Action::Remove(row.page, row.index));
                }
            });
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(can_edit && root.writable, button("回覆"))
                .on_disabled_hover_text("此批註已鎖定或文件僅供閱讀")
                .clicked()
            {
                action = Some(Action::Reply(n));
            }
            if !root.writable {
                ui.weak("已鎖定");
            }
        });
    });
    action
}

impl Reader {
    pub(super) fn review_search_links(&mut self, ui: &mut Ui) {
        for (label, panel) in [("批註", Panel::Comments), ("書籤", Panel::Outline)] {
            if ui
                .add_enabled(
                    !self.busy && self.redactions.is_none(),
                    egui::Link::new(label),
                )
                .on_hover_text(format!("在{label}中搜尋目前的字詞"))
                .clicked()
            {
                let term = Filter::new(&self.query, self.search_options);
                if panel == Panel::Comments {
                    self.comments.filters = Filters {
                        text: term,
                        ..Default::default()
                    };
                    if let Some(list) = &self.comments.list {
                        self.comments.filtered = self.comments.filters.select(list);
                    }
                    self.comments.active = None;
                } else {
                    self.comments.outline = term;
                }
                self.panel = panel;
                self.find.review = false;
            }
        }
    }

    pub(super) fn comments_panel(&mut self, ui: &mut Ui) {
        let Some(access) = self.info.as_ref().map(|i| i.access) else {
            return;
        };
        if !access.copy {
            ui.label("此文件禁止擷取批註文字");
            return;
        }
        let Some(list) = &self.comments.list else {
            if self.busy {
                ui.spinner();
            } else if !self.comments.requested || ui.button("重新載入批註").clicked() {
                self.comments.requested = self.request(Request::Comments);
            }
            return;
        };
        if list.threads.is_empty() {
            ui.label("文件未有批註");
            ui.weak("可在「編輯」加入註解、螢光筆或手寫標記。");
            return;
        }
        let colors = Palette::current(ui.ctx());
        let mut action = None;
        let revision = list.revision;
        let allowed = !self.busy && self.redactions.is_none();
        let writable = allowed && access.edit;
        let id = self.active_tab;
        ScrollArea::vertical()
            .id_salt(("comments", id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width());
                if self.comments.filters.show(ui, &self.comments.facets) {
                    self.comments.filtered = self.comments.filters.select(list);
                    self.comments.active = None;
                }
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} / {} 則",
                            self.comments.filtered.len(),
                            list.threads.len()
                        ))
                        .color(colors.muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                allowed
                                    && !self.comments.filtered.is_empty()
                                    && pdf::comments::can_export(access),
                                button("匯出摘要"),
                            )
                            .on_hover_text("把篩選後的批註及相關回覆匯出為可列印的 PDF")
                            .on_disabled_hover_text("沒有符合的批註，或此文件不允許匯出")
                            .clicked()
                        {
                            action = Some(Action::Export);
                        }
                        if ui
                            .small_button("重設")
                            .on_hover_text("清除搜尋及所有篩選條件")
                            .clicked()
                        {
                            self.comments.filters = Default::default();
                            self.comments.filtered = (0..list.threads.len()).collect();
                            self.comments.active = None;
                        }
                    });
                });
                if self.comments.filtered.is_empty() {
                    ui.weak("找不到符合的批註");
                }
                ui.add_enabled_ui(allowed, |ui| {
                    for &n in &self.comments.filtered {
                        if let Some(click) = ui
                            .push_id((revision, n), |ui| {
                                card(
                                    ui,
                                    n,
                                    &list.threads[n],
                                    self.comments.active == Some(n),
                                    writable,
                                    colors,
                                )
                            })
                            .inner
                        {
                            action = Some(click);
                        }
                    }
                });
            });
        match action {
            Some(Action::Follow(n)) | Some(Action::Reply(n)) => {
                let replying = matches!(action, Some(Action::Reply(_)));
                let root = &list.threads[n].root;
                let page = root.page;
                let parent = root.index;
                let area = root.anchor;
                self.comments.active = Some(n);
                self.remember_jump();
                self.restore_place(Place {
                    page,
                    fit: self.fit,
                    zoom: self.zoom,
                    continuous: self.continuous,
                    facing: self.facing,
                    x: area.map_or(0.5, |r| r.center().x),
                    y: area.map_or(0., |r| (r.top() - 0.06).max(0.)),
                });
                if replying && writable {
                    self.error = None;
                    self.draft = Some(TextDraft {
                        target: TextTarget::Reply {
                            page,
                            revision,
                            parent,
                        },
                        value: String::new(),
                        focus: true,
                    });
                }
            }
            Some(Action::Remove(page, index)) if writable => {
                self.request(Request::Edit(page, Edit::RemoveAnnotation(index)));
            }
            Some(Action::Export) => {
                let source = self.info.as_ref().and_then(|i| i.path.as_deref());
                let title = source
                    .and_then(Path::file_stem)
                    .and_then(|n| n.to_str())
                    .unwrap_or("RDF");
                let mut chooser = rfd::FileDialog::new()
                    .add_filter("PDF", &["pdf"])
                    .set_title("匯出可列印的批註摘要")
                    .set_file_name(format!("{title} - 批註摘要.pdf"));
                if let Some(dir) = source.and_then(Path::parent) {
                    chooser = chooser.set_directory(dir);
                }
                if let Some(path) = chooser.save_file() {
                    self.request(Request::CommentSummary {
                        revision,
                        selected: self.comments.filtered.clone(),
                        path,
                    });
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review;
    fn row(author: &str, text: &str, reply: bool) -> Row {
        Row {
            page: 0,
            index: usize::from(reply),
            kind: "文字註解",
            author: author.into(),
            body: text.into(),
            color: Some(review::YELLOW),
            reply,
            anchor: None,
            writable: true,
        }
    }
    #[test]
    fn matching_replies_include_the_parent_once_and_combine_filters() {
        let threads = vec![
            Thread {
                root: row("Chris", "Project", false),
                replies: vec![row("阿明", "Cat", true), row("Ada", "cat", true)],
            },
            Thread {
                root: row("Chris", "cats", false),
                replies: vec![],
            },
        ];
        let list = List {
            revision: 0,
            threads,
        };
        let mut filter = Filters {
            text: Filter::new("cat", Default::default()),
            ..Default::default()
        };
        assert_eq!(filter.select(&list), [0, 1]);
        filter.text.options.whole_word = true;
        assert_eq!(filter.select(&list), [0]);
        filter.author = Some("阿明".into());
        assert_eq!(filter.select(&list), [0]);
        filter.text.options.match_case = true;
        assert!(filter.select(&list).is_empty());
        filter.text.query = "Cat".into();
        filter.color = Some(Some(review::RED));
        assert!(filter.select(&list).is_empty());
        filter.color = Some(Some(review::YELLOW));
        filter.kind = Some("方框");
        assert!(filter.select(&list).is_empty());
        filter.kind = Some("文字註解");
        assert_eq!(filter.select(&list), [0]);
    }
}
