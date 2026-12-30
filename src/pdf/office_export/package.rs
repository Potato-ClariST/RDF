//! The ZIP contains only generated parts. Every relationship target is local
//! and constructed from a fixed path plus a numeric index.
use super::*;
use std::io::Cursor;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

pub(super) const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub(super) const DRAW: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const HEADER: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const SIZE: &str = "Office 檔案太大，請減少匯出頁數";

#[derive(Default)]
pub(super) struct Relationships(Vec<(&'static str, String)>);

impl Relationships {
    pub fn add(&mut self, kind: &'static str, target: impl Into<String>) -> String {
        self.0.push((kind, target.into()));
        format!("rId{}", self.0.len())
    }
}

pub(super) fn xml(text: &str) -> std::borrow::Cow<'_, str> {
    quick_xml::escape::escape(text)
}

pub(super) fn emu(pts: f32) -> i64 {
    (pts * 12_700.).round() as i64
}

pub(super) struct Package<'a> {
    zip: ZipWriter<Cursor<Vec<u8>>>,
    types: String,
    used: usize,
    images: usize,
    job: &'a Job,
}

impl Package<'_> {
    pub fn progress(&self, count: usize, index: usize) -> Result<()> {
        self.job.start_page((count + index) as i32)
    }

    fn entry(&mut self, path: &str, bytes: &[u8], image: bool) -> Result<()> {
        self.job.check()?;
        self.used += bytes.len();
        ensure!(self.used <= MAX_BYTES, "{SIZE}");
        let method = if image {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        self.zip.start_file(
            path,
            SimpleFileOptions::default().compression_method(method),
        )?;
        if !image {
            self.zip.write_all(HEADER.as_bytes())?;
        }
        for chunk in bytes.chunks(128 * 1024) {
            self.job.check()?;
            self.zip.write_all(chunk)?;
        }
        Ok(())
    }

    pub fn part(&mut self, path: &str, kind: &str, body: &str) -> Result<()> {
        self.types.push_str(&format!(r#"<Override PartName="/{path}" ContentType="application/vnd.openxmlformats-officedocument.{kind}+xml"/>"#));
        self.entry(path, body.as_bytes(), false)
    }

    pub fn rels(&mut self, path: &str, edges: Relationships) -> Result<()> {
        if edges.0.is_empty() {
            return Ok(());
        }
        let mut xml = String::from(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        );
        for (index, (kind, target)) in edges.0.iter().enumerate() {
            let id = index + 1;
            xml.push_str(&format!(
                r#"<Relationship Id="rId{id}" Type="{REL}/{kind}" Target="{target}"/>"#
            ));
        }
        xml.push_str("</Relationships>");
        self.entry(path, xml.as_bytes(), false)
    }

    pub fn image(&mut self, root: &str, rels: &mut Relationships, pic: &Picture) -> Result<String> {
        self.images += 1;
        let part = format!("media/image{}.png", self.images);
        self.entry(&format!("{root}/{part}"), &pic.png, true)?;
        let target = if root == "word" {
            part
        } else {
            format!("../{part}")
        };
        Ok(rels.add("image", target))
    }
}

pub(super) fn write(format: Format, pages: &[Page], job: &Job) -> Result<Vec<u8>> {
    let mut package = Package {
        zip: ZipWriter::new(Cursor::new(Vec::new())),
        types: String::from(
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/>"#,
        ),
        used: 0,
        images: 0,
        job,
    };
    let mut root = Relationships::default();
    let main = match format {
        Format::Word => {
            word::generate(&mut package, pages)?;
            "word/document.xml"
        }
        Format::Excel => {
            spreadsheet::generate(&mut package, pages)?;
            "xl/workbook.xml"
        }
        Format::PowerPoint => {
            slides::generate(&mut package, pages)?;
            "ppt/presentation.xml"
        }
    };
    root.add("officeDocument", main);
    package.rels("_rels/.rels", root)?;
    let mut types = std::mem::take(&mut package.types);
    types.push_str("</Types>");
    package.entry("[Content_Types].xml", types.as_bytes(), false)?;
    let bytes = package.zip.finish()?.into_inner();
    ensure!(!bytes.is_empty() && bytes.len() <= MAX_BYTES, "{SIZE}");
    Ok(bytes)
}

pub(super) fn picture_fill(id: &str, prefix: &str) -> String {
    format!(
        r#"<{prefix}:blipFill><a:blip r:embed="{id}"/><a:stretch><a:fillRect/></a:stretch></{prefix}:blipFill>"#
    )
}

pub(super) fn geometry(x: i64, y: i64, w: i64, h: i64) -> String {
    format!(
        r#"<a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#
    )
}
