use std::ffi::{c_int, c_ulong, c_void};
use std::mem::MaybeUninit;
pub(crate) mod visual_marks;

use anyhow::{Result, ensure};
use pdfium_render::prelude::{Pdfium, PdfiumLibraryBindings, PdfiumLibraryBindingsAccessor};

// PDFium's FPDF_FILEWRITE version 1, followed by the callback's private state.
#[repr(C)]
struct FileWrite {
    version: c_int,
    write_block: unsafe extern "C" fn(*mut Self, *const c_void, c_ulong) -> c_int,
}

#[repr(C)]
struct PdfOutput {
    header: FileWrite,
    bytes: Vec<u8>,
    limit: usize,
}

unsafe extern "C" fn write_block(
    output: *mut FileWrite,
    data: *const c_void,
    size: c_ulong,
) -> c_int {
    if size == 0 {
        return 1;
    }
    if output.is_null() || data.is_null() {
        return 0;
    }
    // PDFium calls this synchronously with our output pointer and a readable buffer.
    let output = unsafe { &mut *output.cast::<PdfOutput>() };
    let size = size as usize;
    if size > output.limit.saturating_sub(output.bytes.len())
        || output.bytes.try_reserve(size).is_err()
    {
        return 0;
    }
    // The successful reservation also bounds the length passed to from_raw_parts.
    output
        .bytes
        .extend_from_slice(unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size) });
    1
}

/// Read flags from just this page without reserializing and parsing all
/// content streams. The wrapper's LockedContents bit is off by one.
pub struct AnnotationStyle {
    pub flags: i32,
    pub color: Option<crate::review::Rgb>,
}

pub fn annotation_styles(
    engine: &Pdfium,
    source: &[u8],
    index: i32,
    count: usize,
) -> Option<Vec<AnnotationStyle>> {
    let expected = i32::try_from(count).ok()?;
    let mut flags = Vec::with_capacity(count);
    let bindings = engine.bindings();
    // SAFETY: the source is borrowed for the life of this temporary read-only
    // document, and every opened handle is closed before closing its parent.
    unsafe {
        let document = bindings.FPDF_LoadMemDocument64(source, None);
        if document.is_null() {
            return None;
        }
        let page = bindings.FPDF_LoadPage(document, index);
        if !page.is_null() {
            if bindings.FPDFPage_GetAnnotCount(page) == expected {
                for slot in 0..expected {
                    let annotation = bindings.FPDFPage_GetAnnot(page, slot);
                    if annotation.is_null() {
                        break;
                    }
                    let value = bindings.FPDFAnnot_GetFlags(annotation);
                    let (mut r, mut g, mut b, mut a) = (0, 0, 0, 0);
                    let read = if bindings
                        .FPDFAnnot_GetColor(annotation, 0, &mut r, &mut g, &mut b, &mut a)
                        != 0
                    {
                        true
                    } else if bindings.FPDFAnnot_GetObjectCount(annotation) > 0 {
                        let path = bindings.FPDFAnnot_GetObject(annotation, 0);
                        // /Text and /Highlight paint the fill. Never treat an
                        // annotation handle itself as a path handle.
                        !path.is_null()
                            && if matches!(bindings.FPDFAnnot_GetSubtype(annotation), 1 | 9) {
                                bindings
                                    .FPDFPageObj_GetFillColor(path, &mut r, &mut g, &mut b, &mut a)
                                    != 0
                            } else {
                                bindings.FPDFPageObj_GetStrokeColor(
                                    path, &mut r, &mut g, &mut b, &mut a,
                                ) != 0
                            }
                    } else {
                        false
                    };
                    bindings.FPDFPage_CloseAnnot(annotation);
                    if value < 0 {
                        break;
                    }
                    flags.push(AnnotationStyle {
                        flags: value,
                        color: read.then_some([r as u8, g as u8, b as u8]),
                    });
                }
            }
            bindings.FPDF_ClosePage(page);
        }
        bindings.FPDF_CloseDocument(document);
    }
    (flags.len() == count).then_some(flags)
}

pub fn move_pages(
    engine: &Pdfium,
    source: &[u8],
    from: &[i32],
    to: i32,
    limit: usize,
) -> Result<Vec<u8>> {
    ensure!(
        !from.is_empty() && from.windows(2).all(|w| w[0] < w[1]),
        "所選頁面順序無效"
    );
    let len = i32::try_from(from.len())?;
    rewrite(
        engine,
        source,
        limit,
        "無法移動所選頁面",
        |bindings, document| {
            // SAFETY: the handle belongs to this working copy. The ordered
            // slice stays live for this single, synchronous PDFium call.
            unsafe {
                let count = bindings.FPDF_GetPageCount(document.cast());
                from[0] >= 0
                    && from[from.len() - 1] < count
                    && (0..=count - len).contains(&to)
                    && bindings.FPDF_MovePages(document.cast(), from.as_ptr(), len as c_ulong, to)
                        != 0
                    && bindings.FPDF_GetPageCount(document.cast()) == count
            }
        },
    )
}

#[repr(C)]
pub struct InkPoint {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
struct InkBounds {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

pub fn add_ink(
    engine: &Pdfium,
    source: &[u8],
    page_index: i32,
    points: &[InkPoint],
    color: crate::review::Rgb,
    limit: usize,
) -> Result<Vec<u8>> {
    ensure!(points.len() > 1, "請拖曳繪製筆跡");
    let mut bounds = InkBounds {
        left: points[0].x,
        right: points[0].x,
        bottom: points[0].y,
        top: points[0].y,
    };
    for point in points {
        bounds.left = bounds.left.min(point.x);
        bounds.right = bounds.right.max(point.x);
        bounds.bottom = bounds.bottom.min(point.y);
        bounds.top = bounds.top.max(point.y);
    }
    let [red, green, blue] = color.map(u32::from);
    const STROKE: f32 = 2.0;
    bounds.left -= STROKE;
    bounds.right += STROKE;
    bounds.bottom -= STROKE;
    bounds.top += STROKE;
    rewrite(
        engine,
        source,
        limit,
        "無法儲存手寫筆跡",
        |bindings, document| {
            // PDFium's FS_POINTF and FS_RECTF layouts match the repr(C) records above.
            // The annotation and page handles are closed before the document is saved.
            unsafe {
                const INK_SUBTYPE: i32 = 15;
                const STROKE_COLOR: u32 = 0;
                let page = bindings.FPDF_LoadPage(document.cast(), page_index);
                if page.is_null() {
                    return false;
                }
                let annotation = bindings.FPDFPage_CreateAnnot(page, INK_SUBTYPE);
                let mut success = false;
                if !annotation.is_null() {
                    success = bindings
                        .FPDFAnnot_SetRect(annotation, std::ptr::from_ref(&bounds).cast())
                        != 0
                        && bindings.FPDFAnnot_SetColor(
                            annotation,
                            STROKE_COLOR,
                            red,
                            green,
                            blue,
                            255,
                        ) != 0
                        && bindings.FPDFAnnot_SetBorder(annotation, 0.0, 0.0, STROKE) != 0
                        && bindings.FPDFAnnot_AddInkStroke(
                            annotation,
                            points.as_ptr().cast(),
                            points.len(),
                        ) >= 0;
                    bindings.FPDFPage_CloseAnnot(annotation);
                }
                bindings.FPDF_ClosePage(page);
                success
            }
        },
    )
}

pub enum FormAction<'a> {
    Text(&'a str),
    EditableChoice(&'a str),
    Toggle,
    Options(Vec<(i32, bool)>),
}

pub fn fill_form(
    engine: &Pdfium,
    source: &[u8],
    page_index: i32,
    widget_index: i32,
    point: (f64, f64),
    action: FormAction<'_>,
    limit: usize,
) -> Result<(Vec<u8>, bool)> {
    let mut update_appearance = false;
    let bytes = rewrite(
        engine,
        source,
        limit,
        "無法填寫此 PDF 表單欄位",
        |bindings, document| {
            // Version 1 uses the base AcroForm callbacks. All callbacks and the JavaScript
            // platform are null. PDFium borrows this record until the form environment exits.
            unsafe {
                let mut info = MaybeUninit::zeroed();
                // FPDF_FORMFILLINFO starts with the C int version field.
                std::ptr::from_mut(&mut info).cast::<c_int>().write(1);
                let form =
                    bindings.FPDFDOC_InitFormFillEnvironment(document.cast(), info.as_mut_ptr());
                if form.is_null() {
                    return false;
                }
                let page = bindings.FPDF_LoadPage(document.cast(), page_index);
                let mut success = false;
                if !page.is_null() {
                    bindings.FORM_OnAfterLoadPage(page, form);
                    let (x, y) = point;
                    if bindings.FORM_OnFocus(form, page, 0, x, y) != 0 {
                        let mut focused_page = -1;
                        let mut annotation = std::ptr::null_mut();
                        if bindings.FORM_GetFocusedAnnot(form, &mut focused_page, &mut annotation)
                            != 0
                            && !annotation.is_null()
                        {
                            if focused_page == page_index
                                && bindings.FPDFPage_GetAnnotIndex(page, annotation) == widget_index
                            {
                                // Imported forms keep their own appearance generator.
                                // Check while the verified widget handle is still live.
                                update_appearance = !matches!(action, FormAction::Toggle)
                                    && bindings.FPDFAnnot_HasKey(annotation, "RDFLayout") != 0;
                                success = match &action {
                                    FormAction::Text(text) => {
                                        let text: Vec<_> = text.encode_utf16().chain([0]).collect();
                                        if bindings.FORM_SelectAllText(form, page) != 0 {
                                            bindings.FORM_ReplaceSelection(
                                                form,
                                                page,
                                                text.as_ptr(),
                                            );
                                            true
                                        } else {
                                            false
                                        }
                                    }
                                    FormAction::EditableChoice(text) => {
                                        // Typing clears the old option selection in an editable combo.
                                        bindings.FORM_SelectAllText(form, page) != 0
                                            && if text.is_empty() {
                                                bindings.FORM_OnKeyDown(form, page, 0x2e, 0) != 0
                                            } else {
                                                text.encode_utf16().all(|unit| {
                                                    bindings.FORM_OnChar(
                                                        form,
                                                        page,
                                                        i32::from(unit),
                                                        0,
                                                    ) != 0
                                                })
                                            }
                                    }
                                    FormAction::Toggle => {
                                        bindings.FORM_OnLButtonDown(form, page, 0, x, y) != 0
                                            && bindings.FORM_OnLButtonUp(form, page, 0, x, y) != 0
                                    }
                                    FormAction::Options(changes) => {
                                        changes.iter().all(|&(index, selected)| {
                                            bindings.FORM_SetIndexSelected(
                                                form,
                                                page,
                                                index,
                                                i32::from(selected),
                                            ) != 0
                                        })
                                    }
                                };
                            }
                            bindings.FPDFPage_CloseAnnot(annotation);
                        }
                        success &= bindings.FORM_ForceToKillFocus(form) != 0;
                    }
                    bindings.FORM_OnBeforeClosePage(page, form);
                    bindings.FPDF_ClosePage(page);
                }
                bindings.FPDFDOC_ExitFormFillEnvironment(form);
                success
            }
        },
    )?;
    Ok((bytes, update_appearance))
}

fn rewrite(
    engine: &Pdfium,
    source: &[u8],
    limit: usize,
    edit_error: &str,
    edit: impl FnOnce(&dyn PdfiumLibraryBindings, *mut c_void) -> bool,
) -> Result<Vec<u8>> {
    let bindings = engine.bindings();
    let mut output = PdfOutput {
        header: FileWrite {
            version: 1,
            write_block,
        },
        bytes: Vec::new(),
        limit,
    };
    // Load an independent copy. Its input and output buffers live across the native calls.
    // A failed mutation can leave this copy indeterminate, so close it without adopting it.
    let document = unsafe { bindings.FPDF_LoadMemDocument64(source, None) };
    ensure!(!document.is_null(), "無法載入編輯所需的 PDF 副本");
    let updated = edit(bindings, document.cast());
    let saved = unsafe {
        let saved = updated
            && bindings.FPDF_SaveAsCopy(document, std::ptr::from_mut(&mut output.header).cast(), 0)
                != 0;
        bindings.FPDF_CloseDocument(document);
        saved
    };
    ensure!(updated, "{edit_error}");
    ensure!(saved && !output.bytes.is_empty(), "無法儲存編輯後的 PDF");
    Ok(output.bytes)
}
