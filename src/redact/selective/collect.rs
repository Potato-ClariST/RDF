//! Collect candidates for an independent proof render. Only fixed primitive
//! types are eligible. Unknown geometry, unsupported fonts, images and forms
//! remain represented by their already-redacted display pixels.
use super::*;
use crate::pdf::document_point;

const MAX_ITEMS: usize = 4096;

struct Frame<'a> {
    origin: Vec2,
    x: Vec2,
    y: Vec2,
    size: Vec2,
    pixels: Vec2,
    blocked: &'a [Rect],
}

impl<'a> Frame<'a> {
    fn new(page: &PdfPage<'_>, size: Vec2, pixels: Vec2, blocked: &'a [Rect]) -> Result<Self> {
        let corner = |point| -> Result<Vec2> {
            let (x, y) = document_point(page, point)?;
            // Round away the sub-millipoint noise in PDFium's conversion
            // of integer page corners. The independent proof is still exact.
            let exact = |v: f32| {
                if (v - v.round()).abs() < 0.0005 {
                    v.round()
                } else {
                    v
                }
            };
            Ok(vec2(exact(x.value), exact(y.value)))
        };
        let origin = corner(pos2(0., 1.))?;
        let right = corner(pos2(1., 1.))? - origin;
        let up = corner(Pos2::ZERO)? - origin;
        // Preserve exact quarter turns without introducing a tiny scale.
        // Tiny baseline changes otherwise alter the renderer's antialiasing.
        let axis = |direction: Vec2, length: f32| {
            let ratio = |span: f32| {
                let v = length / span;
                if (v.abs() - 1.).abs() < 0.000001 {
                    v.signum()
                } else {
                    v
                }
            };
            if direction.x == 0. {
                vec2(0., ratio(direction.y))
            } else if direction.y == 0. {
                vec2(ratio(direction.x), 0.)
            } else {
                Vec2::splat(f32::NAN)
            }
        };
        let x = axis(right, size.x);
        let y = axis(up, size.y);
        ensure!(
            origin.is_finite() && x.is_finite() && y.is_finite() && x.dot(y).abs() < 0.00001,
            INVALID
        );
        Ok(Self {
            origin,
            x,
            y,
            size,
            pixels,
            blocked,
        })
    }

    fn direction(&self, v: Vec2) -> Vec2 {
        vec2(self.x.dot(v), self.y.dot(v))
    }
    fn point(&self, (x, y): (PdfPoints, PdfPoints)) -> Pos2 {
        self.direction(vec2(x.value, y.value) - self.origin)
            .to_pos2()
    }
    fn bounds(&self, rect: PdfRect) -> Rect {
        Rect::from_two_pos(
            self.point((rect.left(), rect.bottom())),
            self.point((rect.right(), rect.top())),
        )
    }
    fn area(&self, rect: Rect, pad: f32) -> Option<Rect> {
        let normalized = Rect::from_min_max(
            pos2(rect.left() / self.size.x, 1. - rect.max.y / self.size.y),
            pos2(rect.right() / self.size.x, 1. - rect.min.y / self.size.y),
        );
        if !normalized.is_finite() || !normalized.is_positive() || !UNIT.contains_rect(normalized) {
            return None;
        }
        let pixels = pixel_rect(normalized, self.pixels, pad);
        self.allowed(pixels).then_some(pixels)
    }
    fn allowed(&self, rect: Rect) -> bool {
        !self.blocked.iter().any(|r| r.intersects(rect))
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Style {
    face: Face,
    color: [u8; 3],
    size: f32,
    right: Vec2,
    up: Vec2,
    anchor: Pos2,
}

fn opaque(color: PdfColor) -> Option<[u8; 3]> {
    let rgb = [color.red(), color.green(), color.blue()];
    (color.alpha() == 255 && rgb.iter().any(|v| *v < 240)).then_some(rgb)
}

fn typeface(name: &str, ch: char) -> Option<Face> {
    // No source font names or font data are inserted in the new document.
    // Reconstruct only printable characters using our own resources.
    let name = name.to_ascii_lowercase();
    let bold = name.contains("bold");
    if !ch.is_ascii() {
        return matches!(ch,'\u{00c0}'..='\u{024f}'|'\u{3001}'..='\u{303f}'|
            '\u{3041}'..='\u{30ff}'|'\u{3400}'..='\u{9fff}'|'\u{ff01}'..='\u{ff60}')
        .then_some(Face::Local(bold));
    }
    if !ch.is_ascii_graphic() {
        return None;
    }
    if name.contains("jhenghei")
        || name.contains("yahei")
        || name.contains("mingliu")
        || name.contains("meiryo")
    {
        return Some(Face::Local(bold));
    }
    let italic = name.contains("italic") || name.contains("oblique");
    let family = if name.contains("courier") {
        0
    } else if name.contains("times") {
        1
    } else {
        2
    };
    let index = usize::from(bold) + 2 * usize::from(italic);
    Some(Face::Standard(
        [
            [
                "Courier",
                "Courier-Bold",
                "Courier-Oblique",
                "Courier-BoldOblique",
            ],
            [
                "Times-Roman",
                "Times-Bold",
                "Times-Italic",
                "Times-BoldItalic",
            ],
            [
                "Helvetica",
                "Helvetica-Bold",
                "Helvetica-Oblique",
                "Helvetica-BoldOblique",
            ],
        ][family][index],
    ))
}

struct Letter {
    style: Style,
    origin: Pos2,
    ink: Rect,
    pixels: Rect,
    value: char,
}

fn letter(frame: &Frame<'_>, glyph: &PdfPageTextChar<'_>) -> Option<Letter> {
    // pdfium-render 0.9.7 returns Ok(true) for native status 0 (a valid
    // mapping), despite the method name. The partial-run test guards this.
    let valid_mapping = glyph.has_unicode_map_error().ok()?;
    if glyph.is_generated().ok()?
        || !valid_mapping
        || glyph.render_mode().ok()? != PdfPageTextRenderMode::FilledUnstroked
    {
        return None;
    }
    let value = glyph.unicode_char()?;
    let object = glyph.text_object().ok()?;
    let face = typeface(&object.font().name(), value)?;
    let color = opaque(glyph.fill_color().ok()?)?;
    let size = object.unscaled_font_size().value;
    let m = object.matrix().ok()?;
    let right = frame.direction(vec2(m.a(), m.b()));
    let up = frame.direction(vec2(m.c(), m.d()));
    let anchor = pos2(m.e(), m.f());
    let origin = frame.point(glyph.origin().ok()?);
    if !origin.is_finite()
        || !anchor.is_finite()
        || !(2.0..=500.).contains(&size)
        || !(0.05..=20.).contains(&right.length())
        || !(0.05..=20.).contains(&up.length())
        || right.dot(up).abs() > 0.0001
    {
        return None;
    }
    let tight = frame.bounds(glyph.tight_bounds().ok()?);
    let loose = frame.bounds(glyph.loose_bounds().ok()?);
    let ink = frame.area(tight, 0.)?;
    let pixels = frame.area(tight.union(loose), 2.)?;
    let style = Style {
        face,
        color,
        size,
        right,
        up,
        anchor,
    };
    Some(Letter {
        style,
        origin,
        ink,
        pixels,
        value,
    })
}

struct Line {
    style: Style,
    text: Text,
    pixels: Rect,
    spaces: usize,
}

impl Line {
    fn new(letter: Letter) -> Self {
        let style = letter.style;
        let (x, y) = (style.right, style.up);
        let matrix = PdfMatrix::new(x.x, x.y, y.x, y.y, letter.origin.x, letter.origin.y);
        let text = Text {
            face: style.face,
            color: style.color,
            size: style.size,
            matrix,
            value: letter.value.into(),
            glyphs: vec![letter.ink],
        };
        Self {
            style,
            text,
            pixels: letter.pixels,
            spaces: 0,
        }
    }
    fn append(&mut self, next: &Letter, frame: &Frame<'_>) -> bool {
        let region = self.pixels.union(next.pixels);
        if self.style != next.style || self.text.value.len() > 4096 || !frame.allowed(region) {
            return false;
        }
        self.pixels = region;
        self.text
            .value
            .extend(std::iter::repeat_n(' ', self.spaces));
        self.spaces = 0;
        self.text.value.push(next.value);
        self.text.glyphs.push(next.ink);
        true
    }
    fn finish(self) -> Item {
        Item {
            pixels: self.pixels,
            paint: Paint::Text(self.text),
        }
    }
}

fn drawing(frame: &Frame<'_>, path: &PdfPagePathObject<'_>) -> Option<Item> {
    let matrix = path.matrix().ok()?;
    let segments = path.segments().transform(matrix);
    let count = segments.len();
    if !matches!(count, 2 | 4 | 5) {
        return None;
    }
    let mut points = Vec::new();
    for i in 0..count {
        let segment = segments.get(i).ok()?;
        if segment.segment_type()
            != if i == 0 {
                PdfPathSegmentType::MoveTo
            } else {
                PdfPathSegmentType::LineTo
            }
        {
            return None;
        }
        let point = frame.point(segment.point());
        if !point.is_finite() {
            return None;
        }
        points.push(point);
    }
    let stroked = path.is_stroked().ok()?;
    let fill = path.fill_mode().ok()? != PdfPathFillMode::None;
    let (width, stroke) = if stroked {
        let scale = vec2(matrix.a(), matrix.b()).length();
        let width = path.stroke_width().ok()?.value * scale;
        if !(0.1..=128.).contains(&width) {
            return None;
        }
        let color = writer::color(opaque(path.stroke_color().ok()?)?);
        (width, format!("{color} RG {width:.6} w "))
    } else {
        (0., String::new())
    };
    let (bounds, commands) = if count == 2 && stroked && !fill {
        let a = points[0];
        let b = points[1];
        if (b - a).length() < 0.5 {
            return None;
        }
        let rect = Rect::from_two_pos(a, b).expand(width * 0.5);
        (
            rect,
            format!("{stroke}{:.6} {:.6} m {:.6} {:.6} l S", a.x, a.y, b.x, b.y),
        )
    } else if count >= 4 && (fill || stroked) {
        // Regenerate just an axis-aligned rectangle. Do not emit the list of
        // source coordinates, even when a longer path looks rectangular.
        let rect = Rect::from_two_pos(points[0], points[2]);
        if !rect.is_positive()
            || (count == 5 && points[0] != points[4])
            || ![rect.min, rect.max, rect.left_bottom(), rect.right_top()]
                .iter()
                .all(|corner| points.contains(corner))
        {
            return None;
        }
        let (interior, op) = if fill {
            let color = writer::color(opaque(path.fill_color().ok()?)?);
            (format!("{color} rg "), if stroked { "B" } else { "f" })
        } else {
            (String::new(), "S")
        };
        (
            rect.expand(width * 0.5),
            format!(
                "{stroke}{interior}{:.6} {:.6} {:.6} {:.6} re {op}",
                rect.min.x,
                rect.min.y,
                rect.width(),
                rect.height()
            ),
        )
    } else {
        return None;
    };
    Some(Item {
        pixels: frame.area(bounds, 2.)?,
        paint: Paint::Drawing(commands),
    })
}

fn add(items: &mut Vec<Item>, item: Item) {
    if items.len() < MAX_ITEMS
        && !items
            .iter()
            .any(|other| other.pixels.intersects(item.pixels))
    {
        items.push(item);
    }
}

pub(super) fn visible(
    page: &PdfPage<'_>,
    size: Vec2,
    pixels: Vec2,
    blocked: &[Rect],
    job: &Job,
) -> Result<Vec<Item>> {
    let mut items = Vec::new();
    let frame = Frame::new(page, size, pixels, blocked)?;
    let text = page.text()?;
    if text.chars().len() <= 60_000 {
        let mut line: Option<Line> = None;
        for (index, glyph) in text.chars().iter().enumerate() {
            if index.is_multiple_of(128) {
                job.check()?;
            }
            if items.len() >= MAX_ITEMS {
                break;
            }
            if glyph.unicode_char() == Some(' ')
                && let Some(run) = &mut line
                && run.spaces < 16
            {
                run.spaces += 1;
                continue;
            }
            let next = letter(&frame, &glyph);
            if let (Some(line), Some(letter)) = (&mut line, &next)
                && line.append(letter, &frame)
            {
                continue;
            }
            if let Some(run) = line.take() {
                add(&mut items, run.finish());
            }
            line = next.map(Line::new);
        }
        if let Some(run) = line {
            add(&mut items, run.finish());
        }
    }
    for object in page.objects().iter().take(8192) {
        job.check()?;
        if items.len() >= MAX_ITEMS {
            break;
        }
        if let Some(path) = object.as_path_object()
            && let Some(item) = drawing(&frame, path)
        {
            add(&mut items, item);
        }
    }
    Ok(items)
}
