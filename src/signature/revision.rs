//! Bind the reported revision to an actual PDF trailer and its own signature
//! dictionary. A later incremental update cannot provide the original fields.
use super::*;

const RANGE: &str = "簽章位元組範圍無效";
const REVISION: &str = "無法核對簽署版本的結尾或交叉參照";

fn trailer(bytes: &[u8]) -> Option<usize> {
    let before = bytes
        .trim_ascii_end()
        .strip_suffix(b"%%EOF")?
        .trim_ascii_end();
    let start = before.iter().rposition(|b| !b.is_ascii_digit())? + 1;
    if !before[..start].trim_ascii_end().ends_with(b"startxref") {
        return None;
    }
    std::str::from_utf8(&before[start..]).ok()?.parse().ok()
}

pub(super) fn inspect<'a>(
    source: &'a [u8],
    doc: &Document,
    contents: &[u8],
) -> Result<(Revision, [&'a [u8]; 2])> {
    ensure!(
        !contents.is_empty() && contents.len() <= 8 * 1024 * 1024,
        "簽章資料為空或超過 8 MiB"
    );
    let mut signatures = doc
        .objects
        .iter()
        .filter_map(|(id, o)| Some((*id, o.as_dict().ok()?)))
        .filter(|(_, d)| {
            d.has(b"ByteRange")
                && d.get(b"Contents").and_then(Object::as_str).ok() == Some(contents)
        });
    let (id, signature) = signatures.next().context("無法讀取簽章欄位")?;
    ensure!(
        signatures.next().is_none(),
        "多個欄位包含相同簽章，無法確認範圍"
    );
    let filter = signature
        .get(b"SubFilter")
        .and_then(Object::as_name)
        .context("缺少簽章格式")?;
    ensure!(
        !filter.is_empty() && filter.len() <= 100 && filter.iter().all(u8::is_ascii_graphic),
        "簽章格式無效"
    );
    let ranges = signature
        .get(b"ByteRange")
        .and_then(Object::as_array)
        .context(RANGE)?;
    let [zero, first, second, length] = ranges.as_slice() else {
        anyhow::bail!("僅支援以兩段位元組涵蓋簽署版本的簽章")
    };
    let offset = |o: &Object| usize::try_from(o.as_i64().context(RANGE)?).context(RANGE);
    let start = offset(first)?;
    let end = offset(second)?;
    let covered = end.checked_add(offset(length)?).context(RANGE)?;
    ensure!(
        offset(zero)? == 0 && start > 0 && start < end && end < covered && covered <= source.len(),
        RANGE
    );
    check_gap(&source[start..end], contents)?;
    let signed = &source[..covered];
    let xref = trailer(signed).context(REVISION)?;
    ensure!(xref > 0 && xref < covered, REVISION);
    if covered == source.len() {
        ensure!(xref == doc.xref_start, REVISION);
    } else {
        let previous = Document::load_mem(signed).context(REVISION)?;
        ensure!(previous.xref_start == xref, REVISION);
        let original = previous.get_dictionary(id).context(REVISION)?;
        for key in [b"SubFilter".as_slice(), b"Contents", b"ByteRange"] {
            ensure!(
                original.get(key).ok() == signature.get(key).ok(),
                "簽章欄位與簽署版本不一致"
            );
        }
    }
    let newer = doc.xref_start >= covered && trailer(source) == Some(doc.xref_start);
    Ok((
        Revision {
            format: String::from_utf8_lossy(filter).into_owned(),
            covered,
            total: source.len(),
            xref,
            newer,
        },
        [&source[..start], &source[end..covered]],
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn require_final_pdf_trailer() {
        assert_eq!(super::trailer(b"abc\nstartxref\n223\n%%EOF\r\n"), Some(223));
        for value in [
            b"startxref\n1\n%%EOF~~".as_slice(),
            b"startxref\n-1\n%%EOF",
            b"%%EOF",
            b"offset\n32\n%%EOF",
        ] {
            assert!(super::trailer(value).is_none())
        }
    }
}
