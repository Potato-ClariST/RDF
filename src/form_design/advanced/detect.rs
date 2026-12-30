//! Suggestions are generated from visible PDF text and simple vector
//! geometry. Image-only regions are never classified as empty forms.
use super::*;
use eframe::egui::pos2;

const MAX_OBJECTS: usize = 5000;
const MAX_SUGGESTIONS: usize = 64;

struct Label {
    rect: Rect,
    value: String,
}
struct Hint {
    rect: Rect,
    origin: Origin,
    kind: Kind,
    name: String,
}

fn points(area: Rect, size: Vec2) -> Rect {
    Rect::from_min_max(
        (area.min.to_vec2() * size).to_pos2(),
        (area.max.to_vec2() * size).to_pos2(),
    )
}

fn normalize(area: Rect, size: Vec2) -> Rect {
    Rect::from_min_max(
        (area.min.to_vec2() / size).to_pos2(),
        (area.max.to_vec2() / size).to_pos2(),
    )
}

fn name(label: &str) -> String {
    label
        .trim()
        .trim_end_matches([':', '：', '_', '＿', ' '])
        .chars()
        .filter(|c| !c.is_control() && *c != '.')
        .take(70)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn unique(label: &str, kind: Kind, names: &mut HashSet<String>) -> String {
    let clean = name(label);
    if !clean.is_empty() && names.insert(clean.clone()) {
        return clean;
    }
    let base = if clean.is_empty() {
        kind.label()
    } else {
        clean.as_str()
    };
    let mut i = if clean.is_empty() { 1 } else { 2 };
    loop {
        let value = format!("{base} {i}");
        if names.insert(value.clone()) {
            return value;
        }
        i += 1;
    }
}

fn nearby(hint: &Hint, labels: &[Label]) -> String {
    let r = hint.rect;
    let mut best = f32::INFINITY;
    let mut value = String::new();
    for item in labels {
        let dy = (r.center().y - item.rect.center().y).abs();
        let before = r.left() - item.rect.right();
        let after = item.rect.left() - r.right();
        let above = r.top() - item.rect.bottom();
        let dx = (item.rect.left() - r.left()).abs();
        let distance = if dy <= 12. && (0.0..=96.).contains(&before) {
            before + dy
        } else if hint.kind == Kind::Checkbox && dy <= 12. && (0.0..=36.).contains(&after) {
            after + dy
        } else if dx <= 36. && (0.0..=20.).contains(&above) {
            above + dx + 12.
        } else {
            continue;
        };
        if distance < best && !item.value.is_empty() {
            value = item.value.clone();
            best = distance;
        }
    }
    value
}

fn words(mut rect: Rect, value: &str, labels: &mut Vec<Label>, hints: &mut Vec<Hint>) {
    let text = value.trim();
    if text.is_empty() || text.chars().count() > 160 || rect.width() < rect.height() * 0.6 {
        return;
    }
    let label = text.trim_end_matches(['_', '＿']);
    let count = text[label.len()..].chars().count();
    if count >= 4 {
        let weight = |s: &str| {
            s.chars()
                .map(|c| if c.is_ascii() { 1. } else { 1.8 })
                .sum::<f32>()
        };
        let width = rect.width() * weight(&text[label.len()..]) / weight(text);
        let bounds = Rect::from_min_max(
            pos2(rect.right() - width + 1., rect.bottom() - 21.),
            rect.right_bottom(),
        );
        hints.push(Hint {
            rect: bounds,
            origin: Origin::Underline,
            kind: Kind::Text,
            name: name(label),
        });
        rect.max.x = bounds.min.x - 2.;
        if label.trim().is_empty() {
            return;
        }
    }
    labels.push(Label {
        rect,
        value: label.trim().to_owned(),
    });
}

fn gaps(labels: &[Label], obstacles: &[Rect], size: Vec2, hints: &mut Vec<Hint>) {
    for label in labels {
        if !label.value.ends_with([':', '：'])
            || label.value.chars().count() > 50
            || label.rect.height() > 28.
        {
            continue;
        }
        let y = label.rect.center().y;
        let x = label.rect.right() + 8.;
        let mut end = (x + 180.).min(size.x - 14.);
        for obstacle in obstacles {
            if obstacle.left() >= x && obstacle.top() < y + 10. && obstacle.bottom() > y - 10. {
                end = end.min(obstacle.left() - 6.);
            }
        }
        if end - x >= 52. {
            hints.push(Hint {
                origin: Origin::Gap,
                kind: Kind::Text,
                name: name(&label.value),
                rect: Rect::from_min_max(pos2(x, y - 11.), pos2(end, y + 11.)),
            });
        }
    }
}

fn path_hint(rect: Rect, stroke: bool, filled: bool, segments: usize, size: Vec2) -> Option<Hint> {
    let (w, h) = (rect.width(), rect.height());
    let (origin, kind, rect) =
        if (stroke || filled) && h <= 3. && (38.0..=size.x * 0.75).contains(&w) {
            let r = Rect::from_min_max(
                pos2(rect.left(), rect.center().y - 22.),
                pos2(rect.right(), rect.center().y - 1.),
            );
            (Origin::Line, Kind::Text, r)
        } else if stroke && !filled && (4..=5).contains(&segments) {
            let r = rect.shrink(1.);
            let kind = if (11.0..=26.).contains(&w) && (w - h).abs() < 3. {
                Kind::Checkbox
            } else if (38.0..=size.x * 0.85).contains(&w) && (16.0..=70.).contains(&h) {
                if h >= 38. {
                    Kind::Multiline
                } else {
                    Kind::Text
                }
            } else {
                return None;
            };
            (Origin::Box, kind, r)
        } else {
            return None;
        };
    Some(Hint {
        rect,
        origin,
        kind,
        name: String::new(),
    })
}

pub(super) fn append(
    page: &PdfPage<'_>,
    size: Vec2,
    rows: &mut Vec<Row>,
    names: &mut HashSet<String>,
) -> Result<(bool, bool)> {
    let mut obstacles = vec![];
    for annotation in page.annotations().iter() {
        if !annotation.is_hidden()
            && !annotation.is_printable_but_not_viewable()
            && let Ok(bounds) = annotation.bounds()
        {
            obstacles.push(points(viewport_bounds(page, bounds)?, size));
        }
    }
    let mut labels = vec![];
    let mut hints = vec![];
    let mut has_image = false;
    let mut visible_text = false;
    let full = Rect::from_min_size(Pos2::ZERO, size);
    let layer = page.text()?;
    if page.objects().len() > MAX_OBJECTS {
        return Ok((false, true));
    }
    for obj in page.objects().iter() {
        if !obj.is_active().unwrap_or(false) {
            continue;
        }
        let Ok(bounds) = obj.bounds() else {
            continue;
        };
        let rect = points(viewport_bounds(page, bounds.to_rect())?, size);
        if !rect.is_finite() || !rect.intersects(full) {
            continue;
        }
        if let Some(text) = obj.as_text_object() {
            if text.render_mode() == PdfPageTextRenderMode::Invisible
                || text.fill_color().is_ok_and(|c| c.alpha() == 0)
            {
                continue;
            }
            visible_text = true;
            if !full.contains_rect(rect)
                || text.render_mode() != PdfPageTextRenderMode::FilledUnstroked
                || obj.get_clip_path().is_some_and(|c| !c.is_empty())
            {
                obstacles.push(rect);
                continue;
            }
            let before = labels.len();
            let original = hints.len();
            words(rect, &layer.for_object(text), &mut labels, &mut hints);
            if labels.len() > before {
                obstacles.push(labels[before].rect);
            } else if hints.len() == original {
                obstacles.push(rect);
            }
        } else if let Some(path) = obj.as_path_object() {
            let stroke = path.is_stroked().unwrap_or(false);
            let filled = path
                .fill_mode()
                .is_ok_and(|mode| mode != PdfPathFillMode::None);
            if let Some(hint) =
                path_hint(rect, stroke, filled, path.segments().len() as usize, size)
            {
                hints.push(hint);
            } else if filled && rect.area() < full.area() * 0.8 {
                obstacles.push(rect);
            }
        } else {
            has_image |= obj.as_image_object().is_some();
            obstacles.push(rect);
        }
    }
    if has_image && !visible_text {
        return Ok((true, false));
    }
    gaps(&labels, &obstacles, size, &mut hints);
    let mut picks = vec![];
    let mut limited = false;
    for mut hint in hints {
        if !full.contains_rect(hint.rect)
            || !hint.rect.is_positive()
            || obstacles
                .iter()
                .any(|r| r.intersect(hint.rect.shrink(0.25)).is_positive())
        {
            continue;
        }
        if hint.name.is_empty() {
            hint.name = nearby(&hint, &labels);
        }
        if hint.origin == Origin::Line && hint.name.is_empty() {
            continue;
        }
        let rect = normalize(hint.rect, size);
        let spec = Spec {
            kind: hint.kind,
            name: String::new(),
            tooltip: String::new(),
            required: false,
            choices: vec![],
        };
        if placement(page, &spec, rect, page.annotations().len(), 0).is_err() {
            continue;
        }
        if picks.len() >= MAX_SUGGESTIONS || rows.len() + picks.len() >= MAX_FIELDS {
            limited = true;
            break;
        }
        obstacles.push(hint.rect);
        picks.push(hint);
    }
    picks.sort_by(|a, b| {
        a.rect
            .top()
            .total_cmp(&b.rect.top())
            .then(a.rect.left().total_cmp(&b.rect.left()))
    });
    for (offset, hint) in picks.into_iter().enumerate() {
        rows.push(Row {
            id: page.annotations().len() + offset,
            name: unique(&hint.name, hint.kind, names),
            bounds: normalize(hint.rect, size),
            kind: hint.kind,
            origin: hint.origin,
            selected: false,
            required: false,
            rule: Rule::default(),
            value: String::new(),
        });
    }
    Ok((false, limited))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_lines_boxes_and_bounded_gaps() {
        let size = vec2(600., 780.);
        let line = Rect::from_min_size(pos2(150., 120.), vec2(160., 1.));
        let field = path_hint(line, true, false, 2, size).unwrap();
        assert_eq!(field.kind, Kind::Text);
        assert_eq!(field.rect.height(), 21.);
        let square = Rect::from_min_size(pos2(20., 200.), vec2(15., 15.));
        assert_eq!(
            path_hint(square, true, false, 5, size).unwrap().kind,
            Kind::Checkbox
        );
        assert!(path_hint(square, true, true, 5, size).is_none());
        let mut labels = vec![];
        let mut hints = vec![];
        words(
            Rect::from_min_size(pos2(15., 112.), vec2(55., 10.)),
            "姓名：",
            &mut labels,
            &mut hints,
        );
        assert_eq!(name(&nearby(&field, &labels)), "姓名");
        gaps(&labels, &[line], size, &mut hints);
        assert_eq!(hints[0].rect.right(), 144.);
        words(
            Rect::from_min_size(pos2(30., 200.), vec2(188., 10.)),
            "日期：__________",
            &mut labels,
            &mut hints,
        );
        assert_eq!(hints[1].origin, Origin::Underline);
        assert_eq!(hints[1].name, "日期");
        let mut used = HashSet::new();
        assert_eq!(unique("日期.", Kind::Text, &mut used), "日期");
        assert_eq!(unique("日期", Kind::Text, &mut used), "日期 2");
    }
}
