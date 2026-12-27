//! Ctrl+H shares the document search and the current highlighted occurrence.
use super::*;
use crate::{
    job::Job,
    pdf::replace::{Options, Plan},
};

#[derive(Clone, Copy, PartialEq, Default)]
enum Scope {
    #[default]
    Current,
    Page,
    All,
}

#[derive(Default)]
pub(super) struct Replace {
    pub open: bool,
    pub preview: Option<Box<Plan>>,
    pub applying: Option<usize>,
    scope: Scope,
    value: String,
    focus: bool,
}

impl Reader {
    fn can_replace(&self) -> bool {
        let access = self.access();
        access.copy && access.edit && self.redactions.is_none()
    }

    pub(super) fn open_replace(&mut self) {
        self.panel = Panel::Search;
        if !self.can_replace() {
            self.status = "此文件不允許取代文字".into();
            self.focus_search = true;
            return;
        }
        self.replacement.open = true;
        self.replacement.focus = self.match_count > 0;
        self.focus_search = !self.replacement.focus;
    }

    pub(super) fn replacement_input(&mut self, ui: &mut Ui) -> bool {
        if !self.replacement.open || !self.can_replace() {
            return false;
        }
        let response = ui.add_sized(
            [ui.available_width(), 30.],
            TextEdit::singleline(&mut self.replacement.value)
                .id_salt("replace-with")
                .hint_text("取代為"),
        );
        if std::mem::take(&mut self.replacement.focus) {
            response.request_focus();
        }
        response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
    }

    pub(super) fn replace_controls(&mut self, ui: &mut Ui, enter: bool) {
        if !self.can_replace() {
            return;
        }
        if !self.replacement.open {
            if ui.link("取代文字  ·  Ctrl+H").clicked() {
                self.open_replace();
            }
            return;
        }
        ui.horizontal(|ui| {
            for (scope, label) in [
                (Scope::Current, "這筆"),
                (Scope::Page, "本頁"),
                (Scope::All, "全部"),
            ] {
                ui.selectable_value(&mut self.replacement.scope, scope, label);
            }
        });
        let valid = match self.replacement.scope {
            Scope::Current => self.current_hit().is_some(),
            Scope::Page => self
                .results
                .as_ref()
                .is_some_and(|r| r.iter().any(|m| m.page == self.page)),
            Scope::All => self.match_count > 0,
        };
        let ready = valid && !self.busy && self.find.running.is_none();
        ui.horizontal(|ui| {
            let start = ui
                .add_enabled(ready, button("預覽取代"))
                .on_disabled_hover_text("請先搜尋並選擇相符的文字")
                .clicked();
            if start || (enter && ready) {
                self.review_replacements();
            } else if enter && self.find.running.is_none() {
                self.begin_search(true);
            }
            if ui.button("收起").clicked() {
                self.replacement.open = false;
            }
        });
        if self.match_count > 0 && !valid {
            ui.small("點選結果或按 F3 選擇一筆");
        }
        ui.separator();
    }

    fn review_replacements(&mut self) {
        let Some(results) = &self.results else { return };
        let pages: Vec<_> = results
            .iter()
            .filter(|m| self.replacement.scope == Scope::All || m.page == self.page)
            .map(|m| (m.page, m.count))
            .collect();
        let within = if self.replacement.scope == Scope::Current {
            self.current_hit()
        } else {
            None
        };
        if pages.is_empty() || (self.replacement.scope == Scope::Current && within.is_none()) {
            return;
        }
        let first = pages[0].0 + 1;
        let last = pages[pages.len() - 1].0 + 1;
        let job = Job::default();
        let options = Options {
            pages,
            within,
            query: self.query.trim().into(),
            replacement: self.replacement.value.clone(),
        };
        if self.request(Request::ReviewReplacements(options, job.clone())) {
            self.tools.job = Some((job, "準備取代預覽", first, last));
        }
    }

    pub(super) fn replace_dialog(&mut self, ctx: &Context) {
        let Some(plan) = &mut self.replacement.preview else {
            return;
        };
        let mut apply = false;
        let mut cancel = false;
        let colors = Palette::current(ctx);
        let modal=Modal::new(Id::new("replace-preview")).show(ctx,|ui|{
            ui.set_width((ctx.content_rect().width()-72.).clamp(310.,530.));
            ui.heading("預覽取代");
            ui.add_space(4.);
            let count=plan.count();
            let summary=if plan.changes.is_empty() {
                "沒有可安全取代的文字".to_owned()
            }else{
                format!("已選 {count} 筆 · 共 {} 行",plan.changes.len())
            };
            ui.horizontal(|ui|{
                ui.strong(summary);
                if plan.changes.len()>1{
                    ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                        if ui.button("取消全選").clicked(){for change in &mut plan.changes { change.selected=false; }}
                        if ui.button("全選").clicked(){for change in &mut plan.changes { change.selected=true; }}
                    });
                }
            });
            if plan.skipped>0 {
                ui.label(format!("已略過 {} 筆。相同文字、掃描文字、跨物件或整行刪除請分開處理。",plan.skipped));
            }
            if !plan.changes.is_empty() {
                ui.add_space(4.);
                let height=(ctx.content_rect().height()-282.).clamp(104.,375.);
                let line=ui.text_style_height(&TextStyle::Body).max(18.);
                let row=3.*line+4.*ui.spacing().item_spacing.y+16.;
                ScrollArea::vertical().id_salt("change-list").max_height(height).show_rows(ui,row,plan.changes.len(),|ui,range|{
                    for i in range {
                        let change=&mut plan.changes[i];
                        ui.push_id(i,|ui|{
                            ui.allocate_ui_with_layout(vec2(ui.available_width(),row),Layout::top_down(Align::Min),|ui|{
                                ui.separator();
                                ui.checkbox(&mut change.selected,format!("第 {} 頁 · 第 {} 行 · {} 筆",change.page+1,i+1,change.count));
                                let entry=|ui:&mut Ui, label:&str,value:&str,color:Color32|{
                                    ui.horizontal(|ui|{
                                        ui.small(label);
                                        ui.add(Label::new(RichText::new(value).color(color)).truncate()).on_hover_text(value);
                                    });
                                };
                                entry(ui,"原文",&change.before,colors.muted);
                                entry(ui,"改為",&change.after,colors.accent);
                            });
                        });
                    }
                });
                ui.separator();
                ui.small("套用後可一次復原。若無法保留字型或文字重疊，整批將維持原狀。");
            }
            if let Some(error)=&self.error {ui.colored_label(ui.visuals().error_fg_color,error);}
            ui.add_space(6.);
            ui.horizontal(|ui|{
                if !plan.changes.is_empty() {
                    let enabled=plan.count()>0 && !self.busy;
                    apply=ui.add_enabled(enabled,Button::new(RichText::new("套用取代").color(Color32::WHITE)).fill(colors.accent))
                        .on_hover_text("Ctrl+Enter").clicked() ||
                        (enabled && ui.input_mut(|i|i.consume_key(Modifiers::COMMAND,Key::Enter)));
                }
                cancel=ui.button("返回").clicked();
            });
        });
        if apply {
            let count = plan.count();
            let first = plan.changes[0].page + 1;
            let last = plan.changes[plan.changes.len() - 1].page + 1;
            let task = plan.clone();
            let job = Job::default();
            if self.request(Request::Edit(
                self.page,
                Edit::ReplaceMatches(task, job.clone()),
            )) {
                self.tools.job = Some((job, "取代並核對文字", first, last));
                self.replacement.applying = Some(count);
            }
        } else if cancel || modal.should_close() {
            self.replacement.preview = None;
            self.error = None;
            self.replacement.focus = true;
        }
    }
}
