//! Extract visible objects only. Keep displayed pixels for pages whose text
//! would change meaning if we removed a clip, overlay or complex transform.
use super::*;
use image::{ImageEncoder, RgbaImage, imageops};

#[derive(Default)]
pub(super) struct Budget {
    glyphs: usize,
    objects: usize,
    bytes: usize,
    images: usize,
}

const LIMIT: &str = "超出 Office 匯出容量，請分批選擇較少頁面";
const UNIT: Rect = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));

struct Run {
    bounds: Rect,
    text: Text,
}

#[derive(Default)]
struct Objects {
    runs: Vec<Run>,
    pictures: Vec<Rect>,
    drawings: bool,
    unsafe_overlap: bool,
}

fn displayed_size(page: &PdfPage<'_>) -> Result<Vec2> {
    let size = vec2(page.width().value, page.height().value);
    ensure!(
        size.is_finite() && size.min_elem() >= 1. && size.max_elem() <= 14400.,
        "不支援此頁面尺寸"
    );
    Ok(size)
}

fn upright_size(size: Vec2, rotation: i32) -> Vec2 {
    if rotation == 90 || rotation == 270 {
        vec2(size.y, size.x)
    } else {
        size
    }
}

// Input is normalized viewport coordinates *after* PDFium's crop/rotation.
fn points(rect: Rect, size: Vec2, rotation: i32) -> Rect {
    let map = |p: Pos2| {
        let v = match rotation {
            90 => vec2(p.y, 1. - p.x),
            180 => vec2(1. - p.x, 1. - p.y),
            270 => vec2(1. - p.y, p.x),
            _ => p.to_vec2(),
        };
        (size * v).to_pos2()
    };
    Rect::from_two_pos(map(rect.min), map(rect.max))
}

fn readable(value: &str) -> bool {
    value.chars().all(|c| {
        matches!(c, '\t' | '\n' | '\r')
            || (c >= ' ' && !matches!(c, '\u{fffe}' | '\u{ffff}' | '\u{fffd}'))
    })
}

fn collect(
    page: &PdfPage<'_>,
    size: Vec2,
    rotation: i32,
    budget: &mut Budget,
    job: &Job,
) -> Result<Objects> {
    let layer = page.text()?;
    let mut result = Objects::default();
    for (index, obj) in page.objects().iter().enumerate() {
        job.check()?;
        // Complex drawings can contain thousands of individually positioned
        // glyphs. Bound per-page attempts and avoid expensive quadratic scans.
        if index >= 6000 {
            result.unsafe_overlap = true;
            break;
        }
        budget.objects += 1;
        ensure!(budget.objects <= MAX_ITEMS, "{LIMIT}");
        if !obj.is_active()? {
            continue;
        }
        let Ok(raw) = obj.bounds() else {
            result.unsafe_overlap = true;
            break;
        };
        let bounds = viewport_bounds(page, raw.to_rect())?;
        let visible = bounds.intersect(UNIT);
        if !visible.is_positive() {
            continue;
        }
        let area = points(visible, size, rotation);
        if let Some(text) = obj.as_text_object() {
            if text.render_mode() == PdfPageTextRenderMode::Invisible {
                continue;
            }
            let color = text.fill_color()?;
            if color.alpha() == 0 {
                continue;
            }
            let matrix = text.matrix()?;
            let font_size = text.unscaled_font_size().value * matrix.c().hypot(matrix.d());
            if text.render_mode() != PdfPageTextRenderMode::FilledUnstroked
                || !UNIT.contains_rect(bounds)
                || obj.get_clip_path().is_some_and(|path| !path.is_empty())
                || !(1.0..=400.).contains(&font_size)
                || matrix.a() <= 0.
                || matrix.d() <= 0.
                || matrix.b().abs() > matrix.a() * 0.01
                || matrix.c().abs() > matrix.d() * 0.01
                || color.alpha() != 255
                // A dark backdrop would disappear in the generated Office
                // document. Keep light-on-dark text as it actually appears.
                || color.red().min(color.green()).min(color.blue()) > 205
                || result.pictures.iter().any(|r| r.intersects(visible))
            {
                result.unsafe_overlap = true;
                break;
            }
            let raw = layer.for_object(text);
            if raw.is_empty() || !readable(&raw) {
                result.unsafe_overlap = true;
                break;
            }
            let value = raw.trim().replace("\r\n", "\n").replace('\r', "\n");
            if value.is_empty() {
                continue;
            }
            let len = value.encode_utf16().count();
            if value.lines().count() > 128 {
                result.unsafe_overlap = true;
                break;
            }
            budget.glyphs += len;
            ensure!(budget.glyphs <= MAX_GLYPHS && len <= MAX_CELL, "{LIMIT}");
            let rgb = [color.red(), color.green(), color.blue()];
            let bold = text.font().name().to_ascii_lowercase().contains("bold");
            result.runs.push(Run {
                bounds: area,
                text: Text {
                    value,
                    style: Style {
                        size: font_size,
                        rgb,
                        bold,
                    },
                },
            });
        } else if obj.as_image_object().is_some() {
            if result.runs.iter().any(|run| run.bounds.intersects(area))
                || result
                    .pictures
                    .iter()
                    .any(|r| r.intersect(visible).is_positive())
            {
                result.unsafe_overlap = true;
                break;
            }
            result.pictures.push(visible);
            if result.pictures.len() > MAX_IMAGES {
                result.unsafe_overlap = true;
                break;
            }
        } else if let Some(path) = obj.as_path_object() {
            result.drawings = true;
            if (path.fill_mode()? != PdfPathFillMode::None || path.stroke_width()?.value > 2.)
                && result
                    .runs
                    .iter()
                    .any(|run| run.bounds.intersect(area).is_positive())
            {
                result.unsafe_overlap = true;
                break;
            }
        } else {
            // Nested forms and shading may contain arbitrary drawing order.
            result.unsafe_overlap = true;
            break;
        }
    }
    Ok(result)
}

fn raster(page: &PdfPage<'_>, size: Vec2) -> Result<RgbaImage> {
    let width = (size.x * 2.0_f32.min(2100. / size.max_elem()))
        .round()
        .max(1.) as i32;
    let image = render_page(page, width)?;
    RgbaImage::from_raw(
        image.width() as u32,
        image.height() as u32,
        image.as_raw().to_vec(),
    )
    .context("無法讀取預覽影像")
}

fn picture(
    image: &RgbaImage,
    visible: Rect,
    rotation: i32,
    budget: &mut Budget,
) -> Result<Picture> {
    budget.images += 1;
    ensure!(budget.images <= MAX_IMAGES, "{LIMIT}");
    let (w, h) = image.dimensions();
    let x = (visible.min.x * w as f32).floor() as u32;
    let y = (visible.min.y * h as f32).floor() as u32;
    let right = ((visible.max.x * w as f32).ceil() as u32).min(w);
    let bottom = ((visible.max.y * h as f32).ceil() as u32).min(h);
    ensure!(right > x && bottom > y, "無法分離圖片");
    let crop = imageops::crop_imm(image, x, y, right - x, bottom - y);
    let pixels = match rotation {
        90 => imageops::rotate270(&*crop),
        180 => imageops::rotate180(&*crop),
        270 => imageops::rotate90(&*crop),
        _ => crop.to_image(),
    };
    let (w, h) = pixels.dimensions();
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        &pixels,
        w,
        h,
        image::ExtendedColorType::Rgba8,
    )?;
    budget.bytes += png.len();
    ensure!(budget.bytes <= MAX_BYTES, "{LIMIT}");
    let ratio = (200. / w.max(h) as f32).min(1.);
    let w = (ratio * w as f32).round().max(1.) as u32;
    let h = (ratio * h as f32).round().max(1.) as u32;
    let thumb = imageops::thumbnail(&pixels, w, h);
    Ok(Picture {
        png,
        thumbnail: ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &thumb),
    })
}

pub(super) fn extract(
    pdf: &PdfDocument<'_>,
    source: i32,
    budget: &mut Budget,
    job: &Job,
) -> Result<Page> {
    let page = pdf.pages().get(source)?;
    let displayed = displayed_size(&page)?;
    let rotation = page.rotation()?.as_degrees() as i32;
    let size = upright_size(displayed, rotation);
    let objects = collect(&page, size, rotation, budget, job)?;
    let annotated = !page.annotations().is_empty();
    let mut result = Page {
        source,
        size: displayed,
        blocks: vec![],
        kind: Kind::Empty,
        upright: false,
        simplified: false,
        annotated,
    };
    if objects.unsafe_overlap || annotated || objects.runs.is_empty() {
        result.kind = if objects.unsafe_overlap || annotated || objects.drawings {
            Kind::Flattened
        } else if !objects.pictures.is_empty() {
            Kind::Scan
        } else {
            return Ok(result);
        };
        job.check()?;
        let image = raster(&page, displayed)?;
        job.check()?;
        result.blocks.push(Block {
            bounds: Rect::from_min_size(Pos2::ZERO, displayed),
            content: Content::Picture(picture(&image, UNIT, 0, budget)?),
        });
        return Ok(result);
    }
    result.size = size;
    result.upright = rotation != 0;
    result.simplified = objects.drawings;
    result.kind = Kind::Editable;
    result.blocks = group(objects.runs)?;
    if !objects.pictures.is_empty() {
        job.check()?;
        let image = raster(&page, displayed)?;
        for bounds in objects.pictures {
            job.check()?;
            result.blocks.push(Block {
                bounds: points(bounds, size, rotation),
                content: Content::Picture(picture(&image, bounds, rotation, budget)?),
            });
        }
        result.blocks.sort_by(|a, b| {
            a.bounds
                .top()
                .total_cmp(&b.bounds.top())
                .then(a.bounds.left().total_cmp(&b.bounds.left()))
        });
    }
    Ok(result)
}

fn same_row(first: &Run, next: &Run) -> bool {
    (first.bounds.center().y - next.bounds.center().y).abs()
        <= 0.45 * first.bounds.height().max(next.bounds.height())
}

fn merge_words(mut row: Vec<Run>) -> Result<Vec<Run>> {
    row.sort_by(|a, b| a.bounds.left().total_cmp(&b.bounds.left()));
    let mut cells = Vec::<Run>::new();
    for run in row {
        if let Some(last) = cells.last_mut() {
            let gap = run.bounds.left() - last.bounds.right();
            let size = last.text.style.size.max(run.text.style.size);
            if gap <= (size * 1.1).max(10.) {
                if gap > size * 0.17 {
                    last.text.value.push(' ');
                }
                last.text.value.push_str(&run.text.value);
                last.bounds = last.bounds.union(run.bounds);
                continue;
            }
        }
        cells.push(run);
    }
    ensure!(
        cells
            .iter()
            .all(|c| c.text.value.encode_utf16().count() <= MAX_CELL),
        "{LIMIT}"
    );
    Ok(cells)
}

fn aligned(row: &[Run], other: &[Run]) -> bool {
    let end = row[0].bounds.bottom();
    let gap = other[0].bounds.top() - end;
    gap <= (row[0].text.style.size * 2.5).max(24.)
        && row.len() == other.len()
        && row.iter().zip(other).all(|(a, b)| {
            (a.bounds.left() - b.bounds.left()).abs() <= 6.
                || (a.bounds.right() - b.bounds.right()).abs() <= 6.
        })
}

fn table(rows: Vec<Vec<Run>>) -> Block {
    let columns = rows[0].len();
    let mut left = vec![f32::INFINITY; columns];
    let mut bounds = Rect::NOTHING;
    for row in &rows {
        for (i, run) in row.iter().enumerate() {
            left[i] = left[i].min(run.bounds.left());
            bounds = bounds.union(run.bounds);
        }
    }
    left.push(bounds.right() + 8.);
    let widths = left
        .windows(2)
        .map(|w| (w[1] - w[0]).max(8.))
        .collect::<Vec<_>>();
    bounds.set_width(widths.iter().sum());
    let rows = rows
        .into_iter()
        .map(|row| row.into_iter().map(|item| item.text).collect())
        .collect();
    Block {
        bounds,
        content: Content::Table(Table { widths, rows }),
    }
}

fn adjacent(a: &Run, b: &Run) -> bool {
    let gap = b.bounds.top() - a.bounds.bottom();
    let size = a.text.style.size;
    (a.bounds.left() - b.bounds.left()).abs() <= 2.
        && (a.text.style.size - b.text.style.size).abs() <= 0.25
        && a.text.style.rgb == b.text.style.rgb
        && a.text.style.bold == b.text.style.bold
        && gap >= -size * 0.15
        && gap <= size * 0.9
}

fn group(mut runs: Vec<Run>) -> Result<Vec<Block>> {
    runs.sort_by(|a, b| a.bounds.center().y.total_cmp(&b.bounds.center().y));
    let mut rows = Vec::<Vec<Run>>::new();
    let mut items = runs.into_iter().peekable();
    while let Some(run) = items.next() {
        let mut line = vec![run];
        while let Some(next) = items.next_if(|n| same_row(&line[0], n)) {
            line.push(next);
        }
        rows.push(merge_words(line)?);
    }
    let mut blocks = Vec::new();
    let mut rows = rows.into_iter().peekable();
    while let Some(row) = rows.next() {
        // Word limits tables to 63 columns. Disconnected text stays editable.
        if (2..=63).contains(&row.len()) && rows.peek().is_some_and(|other| aligned(&row, other)) {
            let mut set = vec![row];
            while let Some(next) = rows.next_if(|other| aligned(set.last().unwrap(), other)) {
                set.push(next);
            }
            blocks.push(table(set));
        } else if row.len() == 1 {
            // Consecutive, aligned lines of a paragraph stay in a single
            // editable object in all three applications.
            let mut paragraph = row.into_iter().next().unwrap();
            let mut len = paragraph.text.value.encode_utf16().count();
            let mut lines = paragraph.text.value.lines().count();
            while let Some(next) = rows.next_if(|other| {
                other.len() == 1
                    && adjacent(&paragraph, &other[0])
                    && len + 1 + other[0].text.value.encode_utf16().count() <= MAX_CELL
                    && lines + other[0].text.value.lines().count() <= 128
            }) {
                let line = &next[0];
                len += 1 + line.text.value.encode_utf16().count();
                lines += line.text.value.lines().count();
                paragraph.text.value.push('\n');
                paragraph.text.value.push_str(&line.text.value);
                paragraph.bounds = paragraph.bounds.union(line.bounds);
            }
            blocks.push(Block {
                bounds: paragraph.bounds,
                content: Content::Paragraph(paragraph.text),
            });
        } else {
            for run in row {
                blocks.push(Block {
                    bounds: run.bounds,
                    content: Content::Paragraph(run.text),
                });
            }
        }
    }
    Ok(blocks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(x: f32, y: f32, value: &str) -> Run {
        Run {
            bounds: Rect::from_min_size(pos2(x, y), vec2(28., 10.)),
            text: Text {
                value: value.into(),
                style: Style {
                    size: 12.,
                    rgb: [27, 49, 58],
                    bold: false,
                },
            },
        }
    }

    #[test]
    fn preserve_line_breaks_and_order_without_joining_separate_sections() {
        let blocks = group(vec![
            run(12., 46., "第三段"),
            run(12., 8., "第一行"),
            run(12., 23., "下一行"),
            run(43., 8., "文字"),
        ])
        .unwrap();
        assert_eq!(blocks.len(), 2);
        let Content::Paragraph(first) = &blocks[0].content else {
            panic!()
        };
        assert_eq!(first.value, "第一行 文字\n下一行");
        assert!(blocks[0].bounds.bottom() < blocks[1].bounds.top());
    }

    #[test]
    fn rotated_viewports_normalize_to_the_same_upright_location() {
        let size = vec2(560., 720.);
        for (angle, x, y, w, h) in [
            (0, 0.1, 0.2, 0.2, 0.3),
            (90, 0.5, 0.1, 0.3, 0.2),
            (180, 0.7, 0.5, 0.2, 0.3),
            (270, 0.2, 0.7, 0.3, 0.2),
        ] {
            let area = points(Rect::from_min_size(pos2(x, y), vec2(w, h)), size, angle);
            assert!(area.min.distance(pos2(56., 144.)) < 0.01);
            assert!(area.max.distance(pos2(168., 360.)) < 0.01);
        }
    }
}
