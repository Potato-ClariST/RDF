//! Parts stay in memory. A relationship can only resolve to a key in this
//! archive, never to a host path, network resource or external application.
use super::{
    Notes,
    xml::{self, Node},
};
use crate::job::Job;
use anyhow::{Context, Result, ensure};
use std::{
    cell::Cell,
    collections::HashMap,
    fs::File,
    io::{Cursor, Read},
    path::Path,
};
use zip::{CompressionMethod, ZipArchive};

const MIB: usize = 1024 * 1024;
const MAX_FILE: usize = 48 * MIB;
const MAX_EXPANDED: usize = 96 * MIB;
const MAX_PART: usize = 20 * MIB;
const MAX_MEMBERS: usize = 4096;
const LARGE: &str = "Office 檔案超過上限（原檔 48 MiB，解壓後 96 MiB，單項 20 MiB，最多 4096 項）";
const ACTIVE: &str = "不支援巨集、ActiveX、受保護或加密的 Office 檔案";
const INVALID: &str = "Office 檔案格式不符或結構不完整";
const EXTERNAL: &str = "已略過外部連結及遠端圖片，不會連線或開啟外部文件。";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Word,
    Sheet,
    Slides,
}

impl Kind {
    pub fn from_path(path: &Path) -> Result<Self> {
        match path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "docx" => Ok(Self::Word),
            "xlsx" => Ok(Self::Sheet),
            "pptx" => Ok(Self::Slides),
            _ => anyhow::bail!("請選擇未加密、沒有巨集的 DOCX、XLSX 或 PPTX 檔案"),
        }
    }
    pub fn part(self) -> &'static str {
        match self {
            Self::Word => "word/document.xml",
            Self::Sheet => "xl/workbook.xml",
            Self::Slides => "ppt/presentation.xml",
        }
    }
    fn mime(self) -> &'static str {
        match self {
            Self::Word => {
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"
            }
            Self::Sheet => {
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"
            }
            Self::Slides => {
                "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"
            }
        }
    }
}

pub(super) struct Package {
    pub kind: Kind,
    pub job: Job,
    parts: HashMap<String, Vec<u8>>,
    parsed: Cell<usize>,
}

#[derive(Default)]
pub(super) struct Links(HashMap<String, (String, String)>);

impl Links {
    pub fn target(&self, id: &str, kind: &str) -> Option<&str> {
        let (tag, part) = self.0.get(id)?;
        (kind == tag).then_some(part.as_str())
    }
}

fn bounded(mut reader: impl Read, limit: usize, job: &Job) -> Result<Vec<u8>> {
    let mut result = Vec::new();
    let mut buf = [0u8; 32 * 1024];
    loop {
        job.check()?;
        let len = reader.read(&mut buf)?;
        if len == 0 {
            return Ok(result);
        }
        ensure!(result.len() + len <= limit, LARGE);
        result.extend_from_slice(&buf[..len]);
    }
}

fn account(total: &mut usize, size: usize) -> Result<()> {
    ensure!(
        size <= MAX_PART && size <= MAX_EXPANDED.saturating_sub(*total),
        LARGE
    );
    *total += size;
    Ok(())
}

fn part_name(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 512
        && !path.contains(['\\', ':', '\0'])
        && path.split('/').all(|seg| !matches!(seg, "" | "." | ".."))
}

fn resolve(parent: &str, target: &str) -> Option<String> {
    if target.len() > 1024
        || target.contains(['\\', ':', '\0', '#', '?'])
        || target.starts_with("//")
    {
        return None;
    }
    let mut parts = Vec::new();
    if !target.starts_with('/')
        && let Some((directory, _)) = parent.rsplit_once('/')
    {
        parts.extend(directory.split('/'));
    }
    for seg in target.trim_start_matches('/').split('/') {
        match seg {
            "." => {}
            ".." => {
                parts.pop()?;
            }
            "" => return None,
            _ => parts.push(seg),
        }
    }
    let part = parts.join("/");
    part_name(&part).then_some(part)
}

impl Package {
    pub fn open(path: &Path, job: &Job, notes: &mut Notes) -> Result<Self> {
        job.check()?;
        let kind = Kind::from_path(path)?;
        let meta = path.metadata().context("無法讀取 Office 檔案")?;
        ensure!(meta.is_file() && meta.len() <= MAX_FILE as u64, LARGE);
        let bytes = bounded(File::open(path)?, MAX_FILE, job)?;
        Self::read(&bytes, kind, job, notes)
    }

    pub fn read(source: &[u8], kind: Kind, job: &Job, notes: &mut Notes) -> Result<Self> {
        job.check()?;
        ensure!(source.len() <= MAX_FILE, LARGE);
        ensure!(
            source.starts_with(b"PK\x03\x04"),
            "僅支援標準未加密的 DOCX、XLSX 與 PPTX"
        );
        let mut archive = ZipArchive::new(Cursor::new(source)).context(INVALID)?;
        ensure!(archive.len() <= MAX_MEMBERS, LARGE);
        let mut parts = HashMap::new();
        let mut total = 0;
        for index in 0..archive.len() {
            job.check()?;
            let entry = archive.by_index_data(index).context(INVALID)?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name()?.into_owned();
            ensure!(entry.is_file() && part_name(&name), INVALID);
            let lower = name.to_ascii_lowercase();
            ensure!(
                !entry.encrypted()
                    && !lower.contains("vbaproject")
                    && !lower.contains("/activex/")
                    && !lower.contains("/macrosheets/")
                    && !lower.ends_with("encryptedpackage"),
                ACTIVE
            );
            ensure!(
                matches!(
                    entry.compression(),
                    CompressionMethod::Stored | CompressionMethod::Deflated
                ),
                "不支援這種 Office 壓縮方式"
            );
            let size = usize::try_from(entry.size()).context(LARGE)?;
            account(&mut total, size)?;
            if lower.contains("/embeddings/")
                || lower.contains("/charts/")
                || lower.contains("/diagrams/")
            {
                notes.insert("已略過內嵌文件、圖表及 SmartArt。");
            }
            if lower.contains("/comments") || lower.contains("/notesslides/") {
                notes.insert("不匯入批註、備忘稿及修訂記錄。");
            }
            if !lower.ends_with(".xml") && !lower.ends_with(".rels") && !lower.contains("/media/") {
                continue;
            }
            let data = bounded(archive.by_index(index).context(INVALID)?, size, job)?;
            ensure!(
                data.len() == size && parts.insert(name, data).is_none(),
                INVALID
            );
        }
        let doc = Self {
            kind,
            job: job.clone(),
            parts,
            parsed: Cell::new(0),
        };
        let types = doc.xml("[Content_Types].xml")?;
        let mut recognized = false;
        for item in &types.children {
            let content_type = item.attr("ContentType").unwrap_or_default();
            let lower = content_type.to_ascii_lowercase();
            ensure!(
                !lower.contains("macroenabled")
                    && !lower.contains("vbaproject")
                    && !lower.contains("activex"),
                ACTIVE
            );
            if item
                .attr("PartName")
                .is_some_and(|name| name.trim_start_matches('/') == kind.part())
                && content_type == kind.mime()
            {
                recognized = true;
            }
        }
        ensure!(
            types.name == "Types" && recognized && doc.parts.contains_key(kind.part()),
            INVALID
        );
        Ok(doc)
    }

    pub fn bytes(&self, name: &str) -> Option<&[u8]> {
        self.parts.get(name).map(Vec::as_slice)
    }
    pub fn xml(&self, name: &str) -> Result<Node> {
        let bytes = self.bytes(name).context(INVALID)?;
        let size = self.parsed.get() + bytes.len();
        ensure!(size <= MAX_EXPANDED, LARGE);
        self.parsed.set(size);
        xml::parse(bytes, &self.job)
    }
    pub fn links(&self, parent: &str, notes: &mut Notes) -> Result<Links> {
        let (folder, file) = parent.rsplit_once('/').context(INVALID)?;
        let lookup = format!("{folder}/_rels/{file}.rels");
        let mut links = Links::default();
        if self.bytes(&lookup).is_none() {
            return Ok(links);
        }
        let rels = self.xml(&lookup)?;
        ensure!(rels.name == "Relationships", INVALID);
        for rel in rels.named("Relationship") {
            let kind = rel
                .attr("Type")
                .and_then(|s| s.rsplit('/').next())
                .context(INVALID)?;
            let id = rel.attr("Id").context(INVALID)?;
            let target = rel.attr("Target").context(INVALID)?;
            if rel
                .attr("TargetMode")
                .is_some_and(|s| !s.eq_ignore_ascii_case("Internal"))
            {
                notes.insert(EXTERNAL);
                continue;
            }
            let Some(part) = resolve(parent, target) else {
                notes.insert(EXTERNAL);
                continue;
            };
            ensure!(
                links.0.insert(id.into(), (kind.into(), part)).is_none(),
                INVALID
            );
        }
        Ok(links)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relationships_only_name_internal_parts() {
        assert_eq!(
            resolve("ppt/slides/slide1.xml", "../media/photo.png").as_deref(),
            Some("ppt/media/photo.png")
        );
        assert_eq!(
            resolve("xl/workbook.xml", "/xl/worksheets/sheet1.xml").as_deref(),
            Some("xl/worksheets/sheet1.xml")
        );
        for path in [
            "../../other",
            "//example.invalid/file",
            "https://example.invalid",
            "file:///other",
            "C:\\other",
            "",
        ] {
            assert!(resolve("word/document.xml", path).is_none());
        }
        assert!(Kind::from_path(Path::new("sample.xlsm")).is_err());
    }
    #[test]
    fn bounded_read_and_cancel_do_not_truncate() {
        let mut total = MAX_EXPANDED - 1;
        assert!(account(&mut total, 1).is_ok());
        assert!(account(&mut total, 1).is_err());
        assert!(account(&mut 0, MAX_PART + 1).is_err());
        let job = Job::default();
        assert!(bounded(&b"longer"[..], 3, &job).is_err());
        assert_eq!(bounded(&b"123"[..], 3, &job).unwrap(), b"123");
        job.cancel();
        assert!(bounded(&b"text"[..], 4, &job).is_err());
    }
}
