//! Detached PDF signatures. Verification always uses the original file bytes,
//! never a PDF reserialized by a renderer.
mod native;

use anyhow::{Context, Result, ensure};
use lopdf::{Document, Object, StringFormat, dictionary};
use pdfium_render::prelude::PdfDocument;
use std::path::Path;
use zeroize::Zeroizing;

const RESERVED: usize = 32768;
const MARKER: &[u8] = b"1111111111 2222222222 3333333333";

pub use native::{Chain, Evidence, Identity, Revocation};

#[derive(Debug)]
pub struct Report {
    pub identity: Option<Identity>,
    pub complete: bool,
    pub message: String,
    pub revision: Option<Revision>,
}

#[derive(Debug)]
pub struct Revision {
    pub format: String,
    pub covered: usize,
    pub total: usize,
    pub xref: usize,
    pub newer: bool,
}

fn failed(message: impl Into<String>) -> Report {
    Report {
        identity: None,
        complete: false,
        message: message.into(),
        revision: None,
    }
}

fn date() -> String {
    // SAFETY: GetSystemTime writes an initialized UTC SYSTEMTIME.
    let mut t = Default::default();
    unsafe { windows_sys::Win32::System::SystemInformation::GetSystemTime(&mut t) };
    format!(
        "D:{:04}{:02}{:02}{:02}{:02}{:02}Z",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

fn placeholder(source: &[u8]) -> Result<Vec<u8>> {
    let mut pdf = Document::load_mem(source)?;
    ensure!(
        !pdf.is_encrypted() && pdf.encryption_state.is_none(),
        "不支援簽署受保護文件"
    );
    let root = pdf.trailer.get(b"Root")?.as_reference()?;
    let catalog = pdf.get_dictionary(root)?;
    let mut form = if catalog.has(b"AcroForm") {
        catalog.get_deref(b"AcroForm", &pdf)?.as_dict()?.clone()
    } else {
        dictionary! {}
    };
    ensure!(!form.has(b"XFA"), "不支援簽署 XFA 表單");
    let mut fields = if form.has(b"Fields") {
        form.get_deref(b"Fields", &pdf)?.as_array()?.clone()
    } else {
        Vec::new()
    };
    let first = pdf.page_iter().next().context("文件沒有頁面")?;
    let page = pdf.get_dictionary(first)?;
    let mut annots = if page.has(b"Annots") {
        page.get_deref(b"Annots", &pdf)?.as_array()?.clone()
    } else {
        Vec::new()
    };
    let mut placeholder = vec![0; RESERVED];
    placeholder[..20].fill(0x37);
    let signature = pdf.add_object(dictionary! {
        "Type" => "Sig", "Filter" => "Adobe.PPKLite", "SubFilter" => "adbe.pkcs7.detached",
        "M" => Object::string_literal(date()),
        "ByteRange" => vec![0.into(), 1111111111_i64.into(), 2222222222_i64.into(), 3333333333_i64.into()],
        "Contents" => Object::String(placeholder, StringFormat::Hexadecimal),
    });
    let field = pdf.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Widget", "FT" => "Sig", "F" => 132,
        "T" => Object::string_literal(format!("RDFSignature{}", signature.0)),
        "V" => signature, "P" => first,
        "Rect" => vec![Object::Integer(0); 4],
    });
    annots.push(field.into());
    fields.push(field.into());
    form.set("SigFlags", 3);
    form.set("Fields", fields);
    let form = pdf.add_object(form);
    pdf.get_dictionary_mut(root)?.set("AcroForm", form);
    pdf.get_dictionary_mut(first)?.set("Annots", annots);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes)?;
    Ok(bytes)
}

fn unique(bytes: &[u8], needle: &[u8]) -> Result<usize> {
    let mut hits = bytes
        .windows(needle.len())
        .enumerate()
        .filter(|(_, s)| *s == needle);
    let (index, _) = hits.next().context("找不到簽章欄位")?;
    ensure!(hits.next().is_none(), "簽章欄位不明確");
    Ok(index)
}

pub fn sign(source: &[u8], certificate: &Path, password: &str) -> Result<Vec<u8>> {
    ensure!(
        std::fs::metadata(certificate)?.len() <= 8 * 1024 * 1024,
        "憑證檔案過大"
    );
    let mut pfx = Zeroizing::new(std::fs::read(certificate).context("無法開啟憑證檔案")?);
    let mut bytes = placeholder(source)?;
    let range = unique(&bytes, MARKER)?;
    let start = unique(&bytes, b"<3737373737373737373737373737373737373737")?;
    let end = start + RESERVED * 2 + 2;
    ensure!(
        bytes.get(end - 1) == Some(&b'>') && range < start,
        "簽章欄位尺寸不符"
    );
    let tail = bytes.len() - end;
    let values = format!("{start:10} {end:10} {tail:10}");
    ensure!(values.len() == MARKER.len(), "超過單一簽章可處理的檔案大小");
    bytes[range..range + MARKER.len()].copy_from_slice(values.as_bytes());
    let cms = native::sign([&bytes[..start], &bytes[end..]], &mut pfx, password)?;
    let out = &mut bytes[start + 1..end - 1];
    out.fill(b'0');
    const HEX: &[u8] = b"0123456789ABCDEF";
    for (dest, byte) in out.as_chunks_mut::<2>().0.iter_mut().zip(cms) {
        dest[0] = HEX[(byte >> 4) as usize];
        dest[1] = HEX[(byte & 15) as usize];
    }
    Ok(bytes)
}

// The only excluded bytes must be the actual, hex-encoded Contents string.
// Allow PDF whitespace inside it, but no other unsigned data or unchecked offsets.
fn check_gap(gap: &[u8], contents: &[u8]) -> Result<()> {
    let inner = gap
        .strip_prefix(b"<")
        .and_then(|s| s.strip_suffix(b">"))
        .context("簽章格式不符")?;
    let mut digits = inner
        .iter()
        .filter(|b| !b.is_ascii_whitespace())
        .map(|b| (*b as char).to_digit(16));
    for &byte in contents {
        ensure!(
            digits.next() == Some(Some((byte >> 4) as u32))
                && digits.next() == Some(Some((byte & 15) as u32)),
            "簽章欄位不符"
        );
    }
    ensure!(digits.next().is_none(), "簽章範圍異常");
    Ok(())
}

// Separate the DER CMS sequence from the PDF's zero-filled reserved capacity.
fn unpad(bytes: &[u8]) -> Result<&[u8]> {
    ensure!(bytes.first() == Some(&0x30), "不支援此簽章格式");
    let size = *bytes.get(1).context("缺少簽章資料")? as usize;
    let end = if size < 128 {
        2 + size
    } else {
        let n = size & 127;
        ensure!((1..=4).contains(&n) && bytes.len() >= n + 2, "簽章長度錯誤");
        let mut len = 0usize;
        for &byte in &bytes[2..n + 2] {
            len = len * 256 + byte as usize;
        }
        len.checked_add(n + 2).context("簽章長度錯誤")?
    };
    ensure!(
        end <= bytes.len() && bytes[end..].iter().all(|&b| b == 0),
        "簽章長度錯誤"
    );
    Ok(&bytes[..end])
}

fn verify_one(
    source: &[u8],
    doc: &Document,
    contents: &[u8],
    policy: &native::Policy,
) -> Result<Report> {
    let (revision, parts) = revision::inspect(source, doc, contents)?;
    let format = revision.format.as_str();
    let identity = match format {
        "adbe.pkcs7.detached" | "ETSI.CAdES.detached" => {
            native::verify(parts, unpad(contents)?, policy)
        }
        "ETSI.RFC3161" => native::document_stamp(parts, unpad(contents)?, policy),
        _ => Err(anyhow::anyhow!("尚未支援這種簽章格式")),
    };
    let complete = revision.covered == revision.total;
    let mut report = match identity {
        Ok(identity) => {
            let message = if !complete {
                if revision.newer {
                    "簽署版本完整，後續版本未受此簽章涵蓋"
                } else {
                    "簽署版本完整，檔尾有未簽署資料"
                }
            } else if format == "ETSI.RFC3161" {
                "文件時間戳與內容吻合"
            } else {
                "簽署內容完整"
            };
            Report {
                identity: Some(identity),
                complete,
                message: message.into(),
                revision: None,
            }
        }
        Err(error) => failed(error.to_string()),
    };
    report.revision = Some(revision);
    Ok(report)
}

mod revision;
#[cfg(test)]
pub(crate) mod verification;

pub fn inspect(source: &[u8], pdf: &PdfDocument<'_>) -> Vec<Report> {
    let Ok(doc) = Document::load_mem(source) else {
        return vec![failed("無法讀取簽章資料")];
    };
    let policy = native::Policy::default();
    const MAX: usize = 64;
    let mut reports = pdf
        .signatures()
        .iter()
        .take(MAX)
        .map(|s| {
            verify_one(source, &doc, &s.bytes(), &policy).unwrap_or_else(|e| failed(e.to_string()))
        })
        .collect::<Vec<_>>();
    reports.sort_by_key(|r| r.revision.as_ref().map_or(usize::MAX, |r| r.covered));
    if pdf.signatures().len() as usize > MAX {
        reports.push(failed("超過 64 個簽章，其餘未檢查"))
    }
    reports
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_gap_must_only_contain_the_signature() {
        assert!(check_gap(b"<30 af 01>", &[0x30, 0xaf, 1]).is_ok());
        for bad in [
            b"<30af01>extra".as_slice(),
            b"<30ff01>",
            b"<30af0100>",
            b"<30af>",
        ] {
            assert!(check_gap(bad, &[0x30, 0xaf, 1]).is_err());
        }
        assert!(unpad(&[0x30, 0x84, 1]).is_err());
        assert!(unpad(&[0x30, 1, 0, 2]).is_err());
        assert_eq!(unpad(&[0x30, 1, 3, 0, 0]).unwrap(), &[0x30, 1, 3]);
    }
}
