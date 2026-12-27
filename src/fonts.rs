//! Retain epaint's complete fallback set and priority order offline.
//! The build embeds the original fonts losslessly compressed.
use eframe::egui::{FontData, FontDefinitions, FontFamily, FontTweak};
use flate2::read::DeflateDecoder;
use std::io::Read;

fn bundled() -> FontDefinitions {
    let mut fonts = FontDefinitions::empty();
    for (name, scale, bytes) in [
        (
            "Hack",
            1.0,
            &include_bytes!(concat!(env!("OUT_DIR"), "/hack"))[..],
        ),
        (
            "Ubuntu-Light",
            1.0,
            include_bytes!(concat!(env!("OUT_DIR"), "/ubuntu")),
        ),
        (
            "NotoEmoji-Regular",
            0.81,
            include_bytes!(concat!(env!("OUT_DIR"), "/noto-emoji")),
        ),
        (
            "emoji-icon-font",
            0.90,
            include_bytes!(concat!(env!("OUT_DIR"), "/icons")),
        ),
    ] {
        let mut data = Vec::new();
        DeflateDecoder::new(bytes)
            .read_to_end(&mut data)
            .expect("a built-in font could not be decoded");
        let font = FontData::from_owned(data).tweak(FontTweak {
            scale,
            ..Default::default()
        });
        fonts.font_data.insert(name.into(), font.into());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push(name.into());
        if name != "Hack" {
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .push(name.into());
        }
    }
    fonts
}

pub fn load() -> FontDefinitions {
    let mut fonts = bundled();
    for (name, path) in [
        ("segoe", "C:/Windows/Fonts/segoeui.ttf"),
        ("cjk", "C:/Windows/Fonts/msjh.ttc"),
        (
            "noto",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        ),
    ] {
        if let Ok(font) = std::fs::read(path) {
            fonts
                .font_data
                .insert(name.into(), FontData::from_owned(font).into());
            let family = fonts.families.entry(FontFamily::Proportional).or_default();
            if name == "segoe" {
                family.insert(0, name.into());
            } else {
                family.push(name.into());
            }
        }
    }
    fonts
}

#[test]
fn compressed_fonts_match_egui_defaults() {
    // The test dependency enables eframe/default_fonts for a byte-for-byte
    // check of font data, glyph tweaks and fallback ordering on upgrades.
    let got = bundled();
    let expected = FontDefinitions::default();
    assert_eq!(got.families, expected.families);
    assert_eq!(got.font_data.len(), expected.font_data.len());
    for (name, data) in expected.font_data {
        assert!(got.font_data[&name] == data, "mismatched {name}");
    }
}
