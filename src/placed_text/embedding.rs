//! Keep licensing metadata when subsetting a local TrueType face for editable PDFs.
use std::collections::BTreeMap;

use anyhow::{Context, Result, ensure};
use subsetter::GlyphRemapper;
use ttf_parser::{Face, RawFace, Tag};

const OS2: Tag = Tag::from_bytes(b"OS/2");
const NAME: Tag = Tag::from_bytes(b"name");
const HEAD: Tag = Tag::from_bytes(b"head");
const MAGIC: u32 = 0xb1b0_afba;

pub(super) fn allowed(face: &Face<'_>) -> bool {
    // Only installable or editable. Reject ambiguous combinations and even
    // legacy OS/2 tables carrying a no-subsetting or bitmap-only bit.
    face.tables().glyf.is_some()
        && face.tables().os2.is_some()
        && matches!(
            face.raw_face().table(OS2).and_then(|t| t.get(8..10)),
            Some([0, 0 | 8])
        )
}

fn checksum(data: &[u8]) -> u32 {
    data.as_chunks::<4>().0.iter().fold(0u32, |sum, word| {
        sum.wrapping_add(u32::from_be_bytes(*word))
    })
}

pub(super) fn subset(face: &Face<'_>, glyphs: &GlyphRemapper) -> Result<Vec<u8>> {
    ensure!(allowed(face), "Embedding not permitted");
    let source = face.raw_face();
    let bytes = subsetter::subset(source.data, 0, glyphs)?;
    let raw = RawFace::parse(&bytes, 0)?;
    let mut tables = BTreeMap::new();
    for record in raw.table_records {
        tables.insert(record.tag, raw.table(record.tag).context("Invalid subset")?);
    }
    // subsetter drops OS/2 and filters names, including license URLs.
    for tag in [OS2, NAME] {
        tables.insert(tag, source.table(tag).context("Missing font metadata")?);
    }
    let count = u16::try_from(tables.len())?;
    ensure!((1..4096).contains(&count), "Invalid table count");
    let selector = count.ilog2() as u16;
    let range = 16u16 << selector;
    let mut out = bytes[..4].to_vec();
    for value in [count, range, selector, count * 16 - range] {
        out.extend(value.to_be_bytes());
    }
    out.resize(12 + 16 * tables.len(), 0);
    let mut adjustment = None;
    for (index, (tag, data)) in tables.into_iter().enumerate() {
        let offset = out.len();
        out.extend_from_slice(data);
        out.resize(out.len().next_multiple_of(4), 0);
        if tag == HEAD {
            ensure!(data.len() >= 12, "Invalid head");
            out[offset + 8..offset + 12].fill(0);
            adjustment = Some(offset + 8);
        }
        let fields = [
            tag.0,
            checksum(&out[offset..]),
            u32::try_from(offset)?,
            u32::try_from(data.len())?,
        ];
        let start = 12 + index * 16;
        let words = out[start..start + 16].as_chunks_mut::<4>().0;
        for (word, value) in words.iter_mut().zip(fields) {
            word.copy_from_slice(&value.to_be_bytes());
        }
    }
    let pos = adjustment.context("Missing head")?;
    let value = MAGIC.wrapping_sub(checksum(&out));
    out[pos..pos + 4].copy_from_slice(&value.to_be_bytes());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editable_subsets_retain_legal_tables_and_deny_restricted_fonts() {
        let mut data = include_bytes!("../search.ttf").to_vec();
        let offset = RawFace::parse(&data, 0)
            .unwrap()
            .table_records
            .into_iter()
            .find(|r| r.tag == OS2)
            .unwrap()
            .offset as usize
            + 8;
        let mut glyphs = GlyphRemapper::new();
        glyphs.remap(1);
        for flags in [0u16, 8, 2, 4, 12, 0x108, 0x208] {
            data[offset..offset + 2].copy_from_slice(&flags.to_be_bytes());
            let face = Face::parse(&data, 0).unwrap();
            let result = subset(&face, &glyphs);
            if matches!(flags, 0 | 8) {
                let font = result.unwrap();
                let parsed = Face::parse(&font, 0).unwrap();
                assert_eq!(checksum(&font), MAGIC);
                for tag in [NAME, OS2] {
                    assert_eq!(parsed.raw_face().table(tag), face.raw_face().table(tag));
                }
            } else {
                assert!(result.is_err());
            }
        }
    }
}
