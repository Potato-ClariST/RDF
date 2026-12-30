use super::{Notes, model::Picture, package::Package};
use crate::placed_text::add_stream;
use anyhow::{Context, Result, ensure};
use image::{ImageFormat, ImageReader};
use lopdf::{Document, ObjectId, dictionary};
use std::{collections::HashMap, io::Cursor};

#[derive(Clone, Copy)]
pub(super) struct Image {
    pub index: usize,
    pub object: ObjectId,
    pub width: f32,
    pub height: f32,
}

#[derive(Default)]
pub(super) struct Images {
    entries: HashMap<(String, [u32; 4]), Image>,
    pixels: u64,
}

impl Images {
    pub fn get(
        &mut self,
        picture: &Picture,
        pkg: &Package,
        pdf: &mut Document,
        notes: &mut Notes,
    ) -> Result<Option<Image>> {
        let key = (picture.key.clone(), picture.crop);
        if let Some(entry) = self.entries.get(&key) {
            return Ok(Some(*entry));
        }
        let Some(bytes) = pkg.bytes(&picture.key) else {
            notes.insert("部分內嵌圖片遺失，已略過。");
            return Ok(None);
        };
        let read = || ImageReader::new(Cursor::new(bytes)).with_guessed_format();
        let mut reader = read()?;
        if !matches!(reader.format(), Some(ImageFormat::Png | ImageFormat::Jpeg)) {
            notes.insert("只匯入 PNG 或 JPEG 圖片，已略過其他圖片格式。");
            return Ok(None);
        }
        let (w, h) = read()?.into_dimensions()?;
        self.pixels += u64::from(w) * u64::from(h);
        ensure!(
            w > 0 && h > 0 && w <= 8192 && h <= 8192 && self.pixels <= 36_000_000,
            "圖片超過 8192 像素或合計超過 3600 萬像素"
        );
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(160 * 1024 * 1024);
        reader.limits(limits);
        pkg.job.check()?;
        let mut image = reader.decode().context("無法解碼 Office 圖片")?;
        if picture.crop != [0; 4] {
            let [l, t, r, b] = picture.crop;
            let edge = |value: u32, dimension: u32| (value * dimension + 50_000) / 100_000;
            let x = edge(l, w);
            let y = edge(t, h);
            let right = w - edge(r, w);
            let bottom = h - edge(b, h);
            ensure!(right > x && bottom > y, "圖片裁切範圍不正確");
            image = image.crop_imm(x, y, right - x, bottom - y);
        }
        let (w, h) = (image.width(), image.height());
        let mut dict = dictionary! {
            "Type"=>"XObject","Subtype"=>"Image","Width"=>i64::from(w),"Height"=>i64::from(h),
            "ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8,
        };
        pkg.job.check()?;
        let rgb = if image.color().has_alpha() {
            let rgba = image.into_rgba8();
            let mut rgb = Vec::with_capacity((w * h * 3) as usize);
            let mut alpha = Vec::with_capacity((w * h) as usize);
            for row in rgba.rows() {
                pkg.job.check()?;
                for pixel in row {
                    rgb.extend_from_slice(&pixel.0[..3]);
                    alpha.push(pixel.0[3]);
                }
            }
            if alpha.iter().any(|v| *v != 255) {
                let mut mask = dict.clone();
                mask.set("ColorSpace", "DeviceGray");
                dict.set("SMask", add_stream(pdf, mask, alpha)?);
            }
            rgb
        } else {
            image.into_rgb8().into_raw()
        };
        pkg.job.check()?;
        let result = Image {
            index: self.entries.len(),
            object: add_stream(pdf, dict, rgb)?,
            width: w as f32,
            height: h as f32,
        };
        self.entries.insert(key, result);
        Ok(Some(result))
    }
}
