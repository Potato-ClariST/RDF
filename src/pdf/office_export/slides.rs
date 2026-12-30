//! Native slide shapes, table cells and pictures in PDF point coordinates.
//! PresentationML has a single slide canvas. Center subsequent source pages.
use super::{package::*, *};

const NS: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const TABLE: &str = "http://schemas.openxmlformats.org/drawingml/2006/table";
const TREE: &str = r#"<p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#;

fn theme() -> String {
    let mut out = format!(
        r#"<a:theme xmlns:a="{DRAW}" name="RDF"><a:themeElements><a:clrScheme name="RDF">"#
    );
    for (name, color) in [
        ("dk1", "102435"),
        ("lt1", "FFFFFF"),
        ("dk2", "203850"),
        ("lt2", "EDF4F7"),
        ("accent1", "165A7F"),
        ("accent2", "E88952"),
        ("accent3", "25826B"),
        ("accent4", "6486BD"),
        ("accent5", "AC558A"),
        ("accent6", "70B4B3"),
        ("hlink", "0060C0"),
        ("folHlink", "633986"),
    ] {
        out.push_str(&format!(
            r#"<a:{name}><a:srgbClr val="{color}"/></a:{name}>"#
        ));
    }
    out.push_str(r#"</a:clrScheme><a:fontScheme name="RDF">"#);
    for item in ["majorFont", "minorFont"] {
        out.push_str(&format!(r#"<a:{item}><a:latin typeface="Calibri"/><a:ea typeface="Microsoft JhengHei"/><a:cs typeface="Arial"/></a:{item}>"#));
    }
    let fill = r#"<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>"#;
    let fills = fill.repeat(3);
    let lines = format!(r#"<a:ln w="12700">{fill}<a:prstDash val="solid"/></a:ln>"#).repeat(3);
    let effects = "<a:effectStyle><a:effectLst/></a:effectStyle>".repeat(3);
    out.push_str(&format!(r#"</a:fontScheme><a:fmtScheme name="RDF"><a:fillStyleLst>{fills}</a:fillStyleLst><a:lnStyleLst>{lines}</a:lnStyleLst><a:effectStyleLst>{effects}</a:effectStyleLst><a:bgFillStyleLst>{fills}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#));
    out
}

fn masters(package: &mut Package<'_>) -> Result<()> {
    let mut master = Relationships::default();
    let layout_id = master.add("slideLayout", "../slideLayouts/slideLayout1.xml");
    master.add("theme", "../theme/theme1.xml");
    let mut layout = Relationships::default();
    layout.add("slideMaster", "../slideMasters/slideMaster1.xml");
    let body = format!(
        r#"<p:sldMaster xmlns:p="{NS}" xmlns:a="{DRAW}" xmlns:r="{REL}"><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val="FFFFFF"/></a:solidFill></p:bgPr></p:bg>{TREE}</p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="{layout_id}"/></p:sldLayoutIdLst><p:txStyles><p:titleStyle/><p:bodyStyle/><p:otherStyle/></p:txStyles></p:sldMaster>"#
    );
    package.part(
        "ppt/slideMasters/slideMaster1.xml",
        "presentationml.slideMaster",
        &body,
    )?;
    package.rels("ppt/slideMasters/_rels/slideMaster1.xml.rels", master)?;
    let body = format!(
        r#"<p:sldLayout xmlns:p="{NS}" xmlns:a="{DRAW}" xmlns:r="{REL}" type="blank" preserve="1"><p:cSld name="空白">{TREE}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"#
    );
    package.part(
        "ppt/slideLayouts/slideLayout1.xml",
        "presentationml.slideLayout",
        &body,
    )?;
    package.rels("ppt/slideLayouts/_rels/slideLayout1.xml.rels", layout)?;
    package.part("ppt/theme/theme1.xml", "theme", &theme())
}

fn text_body(text: &Text, scale: f32) -> String {
    let mut content = String::from(
        r#"<a:bodyPr wrap="none" lIns="0" tIns="0" rIns="0" bIns="0" anchor="ctr"><a:normAutofit/></a:bodyPr><a:lstStyle/>"#,
    );
    let color = text.style.hex();
    let size = (text.style.size * scale * 100.).round().clamp(100., 40000.) as i32;
    let bold = u8::from(text.style.bold);
    for line in text.value.split('\n') {
        let value = xml(line);
        content.push_str(&format!(r#"<a:p><a:pPr algn="l"><a:buNone/></a:pPr><a:r><a:rPr lang="zh-TW" altLang="en-US" sz="{size}" b="{bold}"><a:solidFill><a:srgbClr val="{color}"/></a:solidFill><a:latin typeface="Calibri"/><a:ea typeface="Microsoft JhengHei"/></a:rPr><a:t>{value}</a:t></a:r></a:p>"#));
    }
    content
}

fn table(data: &Table, scale: f32, area: Rect, index: usize) -> String {
    let x = emu(area.left());
    let y = emu(area.top());
    let w = emu(area.width());
    let h = emu(area.height());
    let mut body = format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="{index}" name="表格 {index}"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/></p:xfrm><a:graphic><a:graphicData uri="{TABLE}"><a:tbl><a:tblPr/><a:tblGrid>"#
    );
    for width in &data.widths {
        let width = emu(width * scale);
        body.push_str(&format!(r#"<a:gridCol w="{width}"/>"#));
    }
    body.push_str("</a:tblGrid>");
    let row_height = h / data.rows.len() as i64;
    for row in &data.rows {
        body.push_str(&format!(r#"<a:tr h="{row_height}">"#));
        for cell in row {
            let content = text_body(cell, scale);
            body.push_str(&format!(r#"<a:tc><a:txBody>{content}</a:txBody><a:tcPr marL="12700" marR="12700" marT="0" marB="0" anchor="ctr">"#));
            for side in ["lnL", "lnR", "lnT", "lnB"] {
                body.push_str(&format!(r#"<a:{side} w="6350"><a:solidFill><a:srgbClr val="CBD5E1"/></a:solidFill></a:{side}>"#));
            }
            body.push_str("</a:tcPr></a:tc>");
        }
        body.push_str("</a:tr>");
    }
    body.push_str("</a:tbl></a:graphicData></a:graphic></p:graphicFrame>");
    body
}

fn slide(package: &mut Package<'_>, size: Vec2, page: &Page, n: usize) -> Result<()> {
    let scale = (size / page.size).min_elem();
    let delta = (size - page.size * scale) * 0.5;
    let mut rels = Relationships::default();
    rels.add("slideLayout", "../slideLayouts/slideLayout1.xml");
    let source = page.source + 1;
    let mut body = format!(
        r#"<p:sld xmlns:p="{NS}" xmlns:a="{DRAW}" xmlns:r="{REL}"><p:cSld name="第 {source} 頁">{TREE}"#
    );
    for (i, block) in page.blocks.iter().enumerate() {
        let index = i + 2;
        let area = Rect::from_min_size(
            (block.bounds.min.to_vec2() * scale + delta).to_pos2(),
            block.bounds.size() * scale,
        );
        let x = emu(area.left());
        let y = emu(area.top());
        let w = emu(area.width());
        let h = emu(area.height());
        match &block.content {
            Content::Paragraph(text) => {
                let value = text_body(text, scale);
                let geom = geometry(x, y, w, h);
                body.push_str(&format!(r#"<p:sp><p:nvSpPr><p:cNvPr id="{index}" name="文字 {index}"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr>{geom}<a:noFill/></p:spPr><p:txBody>{value}</p:txBody></p:sp>"#));
            }
            Content::Table(data) => body.push_str(&table(data, scale, area, index)),
            Content::Picture(pic) => {
                let id = package.image("ppt", &mut rels, pic)?;
                let fill = picture_fill(&id, "p");
                let geom = geometry(x, y, w, h);
                body.push_str(&format!(r#"<p:pic><p:nvPicPr><p:cNvPr id="{index}" name="圖片 {index}"/><p:cNvPicPr><a:picLocks noChangeAspect="1"/></p:cNvPicPr><p:nvPr/></p:nvPicPr>{fill}<p:spPr>{geom}</p:spPr></p:pic>"#));
            }
        }
    }
    body.push_str("</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>");
    package.part(
        &format!("ppt/slides/slide{n}.xml"),
        "presentationml.slide",
        &body,
    )?;
    package.rels(&format!("ppt/slides/_rels/slide{n}.xml.rels"), rels)
}

pub(super) fn generate(package: &mut Package<'_>, pages: &[Page]) -> Result<()> {
    masters(package)?;
    let mut rels = Relationships::default();
    let master = rels.add("slideMaster", "slideMasters/slideMaster1.xml");
    let mut ppt = format!(
        r#"<p:presentation xmlns:p="{NS}" xmlns:a="{DRAW}" xmlns:r="{REL}"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="{master}"/></p:sldMasterIdLst><p:sldIdLst>"#
    );
    let first = pages[0].size;
    let size = (first * (4000. / first.max_elem()).min(1.)).max(vec2(72., 72.));
    for (index, page) in pages.iter().enumerate() {
        package.progress(pages.len(), index)?;
        let n = index + 1;
        let id = rels.add("slide", format!("slides/slide{n}.xml"));
        let slide_id = index + 256;
        ppt.push_str(&format!(r#"<p:sldId id="{slide_id}" r:id="{id}"/>"#));
        slide(package, size, page, n)?;
    }
    let w = emu(size.x);
    let h = emu(size.y);
    ppt.push_str(&format!(r#"</p:sldIdLst><p:sldSz cx="{w}" cy="{h}" type="custom"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>"#));
    package.part(
        "ppt/presentation.xml",
        "presentationml.presentation.main",
        &ppt,
    )?;
    package.rels("ppt/_rels/presentation.xml.rels", rels)
}
