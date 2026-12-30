//! One section per source page. Word can reflow text using the installed
//! fonts, so reserve a small vertical margin for the section boundary.
use super::{package::*, *};

const NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const PIC: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
const WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";

fn twips(points: f32) -> i32 {
    (points * 20.).round() as i32
}

fn run(text: &Text, scale: f32) -> String {
    let size = (text.style.size * scale * 2.).round().clamp(2., 800.) as u32;
    let color = text.style.hex();
    let bold = if text.style.bold { "<w:b/>" } else { "" };
    let mut run = format!(
        r#"<w:r><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="Microsoft JhengHei"/>{bold}<w:color w:val="{color}"/><w:sz w:val="{size}"/><w:lang w:val="en-US" w:eastAsia="zh-TW"/></w:rPr>"#
    );
    for (n, line) in text.value.split('\n').enumerate() {
        if n != 0 {
            run.push_str("<w:br/>");
        }
        for (i, token) in line.split('\t').enumerate() {
            if i != 0 {
                run.push_str("<w:tab/>");
            }
            run.push_str(&format!(
                r#"<w:t xml:space="preserve">{}</w:t>"#,
                xml(token)
            ));
        }
    }
    run.push_str("</w:r>");
    run
}

fn paragraph(content: &str, before: f32, left: f32, height: f32) -> String {
    let line = twips(height).max(20);
    let before = twips(before);
    let left = twips(left);
    format!(
        r#"<w:p><w:pPr><w:spacing w:before="{before}" w:after="0" w:line="{line}" w:lineRule="atLeast"/><w:ind w:left="{left}"/></w:pPr>{content}</w:p>"#
    )
}

fn image(id: &str, index: usize, size: Vec2) -> String {
    let w = emu(size.x);
    let h = emu(size.y);
    let fill = picture_fill(id, "pic");
    let geom = geometry(0, 0, w, h);
    format!(
        r#"<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{w}" cy="{h}"/><wp:docPr id="{index}" name="圖片 {index}"/><wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect="1"/></wp:cNvGraphicFramePr><a:graphic><a:graphicData uri="{PIC}"><pic:pic><pic:nvPicPr><pic:cNvPr id="{index}" name="圖片 {index}"/><pic:cNvPicPr/></pic:nvPicPr>{fill}<pic:spPr>{geom}</pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
    )
}

fn table(table: &Table, scale: f32, left: f32) -> String {
    let widths: Vec<_> = table.widths.iter().map(|w| twips(*w * scale)).collect();
    let width: i32 = widths.iter().sum();
    let left = twips(left);
    let mut out = format!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="{width}" w:type="dxa"/><w:tblInd w:w="{left}" w:type="dxa"/><w:tblBorders>"#
    );
    for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
        out.push_str(&format!(
            r#"<w:{side} w:val="single" w:sz="4" w:color="CBD5E1"/>"#
        ));
    }
    out.push_str(r#"</w:tblBorders><w:tblLayout w:type="fixed"/><w:tblCellMar><w:left w:w="40" w:type="dxa"/><w:right w:w="40" w:type="dxa"/></w:tblCellMar></w:tblPr><w:tblGrid>"#);
    for width in &widths {
        out.push_str(&format!(r#"<w:gridCol w:w="{width}"/>"#));
    }
    out.push_str("</w:tblGrid>");
    for row in &table.rows {
        out.push_str("<w:tr>");
        for (cell, width) in row.iter().zip(&widths) {
            let content = paragraph(&run(cell, scale), 0., 0., cell.style.size * scale * 1.25);
            out.push_str(&format!(
                r#"<w:tc><w:tcPr><w:tcW w:w="{width}" w:type="dxa"/></w:tcPr>{content}</w:tc>"#
            ));
        }
        out.push_str("</w:tr>");
    }
    out.push_str("</w:tbl>");
    out
}

fn section(size: Vec2) -> String {
    let width = twips(size.x);
    let height = twips(size.y);
    let orientation = if width > height {
        "landscape"
    } else {
        "portrait"
    };
    format!(
        r#"<w:sectPr><w:type w:val="nextPage"/><w:pgSz w:w="{width}" w:h="{height}" w:orient="{orientation}"/><w:pgMar w:top="0" w:right="0" w:bottom="0" w:left="0" w:header="0" w:footer="0" w:gutter="0"/></w:sectPr>"#
    )
}

pub(super) fn generate(package: &mut Package<'_>, pages: &[Page]) -> Result<()> {
    let mut doc = format!(
        r#"<w:document xmlns:w="{NS}" xmlns:r="{REL}" xmlns:wp="{WP}" xmlns:a="{DRAW}" xmlns:pic="{PIC}"><w:body>"#
    );
    let mut rels = Relationships::default();
    let mut pictures = 0;
    for (index, page) in pages.iter().enumerate() {
        package.progress(pages.len(), index)?;
        let size = (page.size * (1584. / page.size.max_elem()).min(1.)).max(vec2(36., 36.));
        let scale = ((size.y - 16.) / page.size.y).min((size.x - 4.) / page.size.x);
        let mut cursor = 0.;
        for block in &page.blocks {
            let left = block.bounds.left() * scale;
            let gap = (block.bounds.top() * scale - cursor).max(0.);
            let height = match &block.content {
                Content::Paragraph(text) => {
                    let height = text.style.size * scale * 1.2;
                    doc.push_str(&paragraph(&run(text, scale), gap, left, height));
                    height * text.value.lines().count().max(1) as f32
                }
                Content::Picture(pic) => {
                    let id = package.image("word", &mut rels, pic)?;
                    pictures += 1;
                    let size = block.bounds.size() * scale;
                    doc.push_str(&paragraph(&image(&id, pictures, size), gap, left, size.y));
                    size.y + 4.
                }
                Content::Table(data) => {
                    if gap > 1. {
                        let line = twips(gap);
                        doc.push_str(&format!(r#"<w:p><w:pPr><w:spacing w:line="{line}" w:lineRule="exact"/></w:pPr></w:p>"#));
                    }
                    doc.push_str(&table(data, scale, left));
                    data.rows
                        .iter()
                        .map(|row| {
                            row.iter().map(|c| c.style.size).fold(0., f32::max) * scale * 1.25
                        })
                        .sum()
                }
            };
            cursor += gap + height;
        }
        let section = section(size);
        if index + 1 < pages.len() {
            doc.push_str(&format!(r#"<w:p><w:pPr><w:spacing w:after="0" w:line="20" w:lineRule="exact"/>{section}</w:pPr></w:p>"#));
        } else {
            if page.blocks.is_empty()
                || page
                    .blocks
                    .last()
                    .is_some_and(|b| matches!(b.content, Content::Table(_)))
            {
                doc.push_str(
                    r#"<w:p><w:pPr><w:spacing w:line="20" w:lineRule="exact"/></w:pPr></w:p>"#,
                );
            }
            doc.push_str(&section);
        }
    }
    doc.push_str("</w:body></w:document>");
    package.part("word/document.xml", "wordprocessingml.document.main", &doc)?;
    package.rels("word/_rels/document.xml.rels", rels)
}
