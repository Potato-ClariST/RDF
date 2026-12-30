//! XLSX values are always explicit inline strings. Never infer formulas,
//! external links, currency, dates, URLs or numbers from PDF text.
use super::{package::*, *};
use std::borrow::Cow;

const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const XDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";

fn column(mut n: usize) -> String {
    let mut label = String::new();
    n += 1;
    while n != 0 {
        n -= 1;
        label.insert(0, (b'A' + (n % 26) as u8) as char);
        n /= 26;
    }
    label
}

fn literal(value: &str) -> Cow<'_, str> {
    let mut start = 0;
    let mut out = String::new();
    for (i, chunk) in value.as_bytes().windows(7).enumerate() {
        if chunk[0] == b'_'
            && matches!(chunk[1], b'x' | b'X')
            && chunk[6] == b'_'
            && chunk[2..6].iter().all(u8::is_ascii_hexdigit)
        {
            out.push_str(&value[start..i]);
            out.push_str("_x005F_");
            start = i + 1;
        }
    }
    if start == 0 {
        return xml(value);
    }
    out.push_str(&value[start..]);
    Cow::Owned(xml(&out).into_owned())
}

fn styles() -> String {
    format!(
        r#"<styleSheet xmlns="{NS}">
<fonts count="2"><font><sz val="11"/><name val="Microsoft JhengHei"/></font><font><b/><sz val="14"/><color rgb="FF164C6A"/><name val="Microsoft JhengHei"/></font></fonts>
<fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>
<borders count="2"><border><left/><right/><top/><bottom/><diagonal/></border>
<border><left style="thin"><color rgb="FFCBD5E1"/></left><right style="thin"><color rgb="FFCBD5E1"/></right><top style="thin"><color rgb="FFCBD5E1"/></top><bottom style="thin"><color rgb="FFCBD5E1"/></bottom><diagonal/></border></borders>
<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
<cellXfs count="4"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>
<xf numFmtId="49" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1" applyAlignment="1"><alignment wrapText="1" vertical="center"/></xf>
<xf numFmtId="49" fontId="1" fillId="0" borderId="0" xfId="0" applyNumberFormat="1" applyFont="1" applyAlignment="1"><alignment wrapText="1" vertical="center"/></xf>
<xf numFmtId="49" fontId="0" fillId="0" borderId="1" xfId="0" applyNumberFormat="1" applyBorder="1" applyAlignment="1"><alignment wrapText="1" vertical="center"/></xf></cellXfs>
<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>
</styleSheet>"#
    )
}

fn cell(col: usize, row: usize, text: &str, style: usize) -> String {
    let label = column(col);
    let value = literal(text);
    format!(
        r#"<c r="{label}{row}" s="{style}" t="inlineStr"><is><t xml:space="preserve">{value}</t></is></c>"#
    )
}

fn width(text: &str) -> usize {
    text.lines()
        .map(|line| line.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum())
        .max()
        .unwrap_or(0)
}

fn widths(page: &Page) -> Vec<usize> {
    let mut result = vec![];
    for block in &page.blocks {
        if let Content::Table(table) = &block.content {
            result.resize(result.len().max(table.widths.len()), 14);
            for row in &table.rows {
                for (col, item) in row.iter().enumerate() {
                    result[col] = result[col].max((width(&item.value) + 4).min(90));
                }
            }
        }
    }
    if result.is_empty() {
        result.push(84);
    } else if result.iter().sum::<usize>() < 84 {
        let extra = (84 - result.iter().sum::<usize>()).div_ceil(result.len());
        for col in &mut result {
            *col += extra;
        }
    }
    result
}

fn image(row: usize, index: usize, id: &str, size: Vec2) -> String {
    let w = emu(size.x);
    let h = emu(size.y);
    let fill = picture_fill(id, "xdr");
    let geom = geometry(0, 0, w, h);
    format!(
        r#"<xdr:oneCellAnchor><xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{row}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="{w}" cy="{h}"/><xdr:pic><xdr:nvPicPr><xdr:cNvPr id="{index}" name="圖片 {index}"/><xdr:cNvPicPr/></xdr:nvPicPr>{fill}<xdr:spPr>{geom}</xdr:spPr></xdr:pic><xdr:clientData/></xdr:oneCellAnchor>"#
    )
}

fn worksheet(package: &mut Package<'_>, page: &Page, n: usize) -> Result<()> {
    let mut sheet = format!(
        r#"<worksheet xmlns="{NS}" xmlns:r="{REL}"><sheetPr><pageSetUpPr fitToPage="1"/></sheetPr><sheetViews><sheetView showGridLines="0" workbookViewId="0"/></sheetViews><cols>"#
    );
    let mut drawing = format!(r#"<xdr:wsDr xmlns:xdr="{XDR}" xmlns:a="{DRAW}" xmlns:r="{REL}">"#);
    let mut draw_rels = Relationships::default();
    let mut merged = Vec::new();
    let widths = widths(page);
    for (i, width) in widths.iter().enumerate() {
        let k = i + 1;
        sheet.push_str(&format!(
            r#"<col min="{k}" max="{k}" width="{width}" customWidth="1"/>"#
        ));
    }
    sheet.push_str("</cols><sheetData>");
    let mut row = 1;
    let mut pictures = 0;
    for block in &page.blocks {
        match &block.content {
            Content::Paragraph(text) => {
                let heading = text.style.bold || text.style.size >= 16.;
                let style = if heading { 2 } else { 1 };
                let cell = cell(0, row, &text.value, style);
                let lines = width(&text.value)
                    .div_ceil(widths.iter().sum())
                    .max(text.value.lines().count())
                    .max(1);
                let height = (lines * if heading { 30 } else { 22 }).min(409);
                sheet.push_str(&format!(
                    r#"<row r="{row}" ht="{height}" customHeight="1">{cell}</row>"#
                ));
                if widths.len() > 1 {
                    merged.push(format!("A{row}:{}{row}", column(widths.len() - 1)));
                }
                row += 1;
            }
            Content::Table(table) => {
                for cells in &table.rows {
                    let lines = cells
                        .iter()
                        .zip(&widths)
                        .map(|(value, w)| {
                            width(&value.value)
                                .div_ceil(*w)
                                .max(value.value.lines().count())
                        })
                        .max()
                        .unwrap_or(1)
                        .max(1);
                    let height = (22 * lines).min(409);
                    sheet.push_str(&format!(
                        r#"<row r="{row}" ht="{height}" customHeight="1">"#
                    ));
                    for (i, text) in cells.iter().enumerate() {
                        sheet.push_str(&cell(i, row, &text.value, 3));
                    }
                    sheet.push_str("</row>");
                    row += 1;
                }
            }
            Content::Picture(pic) => {
                let id = package.image("xl", &mut draw_rels, pic)?;
                pictures += 1;
                let area = block.bounds.size();
                let size = area * (430. / area.x).min(1.);
                drawing.push_str(&image(row - 1, pictures, &id, size));
                let height = size.y.ceil() as usize + 6;
                for chunk in (0..height).step_by(400) {
                    let h = (height - chunk).min(400);
                    sheet.push_str(&format!(r#"<row r="{row}" ht="{h}" customHeight="1"/>"#));
                    row += 1;
                }
            }
        }
    }
    sheet.push_str("</sheetData>");
    if !merged.is_empty() {
        sheet.push_str(&format!(r#"<mergeCells count="{}">"#, merged.len()));
        for range in merged {
            sheet.push_str(&format!(r#"<mergeCell ref="{range}"/>"#));
        }
        sheet.push_str("</mergeCells>");
    }
    let orientation = if page.size.x > page.size.y {
        "landscape"
    } else {
        "portrait"
    };
    sheet.push_str(&format!(r#"<pageMargins left="0.3" right="0.3" top="0.5" bottom="0.5" header="0.2" footer="0.2"/><pageSetup orientation="{orientation}" fitToWidth="1" fitToHeight="1"/>"#));
    if pictures != 0 {
        let mut rels = Relationships::default();
        let id = rels.add("drawing", format!("../drawings/drawing{n}.xml"));
        sheet.push_str(&format!(r#"<drawing r:id="{id}"/>"#));
        drawing.push_str("</xdr:wsDr>");
        package.part(&format!("xl/drawings/drawing{n}.xml"), "drawing", &drawing)?;
        package.rels(&format!("xl/drawings/_rels/drawing{n}.xml.rels"), draw_rels)?;
        package.rels(&format!("xl/worksheets/_rels/sheet{n}.xml.rels"), rels)?;
    }
    sheet.push_str("</worksheet>");
    package.part(
        &format!("xl/worksheets/sheet{n}.xml"),
        "spreadsheetml.worksheet",
        &sheet,
    )
}

pub(super) fn generate(package: &mut Package<'_>, pages: &[Page]) -> Result<()> {
    let mut workbook = format!(
        r#"<workbook xmlns="{NS}" xmlns:r="{REL}"><bookViews><workbookView activeTab="0"/></bookViews><sheets>"#
    );
    let mut rels = Relationships::default();
    for (index, page) in pages.iter().enumerate() {
        package.progress(pages.len(), index)?;
        let n = index + 1;
        let id = rels.add("worksheet", format!("worksheets/sheet{n}.xml"));
        let source = page.source + 1;
        workbook.push_str(&format!(
            r#"<sheet name="第 {source} 頁" sheetId="{n}" r:id="{id}"/>"#
        ));
        worksheet(package, page, n)?;
    }
    workbook.push_str("</sheets></workbook>");
    rels.add("styles", "styles.xml");
    package.part("xl/workbook.xml", "spreadsheetml.sheet.main", &workbook)?;
    package.part("xl/styles.xml", "spreadsheetml.styles", &styles())?;
    package.rels("xl/_rels/workbook.xml.rels", rels)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn column_ids_and_literals() {
        assert_eq!(column(25), "Z");
        assert_eq!(column(26), "AA");
        assert_eq!(column(62), "BK");
        assert_eq!(literal("繁體_x005F_&"), "繁體_x005F_x005F_&amp;");
        assert!(cell(0, 1, "=1+2", 1).contains(r#"t="inlineStr""#));
        assert!(!cell(0, 1, "</t><f>DDE</f>", 1).contains("<f>"));
    }
}
