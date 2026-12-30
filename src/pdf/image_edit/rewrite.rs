//! A PDF image resource can be painted multiple times, by multiple pages.
//! Change one validated Do instruction, keep its position in the paint order,
//! and give this page a private resource dictionary and content stream.
use super::*;
use lopdf::{
    Dictionary, Object, ObjectId, Stream,
    content::{Content, Operation},
    dictionary,
};

fn add_image(pdf: &mut lopdf::Document, image: RgbaImage) -> Result<ObjectId> {
    let (w, h) = image.dimensions();
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    let mut mask = Vec::with_capacity((w * h) as usize);
    for p in image.pixels() {
        rgb.extend_from_slice(&p.0[..3]);
        mask.push(p[3]);
    }
    drop(image);
    let mut dict = dictionary! {
        "Type"=>"XObject","Subtype"=>"Image","Width"=>w,"Height"=>h,
        "ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8,
    };
    if mask.iter().any(|a| *a != 255) {
        if matches!(pdf.version.as_str(), "1.0" | "1.1" | "1.2" | "1.3") {
            pdf.version = "1.4".to_owned();
        }
        let mut gray = dict.clone();
        gray.set("ColorSpace", "DeviceGray");
        let mut soft = Stream::new(gray, mask);
        soft.compress()?;
        dict.set("SMask", pdf.add_object(soft));
    }
    let mut color = Stream::new(dict, rgb);
    color.compress()?;
    Ok(pdf.add_object(color))
}

/// A page can also contain Form XObjects: count only top-level image draws.
/// Refuse inline images and ambiguous command/object mappings.
fn locate(
    pdf: &lopdf::Document,
    resources: &Dictionary,
    objects: &Dictionary,
    ops: &[Operation],
    page: &PdfPage<'_>,
    item: Item,
) -> Result<usize> {
    let indexes = page
        .objects()
        .iter()
        .enumerate()
        .filter_map(|(i, o)| o.as_image_object().map(|_| i))
        .collect::<Vec<_>>();
    let mut ordinal = 0;
    let mut selected = None;
    let mut effects = false;
    let mut stack = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        match op.operator.as_str() {
            "q" => stack.push(effects),
            "Q" => effects = stack.pop().context("圖片繪圖狀態不完整")?,
            "W" | "W*" => effects = true,
            "gs" => {
                let key = op.operands.first().context("找不到繪圖狀態")?.as_name()?;
                let entries = pdf.get_dict_in_dict(resources, b"ExtGState")?;
                let state = pdf.get_dict_in_dict(entries, key)?;
                effects |= state.has(b"BM") && state.get(b"BM")?.as_name()? != b"Normal"
                    || state.has(b"ca") && state.get(b"ca")?.as_float()? != 1.
                    || state.has(b"SMask") && state.get(b"SMask")?.as_name()? != b"None";
            }
            "BI" | "ID" | "EI" => anyhow::bail!("不支援含行內圖片的頁面"),
            "Do" => {
                let [name] = op.operands.as_slice() else {
                    anyhow::bail!("圖片參照無效")
                };
                let object = objects.get_deref(name.as_name()?, pdf)?.as_stream()?;
                let dict = &object.dict;
                if dict.get(b"Subtype")?.as_name()? != b"Image" {
                    continue;
                }
                if indexes.get(ordinal) == Some(&item.index) {
                    let obj = page.objects().get(item.index)?;
                    let img = obj.as_image_object().context("請重新選取圖片")?;
                    ensure!(
                        !effects
                            && !dict.has(b"OC")
                            && !dict.has(b"StructParent")
                            && !dict.has(b"Mask")
                            && !dict.has(b"SMaskInData")
                            && (!dict.has(b"ImageMask") || !dict.get(b"ImageMask")?.as_bool()?),
                        "圖片含有特殊遮罩、圖層或裁切效果，無法安全編輯"
                    );
                    ensure!(
                        dict.get_deref(b"Width", pdf)?.as_i64()? == i64::from(img.width()?)
                            && dict.get_deref(b"Height", pdf)?.as_i64()?
                                == i64::from(img.height()?),
                        "圖片尺寸與來源不符"
                    );
                    selected = Some(i);
                }
                ordinal += 1;
            }
            _ => {}
        }
    }
    ensure!(ordinal == indexes.len(), "無法對應頁面的所有圖片");
    selected.context("無法確認圖片的繪製位置")
}

/// In the original image's local coordinates, concatenate M^-1 × destination.
/// q/Q restore the prior CTM for all subsequent text, paths and images.
fn replacement(matrix: PdfMatrix, dest: PdfRect, key: Vec<u8>) -> Result<[Operation; 4]> {
    let [a, b, c, d, e, f] = [
        matrix.a(),
        matrix.b(),
        matrix.c(),
        matrix.d(),
        matrix.e(),
        matrix.f(),
    ]
    .map(f64::from);
    let [w, h, x, y] = [
        dest.width().value,
        dest.height().value,
        dest.left().value,
        dest.bottom().value,
    ]
    .map(f64::from);
    let det = a * d - b * c;
    let coeff = [
        d * w,
        -b * w,
        -c * h,
        a * h,
        d * (x - e) - c * (y - f),
        a * (y - f) - b * (x - e),
    ]
    .map(|v| (v / det) as f32);
    ensure!(coeff.iter().all(|v| v.is_finite()), "無法確認圖片變換");
    Ok([
        Operation::new("q", vec![]),
        Operation::new("cm", coeff.into_iter().map(Object::Real).collect()),
        Operation::new("Do", vec![Object::Name(key)]),
        Operation::new("Q", vec![]),
    ])
}

pub(super) fn apply(
    source: &[u8],
    index: i32,
    page: &PdfPage<'_>,
    item: Item,
    dest: PdfRect,
    image: RgbaImage,
) -> Result<Vec<u8>> {
    let mut pdf = lopdf::Document::load_mem(source)?;
    let id = pdf
        .page_iter()
        .nth(usize::try_from(index)?)
        .context("找不到圖片所在的頁面")?;
    let mut resources = placed_text::page_resources(&pdf, id)?;
    let mut objects = pdf.get_dict_in_dict(&resources, b"XObject")?.clone();
    let data = pdf.get_page_content_with_limit(id, 16 * 1024 * 1024)?;
    let mut content = Content::decode_strict(&data).context("無法完整讀取頁面繪圖指令")?;
    let pos = locate(&pdf, &resources, &objects, &content.operations, page, item)?;
    // Reuse a name only for one unambiguous invocation in a private
    // dictionary. Forms, patterns and Type 3 fonts can resolve names from
    // an enclosing resource scope. Keep those names intact.
    let previous = content.operations[pos].operands[0].as_name()?;
    let used_once = content
        .operations
        .iter()
        .filter(|op| op.operator == "Do" && op.operands == content.operations[pos].operands)
        .count()
        == 1;
    let plain_resources = objects.iter().all(|(_, entry)| {
        pdf.dereference(entry)
            .ok()
            .and_then(|(_, obj)| obj.as_stream().ok())
            .and_then(|s| s.dict.get(b"Subtype").ok())
            .and_then(|v| v.as_name().ok())
            == Some(b"Image")
    }) && !resources.has(b"Pattern")
        && (!resources.has(b"Font")
            || pdf
                .get_dict_in_dict(&resources, b"Font")?
                .iter()
                .all(|(_, entry)| {
                    matches!(
                        pdf.dereference(entry)
                            .ok()
                            .and_then(|(_, obj)| obj.as_dict().ok())
                            .and_then(|dict| dict.get(b"Subtype").ok())
                            .and_then(|v| v.as_name().ok()),
                        Some(b"Type1" | b"Type0" | b"TrueType")
                    )
                }));
    let key = if used_once && plain_resources && page.annotations().is_empty() {
        previous.to_vec()
    } else {
        (0..=objects.len())
            .map(|n| format!("RDFPicture{n}").into_bytes())
            .find(|name| !objects.has(name))
            .context("找不到可用圖片名稱")?
    };
    let matrix = page.objects().get(item.index)?.matrix()?;
    content
        .operations
        .splice(pos..=pos, replacement(matrix, dest, key.clone())?);
    let encoded = content.encode()?;
    let decoded = Content::decode_strict(&encoded)?;
    let same = |a: &Object, b: &Object| {
        a == b || matches!((a.as_float(),b.as_float()),(Ok(x),Ok(y)) if x==y)
    };
    ensure!(
        decoded.operations.len() == content.operations.len()
            && decoded
                .operations
                .iter()
                .zip(&content.operations)
                .all(|(a, b)| {
                    a.operator == b.operator
                        && a.operands.len() == b.operands.len()
                        && a.operands.iter().zip(&b.operands).all(|(x, y)| same(x, y))
                }),
        "無法完整保留其他頁面內容"
    );
    objects.set(key, add_image(&mut pdf, image)?);
    resources.set("XObject", objects);
    let mut stream = Stream::new(dictionary! {}, encoded);
    stream.compress()?;
    let contents = pdf.add_object(stream);
    let page = pdf.get_dictionary_mut(id)?;
    page.set("Resources", resources);
    page.set("Contents", contents);
    pdf.prune_objects();
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes)?;
    Ok(bytes)
}
