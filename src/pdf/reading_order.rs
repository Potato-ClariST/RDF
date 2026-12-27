//! Keep the same glyph indices for selection, clipboard text and annotations.
use pdfium_render::prelude::*;
use std::collections::HashMap;

pub(crate) fn characters<'a>(
    page: &PdfPage<'_>,
    chars: &PdfPageTextChars<'a>,
) -> impl Iterator<Item = (char, PdfPageTextChar<'a>)> {
    let order = scan_order(page, chars);
    (0..chars.len()).filter_map(move |i| {
        let glyph = chars
            .get(order.as_ref().map_or(i, |indices| indices[i]))
            .ok()?;
        Some((glyph.unicode_char()?, glyph))
    })
}

// PDFium may sort entire lines backwards when reading a sideways page.
// RDF emits a single invisible object per line. Use the original object
// order only when every line can be identified uniquely on an OCR-only
// page. Leave mixed content, other fonts and ambiguous layouts alone.
fn scan_order(page: &PdfPage<'_>, chars: &PdfPageTextChars<'_>) -> Option<Vec<usize>> {
    let origin = |m: PdfMatrix| (m.e().to_bits(), m.f().to_bits());
    let first_char = chars.first().ok()?;
    let first = first_char.text_object().ok()?;
    if first.render_mode() != PdfPageTextRenderMode::Invisible {
        return None;
    }
    let start = origin(first.matrix().ok()?);
    let mut origins = HashMap::new();
    for object in page.objects().iter() {
        let Some(run) = object.as_text_object() else {
            continue;
        };
        let key = origin(run.matrix().ok()?);
        if (origins.is_empty() && key == start)
            || run.render_mode() != PdfPageTextRenderMode::Invisible
            || run.font().name() != "RDFSearch"
            || origins.insert(key, origins.len()).is_some()
        {
            return None;
        }
    }
    let mut lines = vec![0..0; origins.len()];
    let mut separators = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let begin = i;
        let key = origin(chars.get(i).ok()?.text_object().ok()?.matrix().ok()?);
        let index = origins.remove(&key)?;
        while i < chars.len() && !matches!(chars.get(i).ok()?.unicode_char()?, '\r' | '\n') {
            i += 1;
        }
        if begin == i || origin(chars.get(i - 1).ok()?.text_object().ok()?.matrix().ok()?) != key {
            return None;
        }
        lines[index] = begin..i;
        let end = i;
        while i < chars.len() && matches!(chars.get(i).ok()?.unicode_char()?, '\r' | '\n') {
            i += 1;
        }
        separators.push(end..i);
    }
    if !origins.is_empty() {
        return None;
    }
    let mut ordered = Vec::with_capacity(chars.len());
    for (line, separator) in lines.into_iter().zip(separators) {
        ordered.extend(line);
        ordered.extend(separator);
    }
    Some(ordered)
}
