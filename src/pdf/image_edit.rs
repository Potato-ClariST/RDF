//! Edit one occurrence of one image. A draft carries frozen decoded pixels,
//! never a mutable path. A new resource replaces only one draw instruction.
mod rewrite;
use super::*;
use crate::page_objects::{Item, Kind};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, RgbaImage};
use std::sync::Weak;

#[cfg(test)]
pub(super) mod verification;

pub(crate) const FULL: Rect = Rect {
    min: Pos2::ZERO,
    max: Pos2::new(1., 1.),
};
const MAX_EDGE: u32 = 8192;
const MAX_PIXELS: u32 = 16 * 1024 * 1024;
const MAX_IMPORT: u64 = 64 * 1024 * 1024;

pub(crate) struct Draft {
    owner: Weak<()>,
    revision: u64,
    pub(crate) page: i32,
    pub(crate) item: Item,
    pub(crate) replacing: bool,
    pub(crate) frame_size: Vec2,
    pixels: RgbaImage,
}

fn check_size(width: u32, height: u32) -> Result<()> {
    ensure!(
        width > 0 && height > 0 && width.max(height) <= MAX_EDGE && width * height <= MAX_PIXELS,
        "圖片長邊上限為 8192 像素，總像素上限約 1677 萬"
    );
    Ok(())
}

fn read_picture(path: &Path) -> Result<RgbaImage> {
    let file = std::fs::File::open(path).context("無法開啟替換圖片")?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && (1..=MAX_IMPORT).contains(&metadata.len()),
        "請選擇 64 MiB 以內的圖片"
    );
    let mut reader = ImageReader::new(std::io::BufReader::new(file)).with_guessed_format()?;
    ensure!(
        matches!(reader.format(), Some(ImageFormat::Png | ImageFormat::Jpeg)),
        "請選擇 PNG 或 JPEG 圖片"
    );
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_EDGE);
    limits.max_image_height = Some(MAX_EDGE);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().context("無法讀取替換圖片")?;
    let (w, h) = decoder.dimensions();
    check_size(w, h)?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image.into_rgba8())
}

fn orientation(m: PdfMatrix) -> Result<bool> {
    // The editing rectangle must correspond to pixel axes. A slanted or
    // sheared image cannot be replaced by an axis-aligned image losslessly.
    let negligible = |cross: f32, axis: f32| {
        axis.is_finite() && axis.abs() > 0.00001 && cross.abs() <= axis.abs() * 0.00001
    };
    if negligible(m.b(), m.a()) && negligible(m.c(), m.d()) {
        return Ok(false);
    }
    ensure!(
        negligible(m.a(), m.b()) && negligible(m.d(), m.c()),
        "斜放或變形的圖片暫不能替換或裁切"
    );
    Ok(true)
}

fn original(
    pdf: &PdfDocument<'_>,
    page: &PdfPage<'_>,
    item: Item,
    matrix: PdfMatrix,
    turned: bool,
) -> Result<RgbaImage> {
    let mut object = page.objects().get(item.index)?;
    let source = object.as_image_object().context("請重新選取圖片")?;
    let (w, h) = (source.width()?, source.height()?);
    check_size(u32::try_from(w)?, u32::try_from(h)?)?;
    // Decode the image alone at its native pixel grid in a disposable copy.
    // Unlike a raw bitmap, the rendered image includes the transparency mask.
    // Other page objects and annotations never become part of the crop.
    object.reset_matrix(PdfMatrix::new(w as f32, 0., 0., h as f32, 0., 0.))?;
    let mut decoded = object
        .as_image_object()
        .context("請重新選取圖片")?
        .get_processed_image_with_size(pdf, w, h)
        .context("無法取得含透明度的原圖")?;
    ensure!(
        (decoded.width(), decoded.height()) == (w as u32, h as u32),
        "無法驗證圖片的像素尺寸"
    );
    // Image rows are top-down, PDF y coordinates bottom-up. Convert the
    // orthogonal/mirrored object matrix before applying the page rotation.
    let (flip_x, flip_y) = if turned {
        decoded = decoded.rotate90();
        (matrix.c() < 0., matrix.b() > 0.)
    } else {
        (matrix.a() < 0., matrix.d() < 0.)
    };
    if flip_x {
        decoded = decoded.fliph();
    }
    if flip_y {
        decoded = decoded.flipv();
    }
    use PdfPageRenderRotation::*;
    let rotated = match page.rotation()? {
        None => decoded,
        Degrees90 => decoded.rotate90(),
        Degrees180 => decoded.rotate180(),
        Degrees270 => decoded.rotate270(),
    };
    Ok(rotated.into_rgba8())
}

fn preview(image: &RgbaImage) -> ColorImage {
    const EDGE: u32 = 1200;
    let small;
    let image = if image.width().max(image.height()) > EDGE {
        let scale = EDGE as f32 / image.width().max(image.height()) as f32;
        let size = |edge: u32| ((edge as f32 * scale).round() as u32).max(1);
        small = image::imageops::thumbnail(image, size(image.width()), size(image.height()));
        &small
    } else {
        image
    };
    ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image)
}

impl Draft {
    #[cfg(test)]
    pub(crate) fn synthetic(item: Item, replacing: bool) -> Box<Self> {
        Box::new(Self {
            owner: Weak::new(),
            revision: 0,
            page: 0,
            item,
            replacing,
            frame_size: vec2(120., 80.),
            pixels: RgbaImage::new(120, 80),
        })
    }

    pub(crate) fn dimensions(&self) -> Vec2 {
        vec2(self.pixels.width() as f32, self.pixels.height() as f32)
    }

    pub(crate) fn snapped(&self, crop: Rect) -> Option<Rect> {
        if !crop.is_finite() || !crop.is_positive() || !FULL.contains_rect(crop) {
            return None;
        }
        let size = self.dimensions();
        let edge = |point: Pos2| ((point.to_vec2() * size).round() / size).to_pos2();
        let rect = Rect::from_min_max(edge(crop.min), edge(crop.max));
        rect.is_positive().then_some(rect)
    }

    fn prepare(self, crop: Rect) -> Result<(Rect, DynamicImage)> {
        let crop = self.snapped(crop).context("請在圖片內框選保留範圍")?;
        let size = self.dimensions();
        let (target, image) = if self.replacing {
            ensure!(crop == FULL, "替換圖片的範圍無效");
            let fit = size * (self.frame_size / size).min_elem();
            let target = Rect::from_center_size(FULL.center(), fit / self.frame_size);
            (target, self.pixels)
        } else {
            ensure!(crop != FULL, "請先框選保留的部分");
            let origin = (crop.min.to_vec2() * size).round();
            let extent = (crop.size() * size).round();
            let pixels = image::imageops::crop_imm(
                &self.pixels,
                origin.x as u32,
                origin.y as u32,
                extent.x as u32,
                extent.y as u32,
            )
            .to_image();
            (crop, pixels)
        };
        ensure!(image.pixels().any(|p| p[3] != 0), "這個範圍只有透明像素");
        Ok((target, DynamicImage::ImageRgba8(image)))
    }
}

/// Keep original image edges in PDF points. Round-tripping the old bounds
/// through the viewer pixel grid can move a colour boundary by a pixel.
fn target_rect(bounds: PdfRect, rotation: PdfPageRenderRotation, area: Rect) -> PdfRect {
    let unrotate = |p: Pos2| match rotation {
        PdfPageRenderRotation::None => p,
        PdfPageRenderRotation::Degrees90 => pos2(p.y, 1. - p.x),
        PdfPageRenderRotation::Degrees180 => pos2(1. - p.x, 1. - p.y),
        PdfPageRenderRotation::Degrees270 => pos2(1. - p.y, p.x),
    };
    let rect = Rect::from_two_pos(unrotate(area.min), unrotate(area.max));
    PdfRect::new(
        bounds.bottom() + bounds.height() * (1. - rect.bottom()),
        bounds.left() + bounds.width() * rect.left(),
        bounds.bottom() + bounds.height() * (1. - rect.top()),
        bounds.left() + bounds.width() * rect.right(),
    )
}

impl<'a> Document<'a> {
    /// Only probe a selected picture, never pay for reopening each image on
    /// every page while reading. Preview and commit still guard their own copy.
    pub(super) fn inspect_picture(&self, engine: &Pdfium, index: i32, item: Item) -> Result<()> {
        ensure!(self.access.edit, "此文件僅供閱讀");
        let page = self.pdf.pages().get(index)?;
        let source = self.snapshot()?;
        self.check_picture(engine, index, &source.bytes, &page, item)?;
        Ok(())
    }

    fn check_picture(
        &self,
        engine: &Pdfium,
        index: i32,
        data: &[u8],
        page: &PdfPage<'_>,
        item: Item,
    ) -> Result<(PdfMatrix, bool)> {
        ensure!(item.kind == Kind::Image, "請先選取圖片");
        item.check(page, || false)?;
        ensure!(
            pdfium_edit::visual_marks::unmarked(
                engine,
                data,
                index,
                page.objects().len(),
                item.index
            ),
            "簽名、填表符號或帶有標記的圖片不能替換或裁切。"
        );
        let matrix = page.objects().get(item.index)?.matrix()?;
        Ok((matrix, orientation(matrix)?))
    }

    pub(super) fn prepare_picture(
        &self,
        engine: &Pdfium,
        index: i32,
        item: Item,
        path: Option<PathBuf>,
    ) -> Result<Event> {
        let before = self.snapshot()?;
        let pdf = before.bytes.open(engine, None)?;
        let mut page = pdf.pages().get(index)?;
        page.set_content_regeneration_strategy(PdfPageContentRegenerationStrategy::Manual);
        let (matrix, turned) = self.check_picture(engine, index, &before.bytes, &page, item)?;
        let bounds = page.objects().get(item.index)?.bounds()?.to_rect();
        let (w, h) = (bounds.width().value, bounds.height().value);
        let frame_size = match page.rotation()? {
            PdfPageRenderRotation::Degrees90 | PdfPageRenderRotation::Degrees270 => vec2(h, w),
            _ => vec2(w, h),
        };
        ensure!(
            frame_size.is_finite() && frame_size.min_elem() > 0.,
            "圖片位置無效"
        );
        let pixels = match &path {
            Some(path) => read_picture(path)?,
            None => original(&pdf, &page, item, matrix, turned)?,
        };
        ensure!(pixels.pixels().any(|p| p[3] != 0), "這張圖片只有透明像素");
        let output = preview(&pixels);
        let draft = Draft {
            owner: Arc::downgrade(&self.picture_owner),
            revision: self.revision,
            page: index,
            item,
            replacing: path.is_some(),
            frame_size,
            pixels,
        };
        Ok(Event::PicturePreview(Box::new(draft), output))
    }

    pub(super) fn modify_picture(
        &mut self,
        engine: &'a Pdfium,
        index: i32,
        draft: Draft,
        crop: Rect,
    ) -> Result<()> {
        ensure!(
            draft.page == index
                && draft.revision == self.revision
                && draft.owner.ptr_eq(&Arc::downgrade(&self.picture_owner)),
            "文件已變更，請重新選取圖片"
        );
        let before = self.snapshot()?;
        let item = draft.item;
        let (relative, image) = draft.prepare(crop)?;
        let project = |p: Pos2| item.bounds.min + p.to_vec2() * item.bounds.size();
        let target = Rect::from_min_max(project(relative.min), project(relative.max));
        let (data, expected) = {
            let pdf = before.bytes.open(engine, None)?;
            let page = pdf.pages().get(index)?;
            item.check(&page, || false)?;
            let bounds = page.objects().get(item.index)?.bounds()?.to_rect();
            let rect = target_rect(bounds, page.rotation()?, relative);
            let oriented = orient_picture(page.rotation()?, image);
            ensure!(
                rect.width().value > 0.01 && rect.height().value > 0.01,
                "圖片範圍太小"
            );
            let expected = (oriented.width(), oriented.height());
            (
                rewrite::apply(
                    &before.bytes,
                    index,
                    &page,
                    item,
                    rect,
                    oriented.into_rgba8(),
                )?,
                expected,
            )
        };
        ensure!(data.len() <= HISTORY_BYTES, "編輯結果超過 128 MiB");
        let bytes = Source::new(data);
        let reopened = bytes.open(engine, None)?;
        ensure!(
            reopened.pages().len() == self.pdf.pages().len(),
            "文件頁數不符"
        );
        {
            let old = self.pdf.pages().get(index)?;
            let page = reopened.pages().get(index)?;
            let check = page_objects::Edit {
                item,
                change: page_objects::Change::Transform(target),
            };
            check.verify(&old, &page)?;
            let object = page.objects().get(item.index)?;
            let picture = object.as_image_object().context("無法確認替換圖片")?;
            ensure!(
                (picture.width()? as u32, picture.height()? as u32) == expected
                    && page.annotations().len() == old.annotations().len(),
                "圖片尺寸或註解數目不符"
            );
        }
        self.commit(reopened, bytes, before);
        Ok(())
    }
}
