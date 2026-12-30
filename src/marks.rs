//! Transparent page artwork, separate from certificate signing. Decode once,
//! strip file metadata and crop the image before using it in the PDF or vault.
use anyhow::{Context, Result, ensure};
use eframe::egui::{ColorImage, Pos2, Rect, Vec2, pos2, vec2};
use image::{ImageEncoder, ImageFormat, ImageReader, Rgba, RgbaImage};
use std::{io::Cursor, path::Path, sync::Arc};
use zeroize::{Zeroize, Zeroizing};

pub mod local;
pub const PAD: Vec2 = Vec2::new(1200., 360.);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Symbol {
    Check,
    Cross,
    Circle,
    Dot,
    Dash,
}

impl Symbol {
    pub const ALL: [(Self, &'static str); 5] = [
        (Self::Check, "勾選"),
        (Self::Cross, "叉號"),
        (Self::Circle, "選圈"),
        (Self::Dot, "圓點"),
        (Self::Dash, "橫線"),
    ];

    pub fn art(self) -> Art {
        let mut image = RgbaImage::new(192, 192);
        let mut draw = |points: &[Pos2], radius| stroke(&mut image, points, radius);
        match self {
            Self::Check => draw(&[pos2(15., 97.), pos2(70., 156.), pos2(177., 36.)], 12.),
            Self::Cross => {
                draw(&[pos2(24., 24.), pos2(168., 168.)], 12.);
                draw(&[pos2(24., 168.), pos2(168., 24.)], 12.);
            }
            Self::Circle => {
                let points = (0..=96)
                    .map(|i| {
                        pos2(96., 96.) + Vec2::angled(std::f32::consts::TAU * i as f32 / 96.) * 86.
                    })
                    .collect::<Vec<_>>();
                draw(&points, 7.);
            }
            Self::Dot => draw(&[pos2(96., 96.)], 82.),
            Self::Dash => draw(&[pos2(14., 96.), pos2(178., 96.)], 9.),
        }
        Art(image)
    }

    pub fn width(self) -> f32 {
        match self {
            Self::Circle => 22.,
            Self::Dot => 9.,
            Self::Dash => 30.,
            Self::Check | Self::Cross => 17.,
        }
    }
}

fn stroke(image: &mut RgbaImage, points: &[Pos2], radius: f32) {
    // Sample round pen dabs along the path to avoid gaps on quick drags.
    let mut dab = |center: Pos2| {
        let mut rect = Rect::from_center_size(center, Vec2::splat(2. * radius + 2.));
        rect.min = rect.min.max(Pos2::ZERO);
        rect.max = rect
            .max
            .min(pos2(image.width() as f32, image.height() as f32));
        for y in rect.min.y as u32..rect.max.y as u32 {
            for x in rect.min.x as u32..rect.max.x as u32 {
                let d = center.distance(pos2(x as f32 + 0.5, y as f32 + 0.5));
                let a = ((radius + 0.5 - d) * 255.) as u8;
                let pixel = image.get_pixel_mut(x, y);
                if a > pixel[3] {
                    *pixel = Rgba([18, 32, 52, a]);
                }
            }
        }
    };
    if let Some(first) = points.first() {
        dab(*first);
    }
    for segment in points.windows(2) {
        let [a, b] = [segment[0], segment[1]];
        let n = (a.distance(b) / (radius * 0.4)).ceil() as usize;
        for i in 1..=n {
            dab(a.lerp(b, i as f32 / n as f32));
        }
    }
}

pub struct Art(RgbaImage);

impl Drop for Art {
    fn drop(&mut self) {
        self.0.as_mut().zeroize();
    }
}

impl Art {
    pub fn draw(lines: &[Vec<Pos2>]) -> Result<Self> {
        let mut image = RgbaImage::new(PAD.x as u32, PAD.y as u32);
        for points in lines {
            ensure!(
                points
                    .iter()
                    .all(|p| p.is_finite() && Rect::from_min_size(Pos2::ZERO, PAD).contains(*p)),
                "簽名範圍無效"
            );
            stroke(&mut image, points, 3.5);
        }
        Self::trim(image)
    }

    fn trim(image: RgbaImage) -> Result<Self> {
        let (mut x0, mut y0) = image.dimensions();
        let (mut x1, mut y1) = (0, 0);
        for (x, y, pixel) in image.enumerate_pixels() {
            if pixel[3] > 16 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
        ensure!(
            x0 < x1 && y0 < y1,
            "找不到筆跡，請使用白底或透明背景的深色簽名"
        );
        let out = image::imageops::crop_imm(&image, x0, y0, x1 - x0, y1 - y0).to_image();
        Ok(Self(out))
    }

    pub fn import(path: &Path) -> Result<Self> {
        let data = local::read_limited(path)?;
        let mut image = std::mem::take(&mut Self::decode(&data)?.0);
        // A white sheet scanned as JPEG should not cover the printed form.
        for pixel in image.pixels_mut() {
            let min = pixel[0].min(pixel[1]).min(pixel[2]);
            let mask = (248u8.saturating_sub(min)).saturating_mul(3);
            pixel[3] = ((pixel[3] as u16 * mask as u16) / 255) as u8;
            if pixel[3] == 0 {
                *pixel = Rgba([0; 4]);
            }
        }
        Self::trim(image)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
        ensure!(
            matches!(reader.format(), Some(ImageFormat::Png | ImageFormat::Jpeg)),
            "請使用 PNG 或 JPEG 圖片"
        );
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        limits.max_alloc = Some(64 * 1024 * 1024);
        reader.limits(limits);
        let mut image = reader
            .decode()
            .context("無法讀取簽名圖片，請使用 4096 像素以內的圖檔")?;
        if image.width() > 1400 || image.height() > 700 {
            image = image.thumbnail(1400, 700);
        }
        Ok(Self(image.into_rgba8()))
    }

    pub fn png(&self) -> Result<Zeroizing<Vec<u8>>> {
        let mut out = Zeroizing::new(Vec::new());
        image::codecs::png::PngEncoder::new(&mut *out).write_image(
            self.0.as_raw(),
            self.0.width(),
            self.0.height(),
            image::ExtendedColorType::Rgba8,
        )?;
        Ok(out)
    }

    pub fn preview(&self) -> ColorImage {
        ColorImage::from_rgba_unmultiplied(
            [self.0.width() as usize, self.0.height() as usize],
            self.0.as_raw(),
        )
    }

    pub fn image(&self) -> image::DynamicImage {
        image::DynamicImage::ImageRgba8(self.0.clone())
    }

    fn size(&self) -> Vec2 {
        vec2(self.0.width() as f32, self.0.height() as f32)
    }

    pub fn bounds(&self, page: Vec2, center: Pos2, width: f32) -> Rect {
        let pixels = self.size();
        let scale = (width / pixels.x).min((page / pixels).min_elem());
        let size = (pixels * scale / page).min(Vec2::splat(1.));
        let start = (center - size * 0.5).clamp(
            Pos2::ZERO,
            (Vec2::splat(1.) - size).max(Vec2::ZERO).to_pos2(),
        );
        Rect::from_min_size(start, size)
    }
}

pub struct Placement {
    pub bounds: Rect,
    pub art: Arc<Art>,
}

impl Placement {
    pub fn validate(&self, page: Vec2) -> Result<()> {
        let size = self.bounds.size() * page;
        let ratio = size / self.art.size();
        ensure!(
            self.bounds.is_finite()
                && self.bounds.is_positive()
                && Rect::from_min_size(Pos2::ZERO, Vec2::splat(1.)).contains_rect(self.bounds)
                && size.min_elem() >= 0.5
                && (ratio.x - ratio.y).abs() <= 0.005 * ratio.max_elem(),
            "標記太小或超出頁面範圍，請調整大小"
        );
        Ok(())
    }
}
