mod layout;
mod render;
#[cfg(test)]
mod tests;
use crate::job::Job;
use eframe::egui::{Pos2, Rect, Vec2, vec2};
use layout::Plan;
pub(crate) use layout::{Mode, Settings, Sides};
use render::{Block, Frame, page_size};
pub(crate) use render::{Preview, preview};
use std::mem::size_of;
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
    dialog(pdf, owner, current, title, None, &Job::default())
}

pub(crate) fn print_layout(
    pdf: &PdfDocument<'_>,
    owner: isize,
    title: &str,
    settings: &Settings,
    job: &Job,
) -> Result<bool> {
    let plan = Plan::new(*settings, pdf.pages().len(), job, |index| {
        page_size(pdf, index)
    })?;
    dialog(pdf, owner, settings.first, title, Some(plan), job)
}

fn dialog(
    pdf: &PdfDocument<'_>,
    owner: isize,
    current: i32,
    title: &str,
    layout: Option<Plan>,
    job: &Job,
) -> Result<bool> {
    job.check()?;
    let pages = pdf.pages().len();
    ensure!(pages > 0, "沒有可列印的頁面");
    let last = u16::try_from(pages).unwrap_or(u16::MAX);
    let current = u16::try_from(current.saturating_add(1))
        .unwrap_or(last)
        .clamp(1, last);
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
    // A custom layout already owns page selection and sheet order. A
    // second range in PrintDlg would invalidate the preview and booklet.
    if layout.is_some() {
        dialog.Flags |= PD_NOPAGENUMS;
    }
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
    let range = if layout.is_none() && dialog.Flags & PD_PAGENUMS != 0 {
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
    job.check()?;
    let device = Device::read(printer.0)?;
    let (plan, frame) = if let Some(plan) = layout {
        let frame = device.frame(&plan)?;
        (plan, frame)
    } else {
        device.ordinary(*range.start(), *range.end())
    };
    print_pages(pdf, printer.0, &plan, &frame, title, None, job)?;
    Ok(true)
}

/// Windows reports printable pixels, physical pixels and the device
/// origin separately. Account for asymmetric margins and non-square dots.
struct Device {
    area: Vec2,
    paper: Vec2,
    offset: Vec2,
    dpi: Vec2,
}

impl Device {
    fn read(dc: HDC) -> Result<Self> {
        let pair = |x, y| unsafe {
            vec2(
                GetDeviceCaps(dc, x as i32) as f32,
                GetDeviceCaps(dc, y as i32) as f32,
            )
        };
        let area = pair(HORZRES, VERTRES);
        let dpi = pair(LOGPIXELSX, LOGPIXELSY);
        ensure!(
            area.min_elem() > 0. && dpi.min_elem() > 0.,
            "印表機回報了無效的紙張尺寸"
        );
        let paper = pair(PHYSICALWIDTH, PHYSICALHEIGHT).max(area);
        let offset = pair(PHYSICALOFFSETX, PHYSICALOFFSETY).clamp(Vec2::ZERO, paper - area);
        Ok(Self {
            area,
            paper,
            dpi,
            offset,
        })
    }

    fn ordinary(&self, first: i32, last: i32) -> (Plan, Frame) {
        (
            Plan::ordinary(first, last, self.area * 72. / self.dpi),
            Frame {
                paper: Rect::from_min_size(Pos2::ZERO, self.area),
                rotated: false,
            },
        )
    }

    fn frame(&self, plan: &Plan) -> Result<Frame> {
        let points = self.paper * 72. / self.dpi;
        let rotated = (plan.sheet.x > plan.sheet.y) != (points.x > points.y);
        let orient = |size: Vec2| if rotated { vec2(size.y, size.x) } else { size };
        let sheet = orient(plan.sheet) * self.dpi / 72.;
        let content = orient(plan.content.size()) * self.dpi / 72.;
        let scale = if matches!(plan.mode, Mode::Poster { .. }) {
            // Never change the requested poster scale or physical overlap.
            // Reject incompatible paper before StartDoc rather than clipping.
            ensure!(
                (content - self.area).max_elem() <= 0.5,
                "印表機可列印範圍不足。請選擇相符紙張或增加海報留白。"
            );
            1.
        } else {
            (self.paper / sheet)
                .min_elem()
                .min((self.area / content).min_elem())
        };
        let half = (content * scale).min(self.area) * 0.5;
        let centre = (self.paper * 0.5 - self.offset).clamp(half, self.area - half);
        Ok(Frame {
            paper: Rect::from_center_size(centre.to_pos2(), sheet * scale),
            rotated,
        })
    }
}

fn print_pages(
    pdf: &PdfDocument<'_>,
    dc: HDC,
    plan: &Plan,
    frame: &Frame,
    title: &str,
    output: Option<&Path>,
    job: &Job,
) -> Result<()> {
    job.check()?;
    let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
    let output = output.map(|path| {
        path.as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    });
    let info = DOCINFOW {
        cbSize: size_of::<DOCINFOW>() as i32,
        lpszDocName: title.as_ptr(),
        lpszOutput: output
            .as_ref()
            .map_or(std::ptr::null(), |path| path.as_ptr()),
        ..Default::default()
    };
    ensure!(unsafe { StartDocW(dc, &info) } > 0, "無法啟動列印工作");
    let result = (|| {
        for index in 0..plan.count {
            job.start_page(index as i32)?;
            let side = plan.side(index, |i| page_size(pdf, i))?;
            ensure!(
                unsafe { StartPage(dc) } > 0,
                "無法開始列印第 {} 面",
                index + 1
            );
            if side.items.is_empty() {
                // Some printer drivers skip a completely empty side. Force a
                // white mark to retain the physical back of a padded booklet.
                ensure!(
                    unsafe { PatBlt(dc, 0, 0, 1, 1, WHITENESS) } != 0,
                    "無法保留書冊空白面"
                );
            }
            for item in side.items {
                job.check()?;
                let block = frame.render(pdf, plan, item)?;
                job.check()?;
                draw_block(dc, block)?;
            }
            job.check()?;
            ensure!(unsafe { EndPage(dc) } > 0, "無法列印第 {} 面", index + 1);
        }
        job.check()?;
        ensure!(unsafe { EndDoc(dc) } > 0, "無法完成列印工作");
        Ok(())
    })();
    if result.is_err() {
        unsafe { AbortDoc(dc) };
    }
    result
}

fn draw_block(dc: HDC, mut block: Block) -> Result<()> {
    let area = block.destination;
    let [w, h] = block.image.size;
    let pixels = block.image.as_raw_mut();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let bitmap = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    // The top-down BGRA buffer lives for the entire synchronous call.
    let copied = unsafe {
        SetStretchBltMode(dc, HALFTONE);
        SetBrushOrgEx(dc, 0, 0, std::ptr::null_mut());
        StretchDIBits(
            dc,
            area.min.x as i32,
            area.min.y as i32,
            area.width() as i32,
            area.height() as i32,
            0,
            0,
            w as i32,
            h as i32,
            pixels.as_ptr().cast(),
            &bitmap,
            DIB_RGB_COLORS,
            SRCCOPY,
        )
    };
    ensure!(copied > 0, "無法列印頁面圖像");
    Ok(())
}

#[cfg(test)]
fn test_printer() -> Result<Printer> {
    let dc = unsafe {
        CreateDCW(
            windows_sys::w!("WINSPOOL"),
            windows_sys::w!("Microsoft Print to PDF"),
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    ensure!(!dc.is_null(), "Microsoft Print to PDF is unavailable");
    Ok(Printer(dc))
}

#[cfg(test)]
pub(crate) fn verify_layout(pdf: &PdfDocument<'_>, settings: Settings, path: &Path) -> Result<()> {
    let job = Job::default();
    let plan = Plan::new(settings, pdf.pages().len(), &job, |page| {
        page_size(pdf, page)
    })?;
    let printer = test_printer()?;
    let frame = Device::read(printer.0)?.frame(&plan)?;
    print_pages(
        pdf,
        printer.0,
        &plan,
        &frame,
        "RDF layout test",
        Some(path),
        &job,
    )
}

#[cfg(test)]
pub fn verify_print(pdf: &PdfDocument<'_>, path: &Path) -> Result<()> {
    let printer = test_printer()?;
    let (plan, frame) = Device::read(printer.0)?.ordinary(1, 1);
    print_pages(
        pdf,
        printer.0,
        &plan,
        &frame,
        "RDF test",
        Some(path),
        &Job::default(),
    )
}
