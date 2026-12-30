//! Read only the current trailer. lopdf merges revisions and discards Prev,
//! and serializing through PDFium may remove the earlier revision entirely.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum History {
    Previous,
    Single,
    #[default]
    Unknown,
}

const LIMIT: usize = 64 * 1024;

fn last(haystack: &[u8], key: &[u8]) -> Option<usize> {
    haystack.windows(key.len()).rposition(|s| s == key)
}

fn number(token: &[u8]) -> Option<usize> {
    std::str::from_utf8(token).ok()?.trim().parse().ok()
}

pub(super) fn probe(bytes: &[u8]) -> History {
    read(bytes).unwrap_or_default()
}

fn read(bytes: &[u8]) -> Option<History> {
    let tail = &bytes[bytes.len().saturating_sub(LIMIT)..];
    let tail = tail
        .trim_ascii_end()
        .strip_suffix(b"%%EOF")?
        .trim_ascii_end();
    let index = last(tail, b"startxref")?;
    let pos = number(&tail[index + 9..])?;
    let end = bytes.len().saturating_sub(LIMIT) + index;
    let section = bytes.get(pos..end)?.trim_ascii_start();
    let (dict, stream) = if section.starts_with(b"xref") {
        let bounded = &section[section.len().saturating_sub(LIMIT)..];
        let start = last(bounded, b"trailer")? + 7;
        (bounded[start..].trim_ascii(), false)
    } else {
        let bounded = &section[..section.len().min(LIMIT)];
        let start = bounded.windows(2).position(|s| s == b"<<")?;
        if !bounded[..start].trim_ascii_end().ends_with(b"obj") {
            return None;
        }
        let end = bounded.windows(6).position(|s| s == b"stream")?;
        (bounded.get(start..end)?.trim_ascii(), true)
    };
    // Unusual encodings, comments and string literals may mask dictionary keys.
    // Do not claim a file is single-revision when we cannot tell.
    if !dict.starts_with(b"<<")
        || !dict.ends_with(b">>")
        || dict.iter().any(|b| matches!(b, b'#' | b'(' | b'%' | 0))
    {
        return None;
    }
    let mut words = dict
        .split(|c| c.is_ascii_whitespace() || b"/<>[]".contains(c))
        .filter(|part| !part.is_empty());
    let mut seen_type = !stream;
    let mut seen_size = false;
    while let Some(token) = words.next() {
        match token {
            b"Prev" => {
                // Linearized files can point forwards. The presence of a
                // reference alone does not establish a previous edit.
                let earlier = number(words.next()?)?;
                return (earlier > 0 && earlier < pos).then_some(History::Previous);
            }
            b"Size" => seen_size = true,
            b"XRef" => seen_type = true,
            b"XRefStm" => return None,
            _ => {}
        }
    }
    (seen_type && seen_size).then_some(History::Single)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn probe_section(dict: &str) -> History {
        probe(format!("%PDF-1.7\n{dict}\nstartxref\n9\n%%EOF\n").as_bytes())
    }
    #[test]
    fn history_reads_current_classic_and_stream_trailers_only() {
        assert_eq!(
            probe_section("xref\ntrailer << /Size 3 /Root 1 0 R >>"),
            History::Single
        );
        assert_eq!(
            probe_section("xref\ntrailer <</Size 3/Prev 6>>"),
            History::Previous
        );
        assert_eq!(
            probe_section("2 0 obj<</Type/XRef/Size 3/Prev 4>>stream\nx\nendstream\nendobj"),
            History::Previous
        );
        assert_eq!(
            probe_section("2 0 obj<</Type/XRef/Size 3>>stream\n/Prev 7\nendstream\nendobj"),
            History::Single
        );
        for bad in [
            "xref\ntrailer <</Size 3/Pr#65v 4>>",
            "xref\ntrailer <</Size 3/Prev 12>>",
            "xref\ntrailer <</Size 3/Prev>>",
            "xref\ntrailer <</Size 3/ID [(a)(b)]>>",
            "nonsense",
        ] {
            assert_eq!(probe_section(bad), History::Unknown);
        }
        assert_eq!(probe(b"%%EOF"), History::Unknown);
    }
}
