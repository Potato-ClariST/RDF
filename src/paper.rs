//! Blank documents and page insertion use exactly the same paper dimensions.
use anyhow::{Result, ensure};
use pdfium_render::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paper {
    pub width_mm: f32,
    pub height_mm: f32,
    pub count: i32,
}

impl Default for Paper {
    fn default() -> Self {
        Self {
            width_mm: 210.0,
            height_mm: 297.0,
            count: 1,
        }
    }
}

impl Paper {
    pub const PRESETS: [(&str, f32, f32); 5] = [
        ("A4", 210.0, 297.0),
        ("A3", 297.0, 420.0),
        ("A5", 148.0, 210.0),
        ("Letter", 215.9, 279.4),
        ("Legal", 215.9, 355.6),
    ];
    pub const MAX_COUNT: i32 = 500;
    pub const MIN_MM: f32 = 10.0;
    pub const MAX_MM: f32 = 1500.0;

    pub fn set_landscape(&mut self, landscape: bool) {
        if self.landscape() != landscape {
            std::mem::swap(&mut self.width_mm, &mut self.height_mm);
        }
    }

    pub fn landscape(self) -> bool {
        self.width_mm > self.height_mm
    }

    pub fn preset(self) -> Option<&'static str> {
        Self::PRESETS.into_iter().find_map(|(name, width, height)| {
            ((self.width_mm.min(self.height_mm) - width).abs() < 0.05
                && (self.width_mm.max(self.height_mm) - height).abs() < 0.05)
                .then_some(name)
        })
    }

    pub fn validate(self) -> Result<()> {
        let range = Self::MIN_MM..=Self::MAX_MM;
        ensure!(
            range.contains(&self.width_mm) && range.contains(&self.height_mm),
            "紙張寬度與高度須介於 10 和 1500 mm 之間"
        );
        ensure!(
            (1..=Self::MAX_COUNT).contains(&self.count),
            "請輸入 1 到 500 的頁數"
        );
        Ok(())
    }

    pub fn insert(self, pdf: &mut PdfDocument<'_>, index: i32) -> Result<()> {
        self.validate()?;
        let before = pdf.pages().len();
        ensure!((0..=before).contains(&index), "插入位置已變更");
        let expected = before
            .checked_add(self.count)
            .ok_or_else(|| anyhow::anyhow!("頁數過多"))?;
        for offset in 0..self.count {
            let size = PdfPagePaperSize::new_custom(
                PdfPoints::from_mm(self.width_mm),
                PdfPoints::from_mm(self.height_mm),
            );
            pdf.pages_mut().create_page_at_index(size, index + offset)?;
        }
        ensure!(pdf.pages().len() == expected, "新增的頁數不符");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_keep_exact_dimensions_when_swapping_axes() {
        for (name, width_mm, height_mm) in Paper::PRESETS {
            let mut paper = Paper {
                width_mm,
                height_mm,
                count: 2,
            };
            for landscape in [true, true, false] {
                paper.set_landscape(landscape);
                assert_eq!(paper.landscape(), landscape);
                assert_eq!(paper.preset(), Some(name));
                assert!(paper.validate().is_ok());
            }
            assert_eq!((paper.width_mm, paper.height_mm), (width_mm, height_mm));
        }
        for bad in [f32::NAN, 0.0, 9.0, 1501.0, f32::INFINITY] {
            assert!(
                Paper {
                    height_mm: bad,
                    ..Paper::default()
                }
                .validate()
                .is_err()
            );
        }
        assert!(
            Paper {
                count: 0,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            Paper {
                count: 501,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }
}
