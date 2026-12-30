//! Split control pane. The preview and saved output share one set of rules.
use super::organize_sources::parse_ranges;
use crate::appearance::Palette;
use eframe::egui::*;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitMode {
    Gaps,
    Every,
    Ranges,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Part {
    /// Zero-based, exclusive end in the source document.
    pub range: Range<usize>,
    pub filename: String,
}

pub struct SplitPanel {
    mode: SplitMode,
    cuts: Vec<usize>,
    every: String,
    ranges: String,
    prefix: String,
    active: Option<usize>,
    reset_scroll: bool,
    changed: bool,
}

impl SplitPanel {
    pub fn new(prefix: impl Into<String>) -> Self {
        Self {
            mode: SplitMode::Gaps,
            cuts: Vec::new(),
            every: "1".into(),
            ranges: String::new(),
            prefix: prefix.into(),
            active: None,
            reset_scroll: true,
            changed: false,
        }
    }

    pub fn mode(&self) -> SplitMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: SplitMode) {
        if self.mode != mode {
            self.mode = mode;
            self.reset_preview();
        }
    }

    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    fn reset_preview(&mut self) {
        self.changed = true;
        self.active = None;
        self.reset_scroll = true;
    }

    /// One gap after each indicated number of pages (and before that index).
    pub fn cuts(&self) -> &[usize] {
        &self.cuts
    }

    pub fn toggle_gap(&mut self, before: usize, count: usize) {
        if before == 0 || before >= count {
            return;
        }
        match self.cuts.binary_search(&before) {
            Ok(i) => {
                self.cuts.remove(i);
            }
            Err(i) => self.cuts.insert(i, before),
        }
        self.changed = true;
        self.active = None;
    }

    /// (output files, skipped pages). No per-file allocation in the two
    /// modes that cover the entire document.
    pub fn summary(&self, count: usize) -> Result<(usize, usize), String> {
        Ok(self.plan(count)?.summary())
    }

    pub fn parts(&self, count: usize) -> Result<Vec<Part>, String> {
        let plan = self.plan(count)?;
        Ok((0..plan.len()).map(|i| plan.part(i)).collect())
    }

    fn plan(&self, count: usize) -> Result<Plan<'_>, String> {
        if count == 0 {
            return Err("文件沒有頁面".into());
        }
        let sections = match self.mode() {
            SplitMode::Gaps => {
                let end = self.cuts.partition_point(|gap| *gap < count);
                Sections::Gaps(&self.cuts()[..end])
            }
            SplitMode::Every => {
                let digits = self.every.trim();
                let number = digits.chars().try_fold(0usize, |v, c| {
                    let d = match c {
                        '0'..='9' => c as usize - '0' as usize,
                        '０'..='９' => c as usize - '０' as usize,
                        _ => return None,
                    };
                    v.checked_mul(10)?.checked_add(d)
                });
                let Some(pages) = number.filter(|n| (1..=count).contains(n)) else {
                    return Err(format!("每份頁數限 1 至 {count}"));
                };
                Sections::Every(pages)
            }
            SplitMode::Ranges => {
                if self.ranges.trim().is_empty() {
                    return Err("輸入頁碼，例如 1-3, 5".into());
                }
                // Validate all overlaps together. The merge parser coalesces
                // adjacent spans, but here commas always start a new file.
                let groups = || self.ranges.split([',', '，', '、']);
                let mut ranges = parse_ranges(&self.ranges, count)?;
                if ranges.len() != groups().count() {
                    ranges.clear();
                    for group in groups() {
                        ranges.extend(parse_ranges(group, count)?);
                    }
                }
                Sections::Ranges(ranges)
            }
        };
        let plan = Plan {
            sections,
            count,
            prefix: self.prefix.trim(),
        };
        plan.validate_names()?;
        Ok(plan)
    }
}

enum Sections<'a> {
    Gaps(&'a [usize]),
    Every(usize),
    Ranges(Vec<Range<usize>>),
}

struct Plan<'a> {
    sections: Sections<'a>,
    count: usize,
    prefix: &'a str,
}

impl Plan<'_> {
    fn len(&self) -> usize {
        match &self.sections {
            Sections::Gaps(cuts) => cuts.len() + 1,
            Sections::Every(pages) => self.count.div_ceil(*pages),
            Sections::Ranges(ranges) => ranges.len(),
        }
    }

    fn summary(&self) -> (usize, usize) {
        let skipped = match &self.sections {
            Sections::Ranges(ranges) => self.count - ranges.iter().map(Range::len).sum::<usize>(),
            _ => 0,
        };
        (self.len(), skipped)
    }

    fn width(&self) -> usize {
        (self.len().ilog10() as usize + 1).max(3)
    }

    fn validate_names(&self) -> Result<(), String> {
        let prefix = self.prefix;
        if prefix.is_empty() || matches!(prefix, "." | "..") {
            return Err("請填寫檔名前綴".into());
        }
        if prefix
            .chars()
            .any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
        {
            return Err("前綴含有檔名禁用字元".into());
        }
        if let Some((head, _)) = prefix.split_once('.') {
            let stem = head.trim_end().to_ascii_uppercase();
            let serial = stem
                .strip_prefix("COM")
                .or_else(|| stem.strip_prefix("LPT"));
            if matches!(
                stem.as_str(),
                "CON" | "AUX" | "NUL" | "PRN" | "CONIN$" | "CONOUT$"
            ) || serial.is_some_and(|s| s.chars().count() == 1 && "123456789¹²³".contains(s))
            {
                return Err("請更改系統保留的檔名".into());
            }
        }
        let units = if cfg!(windows) {
            prefix.encode_utf16().count()
        } else {
            prefix.len()
        };
        if units + 5 + self.width() > 255 {
            return Err("檔名過長，請縮短前綴".into());
        }
        Ok(())
    }

    fn part(&self, i: usize) -> Part {
        let range = match &self.sections {
            Sections::Gaps(cuts) => {
                let from = if i == 0 { 0 } else { cuts[i - 1] };
                from..cuts.get(i).copied().unwrap_or(self.count)
            }
            Sections::Every(n) => {
                let start = i * n;
                start..start.saturating_add(*n).min(self.count)
            }
            Sections::Ranges(ranges) => ranges[i].clone(),
        };
        let filename = format!(
            "{}-{:0width$}.pdf",
            self.prefix,
            i + 1,
            width = self.width()
        );
        Part { range, filename }
    }
}

impl SplitPanel {
    /// Returns the zero-based first page of a clicked or keyboard-selected
    /// output. The caller can reveal that page in the main thumbnail grid.
    pub fn show(&mut self, ui: &mut Ui, count: usize) -> Option<usize> {
        let c = Palette::current(ui.ctx());
        self.cuts.retain(|gap| *gap < count);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            ui.spacing_mut().button_padding.x = 3.;
            let width = (ui.available_width() - 8.) / 3.;
            for (mode, title, hint) in [
                (SplitMode::Gaps, "頁間", "按兩頁之間的加號分割"),
                (
                    SplitMode::Every,
                    "每 N 頁",
                    "以固定頁數分割，最後一份保留餘下頁面",
                ),
                (SplitMode::Ranges, "指定頁碼", "每個範圍各自輸出一份 PDF"),
            ] {
                if ui
                    .add_sized(
                        [width, 28.],
                        Button::new(RichText::new(title).size(12.5)).selected(self.mode == mode),
                    )
                    .on_hover_text(hint)
                    .clicked()
                {
                    self.set_mode(mode);
                }
            }
        });
        ui.horizontal(|ui| {
            ui.set_min_height(28.);
            match self.mode {
                SplitMode::Gaps => {
                    ui.label(RichText::new("按頁間的 ＋ 分割").size(13.).color(c.muted));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(!self.cuts.is_empty(), Button::new("清除"))
                            .on_hover_text("清除所有分割點")
                            .clicked()
                        {
                            self.cuts.clear();
                            self.reset_preview();
                        }
                    });
                }
                SplitMode::Every => {
                    let label = ui.label("每");
                    if ui
                        .add(
                            TextEdit::singleline(&mut self.every)
                                .id_salt("split-number")
                                .desired_width(64.)
                                .hint_text("1"),
                        )
                        .labelled_by(label.id)
                        .changed()
                    {
                        self.reset_preview();
                    }
                    ui.label("頁一份");
                }
                SplitMode::Ranges => {
                    let label = ui.label("頁碼");
                    if ui
                        .add(
                            TextEdit::singleline(&mut self.ranges)
                                .id_salt("split-ranges")
                                .desired_width(f32::INFINITY)
                                .hint_text("1-3, 5"),
                        )
                        .labelled_by(label.id)
                        .on_hover_text("每個逗號分隔一份。例如 1-3, 5 會輸出兩份 PDF。")
                        .changed()
                    {
                        self.reset_preview();
                    }
                }
            }
        });
        ui.horizontal(|ui| {
            let label = ui.label("檔名前綴");
            if ui
                .add(
                    TextEdit::singleline(&mut self.prefix)
                        .id_salt("split-prefix")
                        .desired_width(f32::INFINITY)
                        .hint_text("檔名"),
                )
                .labelled_by(label.id)
                .on_hover_text("自動加入編號及 .pdf 副檔名")
                .changed()
            {
                self.changed = true;
            }
        });
        let plan = match self.plan(count) {
            Ok(plan) => plan,
            Err(_)
                if self.mode == SplitMode::Ranges && self.ranges.trim().is_empty() && count > 0 =>
            {
                ui.label(
                    RichText::new("用逗號分隔，每組各存一份 PDF")
                        .size(13.)
                        .color(c.muted),
                );
                return None;
            }
            Err(message) => {
                ui.colored_label(c.error, message);
                return None;
            }
        };
        let (files, skipped) = plan.summary();
        let (status, color) = if skipped > 0 {
            (format!("{files} 份 · 跳過 {skipped} 頁"), c.error)
        } else {
            (format!("{files} 份 · 包含全部 {count} 頁"), c.muted)
        };
        ui.add(Label::new(RichText::new(&status).size(13.).color(color)).truncate())
            .on_hover_text(&status);
        let selected = self.active.filter(|i| *i < files);
        let mut scroll = ScrollArea::vertical()
            .id_salt("split-preview")
            .auto_shrink([false; 2])
            .animated(false)
            .min_scrolled_height(48.);
        if self.reset_scroll {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        let index = scroll
            .show_viewport(ui, |ui, view| preview(ui, view, &plan, selected, c))
            .inner;
        let page = index.map(|i| plan.part(i).range.start);
        self.reset_scroll = false;
        self.active = index.or(selected);
        page
    }
}

const STEP: f32 = 58.;

fn preview(
    ui: &mut Ui,
    view: Rect,
    plan: &Plan<'_>,
    selected: Option<usize>,
    c: Palette,
) -> Option<usize> {
    let files = plan.len();
    let size = vec2(view.width(), view.height().max(STEP * files as f32));
    let (bounds, response) = ui.allocate_exact_size(size, Sense::click());
    let row = |i: usize| {
        Rect::from_min_size(
            bounds.min + vec2(2., i as f32 * STEP + 3.),
            vec2(size.x - 4., STEP - 6.),
        )
    };
    let mut next = None;
    if response.clicked_by(PointerButton::Primary)
        && let Some(point) = response.interact_pointer_pos()
    {
        let i = ((point.y - bounds.top()) / STEP) as usize;
        if i < files && row(i).contains(point) {
            response.request_focus();
            next = Some(i);
        }
    }
    let current = selected.unwrap_or(0);
    if response.has_focus() {
        let n = (view.height() / STEP).floor().max(1.) as usize;
        let target = ui.input_mut(|input| {
            let mut pressed = |key| input.consume_key(Modifiers::NONE, key);
            if pressed(Key::ArrowUp) {
                Some(current.saturating_sub(1))
            } else if pressed(Key::ArrowDown) {
                Some((current + 1).min(files - 1))
            } else if pressed(Key::PageUp) {
                Some(current.saturating_sub(n))
            } else if pressed(Key::PageDown) {
                Some((current + n).min(files - 1))
            } else if pressed(Key::Home) {
                Some(0)
            } else if pressed(Key::End) {
                Some(files - 1)
            } else if pressed(Key::Enter) || pressed(Key::Space) {
                Some(current)
            } else {
                None
            }
        });
        if let Some(target) = target {
            ui.memory_mut(|m| m.move_focus(FocusDirection::None));
            next = Some(target);
        }
        if next.is_some() || response.gained_focus() {
            ui.scroll_to_rect(row(next.unwrap_or(current)), None);
        }
    }
    let active = next.or(selected);
    let focused = response.has_focus();
    let index = active.unwrap_or(0);
    response.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Other,
            ui.is_enabled(),
            format!("分割預覽，第 {} 份，共 {files} 份", index + 1),
        )
    });
    let first = (view.top() / STEP).floor().max(0.) as usize;
    let end = ((view.bottom() / STEP).ceil().max(0.) as usize).min(files);
    for i in first..end {
        let item = plan.part(i);
        let rect = row(i);
        let hover = response
            .hover_pos()
            .is_some_and(|point| rect.contains(point));
        let focus = focused && i == index;
        let p = ui.painter().with_clip_rect(rect);
        let fill = if active == Some(i) {
            c.selection
        } else if hover {
            c.sidebar
        } else {
            c.surface
        };
        let stroke = if focus {
            (2., c.accent)
        } else if active == Some(i) || hover {
            (1., c.accent)
        } else {
            (1., c.border)
        };
        p.rect(rect, 7., fill, stroke, StrokeKind::Inside);
        let pages = if item.range.len() == 1 {
            format!("第 {} 頁 · 1 頁", item.range.end)
        } else {
            format!(
                "第 {}–{} 頁 · {} 頁",
                item.range.start + 1,
                item.range.end,
                item.range.len()
            )
        };
        let label = |text: &str, size: f32, color: Color32, width: f32| {
            WidgetText::from(RichText::new(text).size(size).color(color)).into_galley(
                ui,
                Some(TextWrapMode::Truncate),
                width.max(1.),
                TextStyle::Body,
            )
        };
        let width = rect.width() - 20.;
        let mut title = label(&item.filename, 13., c.text, width);
        if title.elided {
            // Keep the identifying number readable when the prefix is long.
            let suffix = label(&item.filename[plan.prefix.len()..], 13., c.text, width);
            title = label(plan.prefix, 13., c.text, width - suffix.size().x - 2.);
            p.galley(
                rect.min + vec2(12. + title.size().x, 16. - suffix.size().y / 2.),
                suffix,
                c.text,
            );
        }
        let subtitle = label(&pages, 12., c.muted, width);
        for (text, y, color) in [(title, 16., c.text), (subtitle, 36., c.muted)] {
            p.galley(rect.min + vec2(10., y - text.size().y / 2.), text, color);
        }
        if hover {
            response
                .clone()
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(format!("{}\n{pages} · 點選檢視首頁", item.filename));
        }
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_gap_patterns_cover_the_source_once_in_order() {
        for count in 1..=9 {
            for mask in 0..(1 << (count - 1)) {
                let mut panel = SplitPanel::new("會議紀錄");
                for gap in (1..count).rev().filter(|i| mask & (1 << (*i - 1)) != 0) {
                    panel.toggle_gap(gap, count);
                }
                panel.toggle_gap(0, count);
                panel.toggle_gap(count, count);
                let files = panel.parts(count).unwrap();
                assert_eq!(panel.summary(count), Ok((files.len(), 0)));
                assert!(files.iter().all(|p| !p.range.is_empty()));
                assert!(files.iter().flat_map(|p| p.range.clone()).eq(0..count));
                assert!(
                    panel
                        .cuts()
                        .iter()
                        .copied()
                        .eq(files.iter().skip(1).map(|p| p.range.start))
                );
            }
        }
    }

    #[test]
    fn every_n_pages_keeps_the_remainder_and_supports_fullwidth_digits() {
        let mut panel = SplitPanel::new("章節");
        panel.set_mode(SplitMode::Every);
        panel.every = "３".into();
        let files = panel.parts(8).unwrap();
        assert_eq!(
            files.iter().map(|p| p.range.clone()).collect::<Vec<_>>(),
            [0..3, 3..6, 6..8]
        );
        assert_eq!(files[2].filename, "章節-003.pdf");
        for invalid in [
            "",
            "0",
            "9",
            "-2",
            "1.5",
            "1-2",
            "1,2",
            "10000000000000000000000",
        ] {
            panel.every = invalid.into();
            assert!(panel.summary(8).is_err(), "{invalid}");
        }
    }

    #[test]
    fn commas_always_separate_outputs_and_skip_count_is_explicit() {
        let mut panel = SplitPanel::new("隨堂筆記");
        panel.toggle_gap(4, 10);
        panel.set_mode(SplitMode::Ranges);
        panel.ranges = "7, 1–3，４、5".into();
        assert_eq!(panel.summary(10), Ok((4, 4)));
        let files = panel.parts(10).unwrap();
        assert_eq!(
            files.into_iter().map(|p| p.range).collect::<Vec<_>>(),
            [6..7, 0..3, 3..4, 4..5]
        );
        panel.set_mode(SplitMode::Gaps);
        assert_eq!(panel.summary(10), Ok((2, 0)));
        assert_eq!(panel.cuts(), [4]);
        panel.toggle_gap(4, 10);
        assert!(panel.cuts().is_empty());
        panel.set_mode(SplitMode::Ranges);
        assert_eq!(panel.summary(10), Ok((4, 4)));
        for invalid in ["", "1, ", "3-2", "1-3,3", "8-9, 1-8", "12"] {
            panel.ranges = invalid.into();
            assert_eq!(panel.summary(10).unwrap_err(), panel.parts(10).unwrap_err());
        }
    }

    #[test]
    fn generated_names_are_single_safe_components_with_sortable_numbering() {
        for bad in [
            "",
            "  ",
            ".",
            "..",
            r"..\123",
            "a/b",
            "C:save",
            "?",
            "nul.abc",
            "PrN.123",
            "lpt2.a",
            "com².1",
            "bad\u{0000}name",
        ] {
            assert!(SplitPanel::new(bad).parts(3).is_err(), "{bad}");
        }
        assert!(SplitPanel::new("x".repeat(248)).summary(2).is_err());
        let mut panel = SplitPanel::new("2026.10 報告");
        assert!(panel.parts(0).is_err());
        panel.set_mode(SplitMode::Every);
        let files = panel.parts(1_005).unwrap();
        assert_eq!(files[0].filename, "2026.10 報告-0001.pdf");
        assert!(files.windows(2).all(|p| p[0].filename < p[1].filename));
    }

    struct View {
        ctx: Context,
        panel: SplitPanel,
        size: Vec2,
        count: usize,
        labels: Vec<(String, Rect)>,
    }

    impl View {
        fn new() -> Self {
            let mut v = Self {
                ctx: Context::default(),
                panel: SplitPanel::new("講義"),
                size: vec2(238., 384.),
                count: 9,
                labels: vec![],
            };
            crate::appearance::configure(&v.ctx);
            v.frame(vec![]);
            v
        }

        fn frame(&mut self, events: Vec<Event>) -> Option<usize> {
            let mut selected = None;
            let modifiers = events
                .iter()
                .find_map(|e| match e {
                    Event::Key { modifiers, .. } => Some(*modifiers),
                    _ => None,
                })
                .unwrap_or_default();
            let output = self.ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                    modifiers,
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        selected = self.panel.show(ui, self.count).or(selected);
                    });
                },
            );
            self.labels.clear();
            for shape in output.shapes {
                if let Shape::Text(text) = shape.shape {
                    let rect = Rect::from_min_size(text.pos, text.galley.size());
                    if shape.clip_rect.intersects(rect) {
                        self.labels.push((text.galley.text().to_owned(), rect));
                    }
                }
            }
            selected
        }

        fn label(&self, text: &str) -> Rect {
            self.labels
                .iter()
                .find(|(s, _)| s == text)
                .unwrap_or_else(|| panic!("Missing {text}: {:?}", self.labels))
                .1
        }

        fn click(&mut self, text: &str) -> Option<usize> {
            let pos = self.label(text).center();
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(pos), button(true)]);
            self.frame(vec![button(false)])
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) -> Option<usize> {
            self.frame(vec![Event::Key {
                key,
                modifiers,
                physical_key: None,
                pressed: true,
                repeat: false,
            }])
        }
    }

    #[test]
    fn clicking_mode_names_and_preview_rows_tracks_each_output_start() {
        let mut v = View::new();
        v.panel.toggle_gap(4, 9);
        v.frame(vec![]);
        v.label("第 1–4 頁 · 4 頁");
        assert_eq!(v.click("講義-002.pdf"), Some(4));
        v.click("指定頁碼");
        v.frame(vec![]);
        v.click("1-3, 5");
        v.frame(vec![Event::Text("5, 1-3".into())]);
        v.label("2 份 · 跳過 5 頁");
        assert_eq!(v.click("講義-001.pdf"), Some(4));
        assert_eq!(v.click("講義-002.pdf"), Some(0));
        v.click("頁間");
        v.frame(vec![]);
        assert_eq!(v.panel.cuts(), [4]);
        v.click("清除");
        assert!(v.panel.cuts().is_empty());
        v.click("指定頁碼");
        v.frame(vec![]);
        v.label("2 份 · 跳過 5 頁");
    }

    #[test]
    fn every_n_and_prefix_fields_refresh_output_names_and_report_errors() {
        let mut v = View::new();
        v.click("每 N 頁");
        v.frame(vec![]);
        v.click("1");
        v.key(Key::A, Modifiers::COMMAND);
        v.frame(vec![Event::Text("4".into())]);
        v.label("3 份 · 包含全部 9 頁");
        v.label("第 9 頁 · 1 頁");
        v.click("講義");
        v.key(Key::A, Modifiers::COMMAND);
        v.frame(vec![Event::Text("手冊".into())]);
        v.label("手冊-003.pdf");
        assert_eq!(v.panel.parts(9).unwrap()[2].filename, "手冊-003.pdf");
        v.frame(vec![Event::Text("/".into())]);
        v.label("前綴含有檔名禁用字元");
        assert!(!v.labels.iter().any(|(text, _)| text.ends_with(".pdf")));
    }

    #[test]
    fn huge_preview_uses_visible_rows_and_keyboard_navigation_reveals_the_target() {
        let mut v = View::new();
        v.count = 10_000;
        v.panel.set_mode(SplitMode::Every);
        v.frame(vec![]);
        let shown = v
            .labels
            .iter()
            .filter(|(text, _)| text.ends_with(".pdf"))
            .count();
        assert!((1..=6).contains(&shown));
        assert_eq!(v.click("講義-00001.pdf"), Some(0));
        assert_eq!(v.key(Key::End, Modifiers::NONE), Some(9999));
        v.frame(vec![]);
        v.label("講義-10000.pdf");
        assert_eq!(v.key(Key::ArrowUp, Modifiers::NONE), Some(9998));
        assert_eq!(v.key(Key::Home, Modifiers::NONE), Some(0));
        v.frame(vec![]);
        v.label("講義-00001.pdf");
    }

    #[test]
    fn long_prefixes_preserve_the_unique_suffix_on_screen_and_the_full_name_for_saving() {
        let mut v = View::new();
        v.size.x = 202.;
        let prefix = "據點會議紀錄及相關補充資料".repeat(4);
        v.panel.prefix = prefix.clone();
        v.panel.set_mode(SplitMode::Every);
        v.frame(vec![]);
        for id in ["-001.pdf", "-002.pdf", "-003.pdf"] {
            let suffix = v.label(id);
            assert!(suffix.right() <= v.size.x);
        }
        assert_eq!(
            v.panel.parts(9).unwrap()[1].filename,
            format!("{prefix}-002.pdf")
        );
        assert_eq!(v.click("-002.pdf"), Some(1));
    }

    #[test]
    fn compact_mode_controls_fit_in_both_themes() {
        let mut v = View::new();
        v.panel.ranges = "1-3, 5".into();
        for theme in [Theme::Light, Theme::Dark] {
            v.ctx.set_theme(theme);
            for width in [202., 238., 320.] {
                v.size = vec2(width, 228.);
                for mode in [SplitMode::Gaps, SplitMode::Every, SplitMode::Ranges] {
                    v.panel.set_mode(mode);
                    v.frame(vec![]);
                    let gap = v.label("頁間");
                    let every = v.label("每 N 頁");
                    let ranges = v.label("指定頁碼");
                    assert!(gap.right() < every.left() && every.right() < ranges.left());
                    assert!(v.label("講義-001.pdf").bottom() < v.size.y);
                    for (text, rect) in &v.labels {
                        assert!(
                            rect.left() >= -1. && rect.right() <= v.size.x + 1.,
                            "{text} {rect:?}"
                        );
                    }
                }
            }
        }
    }
}
