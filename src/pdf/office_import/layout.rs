//! Vector pages retain selectable text and independently encoded image objects.
//! Coordinates use PDF points measured from the top-left until emission.
use super::{
    Notes,
    images::{Image, Images},
    model::*,
    package::Package,
};
use crate::placed_text::{Font, add_stream};
use anyhow::{Result, ensure};
use lopdf::{Dictionary, Document, Object, ObjectId, dictionary};
use pdfium_render::prelude::PdfMatrix;
use std::fmt::Write;
use unicode_segmentation::UnicodeSegmentation;

mod flow;
mod grid;

const MAX_PDF: usize = 96 * 1024 * 1024;
const FIT: &str = "內容無法完整放入頁面。請放大文字框、減少表格欄數或改用較大的紙張。";

pub(super) fn render(
    pkg: &Package,
    sections: &[Section],
    alphabet: &str,
    notes: &mut Notes,
) -> Result<(Vec<u8>, Vec<bool>)> {
    let mut pdf = Document::with_version("1.7");
    let tree = pdf.new_object_id();
    pkg.job.check()?;
    let (regular, regular_id) = Font::build(&mut pdf, alphabet, false)?;
    pkg.job.check()?;
    let mut fonts = dictionary! {"F0"=>regular_id};
    let bold = match Font::build(&mut pdf, alphabet, true) {
        Ok((font, id)) => {
            fonts.set("F1", id);
            Some(font.with_resource_name("F1"))
        }
        Err(_) => {
            notes.insert("本機粗體不含所需字元，已採用一般字重。");
            None
        }
    };
    let mut output = Writer {
        pkg,
        notes,
        pdf,
        tree,
        fonts,
        regular,
        bold,
        images: Images::default(),
        page: Page::default(),
        ids: Vec::new(),
        searchable: Vec::new(),
        has_content: false,
        operator_bytes: 0,
    };
    for section in sections {
        output.section(section)?;
    }
    output.finish()
}

#[derive(Default)]
struct Page {
    commands: String,
    size: (f32, f32),
    xobjects: Dictionary,
    has_text: bool,
    placed: bool,
}

struct Writer<'a> {
    pkg: &'a Package,
    notes: &'a mut Notes,
    pdf: Document,
    tree: ObjectId,
    fonts: Dictionary,
    regular: Font,
    bold: Option<Font>,
    images: Images,
    page: Page,
    ids: Vec<Object>,
    searchable: Vec<bool>,
    has_content: bool,
    operator_bytes: usize,
}

impl Writer<'_> {
    fn font(&self, text: &Text) -> &Font {
        if text.bold {
            self.bold.as_ref().unwrap_or(&self.regular)
        } else {
            &self.regular
        }
    }

    fn start(&mut self, size: (f32, f32), fill: Option<Color>) -> Result<()> {
        self.pkg.job.check()?;
        ensure!(self.ids.len() < MAX_PAGES, BIG);
        self.page = Page {
            size,
            ..Default::default()
        };
        if let Some(rgb) = fill {
            self.rect(Bounds::new(0., 0., size.0, size.1), Some(rgb), false)?;
        }
        Ok(())
    }

    fn end(&mut self) -> Result<()> {
        self.pkg.job.check()?;
        let page = std::mem::take(&mut self.page);
        self.operator_bytes += page.commands.len();
        ensure!(self.operator_bytes <= 64 * 1024 * 1024, BIG);
        let content = add_stream(&mut self.pdf, Dictionary::new(), page.commands.into_bytes())?;
        let resources = dictionary! {"Font"=>self.fonts.clone(),"XObject"=>page.xobjects};
        let id = self.pdf.add_object(dictionary! {
            "Type"=>"Page","Parent"=>self.tree,
            "MediaBox"=>vec![0.into(),0.into(),page.size.0.into(),page.size.1.into()],
            "Contents"=>content,"Resources"=>resources,
        });
        self.ids.push(id.into());
        self.searchable.push(page.has_text);
        Ok(())
    }

    fn finish(mut self) -> Result<(Vec<u8>, Vec<bool>)> {
        self.pkg.job.check()?;
        ensure!(self.has_content, "文件沒有可匯入的文字或支援的圖片");
        self.pdf.objects.insert(
            self.tree,
            dictionary! {
                "Type"=>"Pages","Count"=>self.ids.len() as i64,"Kids"=>self.ids,
            }
            .into(),
        );
        let root = self
            .pdf
            .add_object(dictionary! {"Type"=>"Catalog","Pages"=>self.tree});
        self.pdf.trailer.set("Root", root);
        let mut bytes = Vec::new();
        self.pdf.save_to(&mut bytes)?;
        ensure!(bytes.len() <= MAX_PDF, "產生的 PDF 超過 96 MiB");
        Ok((bytes, self.searchable))
    }

    fn rect(&mut self, b: Bounds, fill: Option<Color>, border: bool) -> Result<()> {
        let y = self.page.size.1 - b.y - b.h;
        let cmd = &mut self.page.commands;
        if let Some(rgb) = fill {
            color_op(cmd, rgb)?;
            writeln!(cmd, "{:.3} {y:.3} {:.3} {:.3} re f", b.x, b.w, b.h)?;
        }
        if border {
            writeln!(
                cmd,
                "0.75 0.79 0.83 RG 0.55 w {:.3} {y:.3} {:.3} {:.3} re S",
                b.x, b.w, b.h
            )?;
        }
        Ok(())
    }

    fn paint_image(&mut self, image: Image, b: Bounds) -> Result<()> {
        let name = format!("Img{}", image.index);
        self.page.xobjects.set(name.as_str(), image.object);
        let y = self.page.size.1 - b.y - b.h;
        writeln!(
            self.page.commands,
            "q {:.4} 0 0 {:.4} {:.4} {y:.4} cm /{name} Do Q",
            b.w, b.h, b.x
        )?;
        self.page.placed = true;
        self.has_content = true;
        Ok(())
    }

    fn line(&mut self, text: &Text, value: &str, size: f32, b: Bounds) -> Result<()> {
        if value.trim().is_empty() {
            return Ok(());
        }
        self.pkg.job.check()?;
        let font = self.font(text);
        let width = font.estimated_width(value) * size;
        ensure!(
            width <= b.w + 0.1 && b.h >= size && b.y + b.h <= self.page.size.1 + 1.,
            FIT
        );
        let x = b.x
            + match text.align {
                Align::Left => 0.,
                Align::Center => (b.w - width) * 0.5,
                Align::Right => b.w - width,
            };
        let matrix = PdfMatrix::new(1., 0., 0., 1., x, self.page.size.1 - b.y - size);
        let command = font.line(value, size, matrix)?;
        color_op(&mut self.page.commands, text.color)?;
        writeln!(self.page.commands, "{command}")?;
        ensure!(self.page.commands.len() < 16 * 1024 * 1024, BIG);
        self.page.has_text = true;
        self.page.placed = true;
        self.has_content = true;
        Ok(())
    }

    fn wrap<'a>(&self, text: &'a Text, size: f32, width: f32) -> Result<Vec<&'a str>> {
        let font = self.font(text);
        let safety = if text.bold { 1.055 } else { 1. };
        let mut lines = Vec::new();
        for line in text.value.split('\n') {
            let mut first = 0;
            let mut used = 0.;
            let mut last_space = None;
            for (start, g) in line.grapheme_indices(true) {
                if start % 512 == 0 {
                    self.pkg.job.check()?;
                }
                let advance = font.estimated_width(g) * size * safety;
                ensure!(advance <= width + 0.05, FIT);
                if used + advance > width && start > first {
                    if let Some(end) = last_space.take().filter(|&i| i > first) {
                        lines.push(line[first..end].trim_end());
                        first = end;
                        used = font.estimated_width(&line[first..start]) * size * safety;
                    }
                    if used + advance > width && start > first {
                        lines.push(line[first..start].trim_end());
                        first = start;
                        used = 0.;
                    }
                }
                used += advance;
                if g.trim().is_empty() {
                    last_space = Some(start + g.len());
                }
            }
            lines.push(line[first..].trim_end());
            ensure!(lines.len() <= 40_000, BIG);
        }
        Ok(lines)
    }
}

fn color_op(output: &mut String, [r, g, b]: Color) -> Result<()> {
    writeln!(
        output,
        "{:.4} {:.4} {:.4} rg",
        r as f32 / 255.,
        g as f32 / 255.,
        b as f32 / 255.
    )?;
    Ok(())
}
