use std::mem::size_of;
use std::ops::RangeInclusive;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use anyhow::{Result, bail, ensure};
use pdfium_render::prelude::*;
use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::Xps::{AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage};
use windows_sys::Win32::UI::Controls::Dialogs::*;

struct Printer(HDC);

impl Drop for Printer {
    fn drop(&mut self) {
        // The dialog gives RDF ownership of the printer device context.
        unsafe { DeleteDC(self.0) };
    }
}

pub fn print(pdf: &PdfDocument<'_>, owner: isize, current: i32, title: &str) -> Result<bool> {
    let pages = pdf.pages().len();
    ensure!(pages > 0, "沒有可列印的頁面");
    let last = u16::try_from(pages).unwrap_or(u16::MAX);
    let current = u16::try_from(current + 1).unwrap_or(last).clamp(1, last);
    let mut dialog = PRINTDLGW {
        lStructSize: size_of::<PRINTDLGW>() as u32,
        hwndOwner: owner as _,
        Flags: PD_RETURNDC | PD_NOSELECTION | PD_HIDEPRINTTOFILE | PD_USEDEVMODECOPIESANDCOLLATE,
        nFromPage: current,
        nToPage: current,
        nMinPage: 1,
        nMaxPage: last,
        nCopies: 1,
        ..Default::default()
    };
    let accepted = unsafe { PrintDlgW(&mut dialog) } != 0;
    let failure = if accepted {
        0
    } else {
        unsafe { CommDlgExtendedError() }
    };
    for handle in [dialog.hDevMode, dialog.hDevNames] {
        if !handle.is_null() {
            unsafe { GlobalFree(handle) };
        }
    }
    let printer = (!dialog.hDC.is_null()).then(|| Printer(dialog.hDC));
    if !accepted {
        ensure!(
            failure == 0,
            "無法開啟 Windows 列印對話方塊（{failure:#x}）"
        );
        return Ok(false);
    }
    let Some(printer) = printer else {
        bail!("Windows 未提供可用的印表機");
    };
    let range = if dialog.Flags & PD_PAGENUMS != 0 {
        let first = i32::from(dialog.nFromPage) - 1;
        let last = i32::from(dialog.nToPage) - 1;
        ensure!(
            first >= 0 && last >= first && last < pages,
            "列印頁碼範圍無效"
        );
        first..=last
    } else {
        0..=pages - 1
    };
    print_pages(pdf, printer.0, range, title, None)?;
    Ok(true)
}

fn print_pages(
    pdf: &PdfDocument<'_>,
    dc: HDC,
    range: RangeInclusive<i32>,
    title: &str,
    output: Option<&Path>,
) -> Result<()> {
    let width = unsafe { GetDeviceCaps(dc, HORZRES as i32) };
    let height = unsafe { GetDeviceCaps(dc, VERTRES as i32) };
    let dpi_x = unsafe { GetDeviceCaps(dc, LOGPIXELSX as i32) };
    let dpi_y = unsafe { GetDeviceCaps(dc, LOGPIXELSY as i32) };
    ensure!(
        width > 0 && height > 0 && dpi_x > 0 && dpi_y > 0,
        "印表機回報了無效的紙張尺寸"
    );
    let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
    let output = output.map(|path| {
        path.as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    });
    let job = DOCINFOW {
        cbSize: size_of::<DOCINFOW>() as i32,
        lpszDocName: title.as_ptr(),
        lpszOutput: output
            .as_ref()
            .map_or(std::ptr::null(), |path| path.as_ptr()),
        ..Default::default()
    };
    ensure!(unsafe { StartDocW(dc, &job) } > 0, "無法啟動列印工作");
    let result = (|| {
        for index in range {
            let page = pdf.pages().get(index)?;
            let image = page
                .render_with_config(
                    &PdfRenderConfig::new()
                        .set_target_width(width.clamp(300, 3600))
                        .set_maximum_height(4800)
                        .render_annotations(true)
                        .render_form_data(true),
                )?
                .as_image()?
                .into_rgba8();
            let (source_width, source_height) = image.dimensions();
            let device_ratio = f64::from(dpi_x) / f64::from(dpi_y);
            let unit_width = f64::from(source_width) * device_ratio;
            let scale =
                (f64::from(width) / unit_width).min(f64::from(height) / f64::from(source_height));
            let dest_width = (unit_width * scale).round() as i32;
            let dest_height = (f64::from(source_height) * scale).round() as i32;
            let mut pixels = image.into_raw();
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            let bitmap = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: source_width as i32,
                    biHeight: -(source_height as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            ensure!(
                unsafe { StartPage(dc) } > 0,
                "無法開始列印第 {} 頁",
                index + 1
            );
            // The buffer is a top-down, 32-bit BGRA bitmap and remains alive for the call.
            let copied = unsafe {
                SetStretchBltMode(dc, HALFTONE);
                SetBrushOrgEx(dc, 0, 0, std::ptr::null_mut());
                StretchDIBits(
                    dc,
                    (width - dest_width) / 2,
                    (height - dest_height) / 2,
                    dest_width,
                    dest_height,
                    0,
                    0,
                    source_width as i32,
                    source_height as i32,
                    pixels.as_ptr().cast(),
                    &bitmap,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                )
            };
            ensure!(
                copied > 0 && unsafe { EndPage(dc) } > 0,
                "無法列印第 {} 頁",
                index + 1
            );
        }
        ensure!(unsafe { EndDoc(dc) } > 0, "無法完成列印工作");
        Ok(())
    })();
    if result.is_err() {
        unsafe { AbortDoc(dc) };
    }
    result
}

#[cfg(test)]
pub fn verify_print(pdf: &PdfDocument<'_>, path: &Path) -> Result<()> {
    let dc = unsafe {
        CreateDCW(
            windows_sys::w!("WINSPOOL"),
            windows_sys::w!("Microsoft Print to PDF"),
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    ensure!(!dc.is_null(), "Microsoft Print to PDF is unavailable");
    let printer = Printer(dc);
    print_pages(pdf, printer.0, 1..=1, "RDF test", Some(path))
}
