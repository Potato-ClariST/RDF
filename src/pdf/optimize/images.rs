use super::*;
use image::{
    DynamicImage, GrayImage, ImageDecoder, RgbImage,
    codecs::jpeg::{JpegDecoder, JpegEncoder},
    imageops::FilterType,
};
use lopdf::{Dictionary, Stream};
use std::io::Cursor;

const MAX_PIXELS: u64 = 20_000_000;
const MAX_EDGE: u32 = 16384;
const MAX_ENCODED: usize = 64 * 1024 * 1024;

pub(super) struct Changed {
    pub page: i32,
    pub original: [u32; 2],
    pub reduced: [u32; 2],
}

#[derive(Clone, Copy)]
struct Format {
    width: u32,
    height: u32,
    gray: bool,
}

impl Format {
    fn parse(stream: &Stream) -> Option<Self> {
        let dict = &stream.dict;
        if stream.content.len() > MAX_ENCODED
            || dict.get(b"BitsPerComponent").ok()?.as_i64().ok()? != 8
            || [
                b"Decode".as_slice(),
                b"Alternates",
                b"F",
                b"OPI",
                b"Matte",
                b"OC",
            ]
            .iter()
            .any(|key| dict.has(key))
        {
            return None;
        }
        let gray = match dict.get(b"ColorSpace").ok()?.as_name().ok()? {
            b"DeviceGray" => true,
            b"DeviceRGB" => false,
            _ => return None,
        };
        let dimension = |key: &[u8]| {
            let n = u32::try_from(dict.get(key).ok()?.as_i64().ok()?).ok()?;
            (1..=MAX_EDGE).contains(&n).then_some(n)
        };
        let (width, height) = (dimension(b"Width")?, dimension(b"Height")?);
        (u64::from(width) * u64::from(height) <= MAX_PIXELS).then_some(Self {
            width,
            height,
            gray,
        })
    }

    fn target(self, inches: [f32; 2], dpi: u16) -> Option<Self> {
        let w = f64::from(self.width);
        let h = f64::from(self.height);
        // The more demanding axis controls both dimensions. Never stretch
        // the other one or resample low-resolution originals to more pixels.
        let [x, y] = inches.map(|n| f64::from(n) * f64::from(dpi));
        let scale = (x / w).max(y / h);
        if !scale.is_finite() || scale >= 0.95 || scale <= 0. || self.width.min(self.height) < 64 {
            return None;
        }
        let width = (w * scale).ceil() as u32;
        let height = (h * scale).ceil() as u32;
        (width.min(height) >= 16).then_some(Self {
            width,
            height,
            ..self
        })
    }

    fn decode(self, stream: &Stream) -> Option<DynamicImage> {
        let filters = if stream.dict.has(b"Filter") {
            stream.filters().ok()?
        } else {
            vec![]
        };
        let channels = if self.gray { 1usize } else { 3 };
        let expected = self.width as usize * self.height as usize * channels;
        let params = stream.dict.get(b"DecodeParms").ok();
        if filters.last() == Some(&b"DCTDecode".as_slice()) {
            if params.is_some() {
                return None;
            }
            let decoded;
            let data = match filters.as_slice() {
                [b"DCTDecode"] => &stream.content,
                [b"ASCII85Decode", b"DCTDecode"] => {
                    let mut dict = Dictionary::new();
                    dict.set("Filter", "ASCII85Decode");
                    decoded = Stream::new(dict, stream.content.clone())
                        .decompressed_content_with_limit(MAX_ENCODED)
                        .ok()?;
                    &decoded
                }
                _ => return None,
            };
            return self.jpeg(data);
        }
        if !matches!(
            filters.as_slice(),
            [] | [b"FlateDecode"] | [b"ASCII85Decode", b"FlateDecode"]
        ) {
            return None;
        }
        if let Some(params) = params {
            let params = params.as_dict().ok()?;
            let value = |key: &[u8], default: i64| {
                params.get(key).map_or(Some(default), |o| o.as_i64().ok())
            };
            let predictor = value(b"Predictor", 1)?;
            if filters.len() != 1
                || !matches!(predictor, 1 | 2 | 10..=15)
                || predictor != 1
                    && (value(b"Columns", 1)? != self.width as i64
                        || value(b"Colors", 1)? != channels as i64
                        || value(b"BitsPerComponent", 8)? != 8)
            {
                return None;
            }
        }
        let data = stream.decompressed_content_with_limit(MAX_ENCODED).ok()?;
        if data.len() != expected {
            return None;
        }
        if self.gray {
            Some(DynamicImage::ImageLuma8(GrayImage::from_raw(
                self.width,
                self.height,
                data,
            )?))
        } else {
            Some(DynamicImage::ImageRgb8(RgbImage::from_raw(
                self.width,
                self.height,
                data,
            )?))
        }
    }

    fn jpeg(self, data: &[u8]) -> Option<DynamicImage> {
        // Do not silently discard image-level profiles, EXIF, XMP, Adobe
        // colour transforms or comments when encoding a fresh JPEG.
        if data
            .windows(2)
            .any(|w| matches!(w, [0xff, 0xe1..=0xef | 0xfe]))
        {
            return None;
        }
        let decoder = JpegDecoder::new(Cursor::new(data)).ok()?;
        if decoder.dimensions() != (self.width, self.height)
            || decoder.color_type()
                != if self.gray {
                    image::ColorType::L8
                } else {
                    image::ColorType::Rgb8
                }
        {
            return None;
        }
        DynamicImage::from_decoder(decoder).ok()
    }
}

pub(super) fn shrink(
    stream: &mut Stream,
    item: &placements::Placement,
    options: Options,
    skipped: &mut Skipped,
    job: &Job,
) -> Result<Option<Changed>> {
    let Some(format) = Format::parse(stream) else {
        skipped.unsupported += 1;
        return Ok(None);
    };
    let Some(target) = format.target(item.inches, options.dpi) else {
        skipped.small += 1;
        return Ok(None);
    };
    let Some(original) = format.decode(stream) else {
        skipped.unsupported += 1;
        return Ok(None);
    };
    job.check()?;
    let reduced = original.resize_exact(target.width, target.height, FilterType::Triangle);
    job.check()?;
    let mut jpeg = Vec::new();
    // DynamicImage's GenericImageView exposes RGBA even for an L8 source.
    // Pass its native sample layout so a DeviceGray PDF stays single-channel.
    JpegEncoder::new_with_quality(&mut jpeg, options.quality).encode(
        reduced.as_bytes(),
        target.width,
        target.height,
        reduced.color().into(),
    )?;
    drop(reduced);
    job.check()?;
    if jpeg.len() + 64 >= stream.content.len() {
        skipped.larger += 1;
        return Ok(None);
    }
    stream.dict.set("Width", i64::from(target.width));
    stream.dict.set("Height", i64::from(target.height));
    stream.dict.set("Filter", "DCTDecode");
    stream.dict.remove(b"DecodeParms");
    stream.dict.remove(b"DL");
    stream.set_content(jpeg);
    Ok(Some(Changed {
        page: item.page,
        original: [format.width, format.height],
        reduced: [target.width, target.height],
    }))
}
