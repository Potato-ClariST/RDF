//! A PDF marked-content tag travels with each Fill & Sign image even after a
//! transform and reopen. Never infer ownership from image size or position.
use super::*;
use pdfium_render::prelude::PdfRect;

const TAG: &str = "RDFFillAndSign";
const IMAGE_TYPE: i32 = 3;

/// Attach the tag before inserting the object. The high-level wrapper does
/// not expose object marks. Use one bounded rewrite, as for ink and fields.
pub(crate) fn insert(
    engine: &Pdfium,
    source: &[u8],
    index: i32,
    bounds: PdfRect,
    mut image: image::RgbaImage,
    limit: usize,
) -> Result<Vec<u8>> {
    let (w, h) = (
        i32::try_from(image.width())?,
        i32::try_from(image.height())?,
    );
    ensure!(w > 0 && h > 0 && w.max(h) <= 1400, "簽名圖像大小無效");
    for p in image.pixels_mut() {
        p.0.swap(0, 2);
    }
    let result = rewrite(
        engine,
        source,
        limit,
        "無法加入頁面標記",
        |bindings, document| {
            // SAFETY: BGRA is packed, four bytes per pixel. The image buffer lives
            // until rewrite finishes. Page ownership transfers on insertion only.
            unsafe {
                const BGRA: i32 = 4;
                let page = bindings.FPDF_LoadPage(document.cast(), index);
                if page.is_null() {
                    return false;
                }
                let object = bindings.FPDFPageObj_NewImageObj(document.cast());
                let bitmap =
                    bindings.FPDFBitmap_CreateEx(w, h, BGRA, image.as_mut_ptr().cast(), w * 4);
                // FS_MATRIX consists of six consecutive floats (a,b,c,d,e,f).
                let matrix = [
                    bounds.width().value,
                    0.,
                    0.,
                    bounds.height().value,
                    bounds.left().value,
                    bounds.bottom().value,
                ];
                let ok = !object.is_null()
                    && !bitmap.is_null()
                    && bindings.FPDFImageObj_SetBitmap(std::ptr::null_mut(), 0, object, bitmap)
                        != 0
                    && bindings.FPDFPageObj_SetMatrix(object, matrix.as_ptr().cast()) != 0
                    && !bindings.FPDFPageObj_AddMark(object, TAG).is_null();
                let generated = if ok {
                    bindings.FPDFPage_InsertObject(page, object);
                    bindings.FPDFPage_GenerateContent(page) != 0
                } else {
                    if !object.is_null() {
                        bindings.FPDFPageObj_Destroy(object);
                    }
                    false
                };
                if !bitmap.is_null() {
                    bindings.FPDFBitmap_Destroy(bitmap);
                }
                bindings.FPDF_ClosePage(page);
                generated
            }
        },
    );
    use zeroize::Zeroize;
    image.as_mut().zeroize();
    result
}

/// Only inspect candidates already overlapping hidden OCR text. Missing
/// sources, stale object counts, malformed tags and ordinary images all
/// retain the original scan protection.
pub(crate) fn tagged(
    engine: &Pdfium,
    source: &[u8],
    index: i32,
    expected: usize,
    candidates: &[usize],
) -> Vec<usize> {
    matching_images(engine, source, index, expected, candidates, true)
}

/// Replacing an image creates a new object. Only permit unmarked images to
/// avoid discarding signatures, accessibility tags or optional content.
pub(crate) fn unmarked(
    engine: &Pdfium,
    source: &[u8],
    index: i32,
    expected: usize,
    candidate: usize,
) -> bool {
    matching_images(engine, source, index, expected, &[candidate], false) == [candidate]
}

fn matching_images(
    engine: &Pdfium,
    source: &[u8],
    index: i32,
    expected: usize,
    candidates: &[usize],
    visual_mark: bool,
) -> Vec<usize> {
    if candidates.is_empty() {
        return Vec::new();
    }
    let bindings = engine.bindings();
    let mut matched = Vec::new();
    // SAFETY: the source outlives the temporary native document. Object and
    // mark handles remain borrowed until the page closes. Buffer lengths
    // passed to FPDFPageObjMark_GetName are in bytes, including the NUL.
    unsafe {
        let doc = bindings.FPDF_LoadMemDocument64(source, None);
        if doc.is_null() {
            return matched;
        }
        let page = bindings.FPDF_LoadPage(doc, index);
        if !page.is_null() {
            if usize::try_from(bindings.FPDFPage_CountObjects(page)).ok() == Some(expected) {
                for &i in candidates.iter().filter(|i| **i < expected) {
                    let object = bindings.FPDFPage_GetObject(page, i as i32);
                    if object.is_null() || bindings.FPDFPageObj_GetType(object) != IMAGE_TYPE {
                        continue;
                    }
                    let marks = bindings.FPDFPageObj_CountMarks(object);
                    if !visual_mark {
                        if marks == 0 {
                            matched.push(i);
                        }
                        continue;
                    }
                    if marks != 1 {
                        continue;
                    }
                    let mark = bindings.FPDFPageObj_GetMark(object, 0);
                    let mut buffer = [0u16; TAG.len() + 1];
                    let mut bytes = 0;
                    let capacity = std::mem::size_of_val(&buffer) as c_ulong;
                    if !mark.is_null()
                        && bindings.FPDFPageObjMark_GetName(
                            mark,
                            buffer.as_mut_ptr(),
                            capacity,
                            &mut bytes,
                        ) != 0
                        && bytes == capacity
                        && buffer.into_iter().eq(TAG.encode_utf16().chain([0]))
                    {
                        matched.push(i);
                    }
                }
            }
            bindings.FPDF_ClosePage(page);
        }
        bindings.FPDF_CloseDocument(doc);
    }
    matched
}
