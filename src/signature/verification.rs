//! Conformance checks use generated test certificates only. Normal application
//! code has no custom root option and cannot import this test engine.
use super::*;
use std::path::PathBuf;

const CASES: [&str; 16] = [
    "Timestamped",
    "Offline",
    "Revoked",
    "Expired",
    "WrongUsage",
    "Changed",
    "Appended",
    "WrongCrl",
    "Stale",
    "DocumentStamp",
    "ForeignStamp",
    "Revisions",
    "Unsupported",
    "ArchiveStamp",
    "RevokedStamp",
    "MissingIssuer",
];

pub(crate) fn fixtures() -> Option<PathBuf> {
    let folder = std::env::var("RDF_TRUST_FIXTURES").ok()?;
    assert!(
        !folder.is_empty()
            && folder
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    );
    Some(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("dist")
            .join(folder),
    )
}

fn validate(reports: &[Report], file: &str, local: bool) {
    let multiple = matches!(file, "Revisions" | "ArchiveStamp");
    assert_eq!(reports.len(), if multiple { 2 } else { 1 }, "{file}");
    if multiple {
        let first = &reports[0];
        let revision = first.revision.as_ref().unwrap();
        assert!(revision.newer && revision.covered < revision.total);
        assert!(!first.complete && first.identity.is_some());
        assert!(revision.xref < revision.covered);
    }
    let report = reports.last().unwrap();
    let revision = report
        .revision
        .as_ref()
        .unwrap_or_else(|| panic!("{file} {report:?}"));
    if matches!(file, "Changed" | "Unsupported") {
        assert!(report.identity.is_none() && !report.complete);
        assert!(report.message.contains(if file == "Changed" {
            "修改"
        } else {
            "尚未支援"
        }));
        return;
    }
    let signer = report
        .identity
        .as_ref()
        .unwrap_or_else(|| panic!("{file} {report:?}"));
    assert_eq!(signer.digest, "SHA-256");
    if file == "Appended" {
        assert!(!report.complete && !revision.newer && revision.total > revision.covered)
    } else {
        assert!(report.complete && !revision.newer && revision.total == revision.covered)
    }
    if !local {
        assert!(
            !signer.chain_ok && !signer.historical,
            "system must not trust the embedded test root"
        );
        assert!(signer.chain.status != 0);
    }
    if file == "MissingIssuer" {
        assert!(!signer.chain_ok);
        assert!(signer.chain.problems.iter().any(|v| v.contains("不完整")));
        return;
    }
    let statuses = signer
        .chain
        .path
        .iter()
        .map(|link| link.revocation)
        .collect::<Vec<_>>();
    assert_eq!(statuses.len(), 3, "{file} {signer:#?}");
    assert_eq!(statuses[2], Revocation::NotChecked);
    assert!(
        signer
            .chain
            .path
            .iter()
            .all(|link| link.fingerprint.split(' ').count() == 32)
    );
    match file {
        "Revoked" => {
            assert_eq!(signer.chain.revocation, Revocation::Revoked);
            assert!(!signer.chain_ok)
        }
        "Expired" => {
            assert!(!signer.current && !signer.chain_ok);
            assert!(signer.chain.summary().contains("過期"))
        }
        "WrongUsage" => {
            assert!(!signer.chain_ok);
            assert!(signer.chain.summary().contains("用途"))
        }
        "Offline" | "WrongCrl" | "Stale" | "DocumentStamp" => {
            assert!(matches!(
                signer.chain.revocation,
                Revocation::Unknown | Revocation::Offline
            ));
            assert!(
                !signer.chain_ok,
                "{file} must never be trusted without proof of revocation"
            );
        }
        _ => {
            assert_eq!(
                statuses,
                [Revocation::Clear, Revocation::Clear, Revocation::NotChecked]
            );
            assert_eq!(signer.chain.revocation, Revocation::Clear);
            assert_eq!(signer.chain_ok, local, "{file} {signer:#?}");
        }
    }
    match (&signer.timestamp, file) {
        (Evidence::Attached(stamp), "Timestamped" | "Appended" | "RevokedStamp") => {
            assert!(stamp.date.ends_with("UTC") && !stamp.date.contains("2001"));
            assert_eq!(stamp.authority, "RDF Demo Timestamp Authority");
            assert_eq!(stamp.policy, "1.3.6.1.4.1.55555.1");
            assert_eq!(signer.historical, stamp.accepted);
            assert_eq!(stamp.accepted, local && file != "RevokedStamp");
            if file == "RevokedStamp" {
                assert_eq!(stamp.chain.revocation, Revocation::Revoked)
            }
        }
        (Evidence::Document { date, .. }, "DocumentStamp" | "ArchiveStamp") => {
            assert!(date.ends_with("UTC"))
        }
        (Evidence::Rejected(_), "ForeignStamp") => assert!(!signer.historical),
        (Evidence::Missing, _) => assert!(!matches!(
            file,
            "Timestamped"
                | "Appended"
                | "RevokedStamp"
                | "DocumentStamp"
                | "ArchiveStamp"
                | "ForeignStamp"
        )),
        _ => panic!("unexpected evidence {file} {signer:#?}"),
    }
}

fn checked_reports(source: &[u8], policy: &native::Policy) -> Result<Vec<Report>> {
    let doc = Document::load_mem(source)?;
    let mut reports = vec![];
    for sig in doc
        .objects
        .values()
        .filter_map(|o| o.as_dict().ok())
        .filter(|d| d.has(b"ByteRange"))
    {
        reports.push(verify_one(
            source,
            &doc,
            sig.get(b"Contents")?.as_str()?,
            policy,
        )?);
    }
    reports.sort_by_key(|r| r.revision.as_ref().unwrap().covered);
    Ok(reports)
}

// Reuse the synthetic evidence in headless UI tests without binding PDFium twice.
pub(crate) fn example(file: &str) -> Result<Option<Vec<Report>>> {
    let Some(root) = fixtures() else {
        return Ok(None);
    };
    assert!(CASES.contains(&file));
    let source = std::fs::read(root.join(format!("{file}.pdf")))?;
    checked_reports(&source, &native::Policy::default()).map(Some)
}

#[test]
fn synthetic_evidence() -> Result<()> {
    let Some(root) = fixtures() else {
        return Ok(());
    };
    let isolated = native::Policy::isolated(&std::fs::read(root.join("Root.cer"))?)?;
    for file in CASES {
        let path = root.join(format!("{file}.pdf"));
        let source = std::fs::read(&path)?;
        for (kind, policy) in [
            ("isolated", &isolated),
            ("system", &native::Policy::default()),
        ] {
            let reports = checked_reports(&source, policy)?;
            validate(&reports, file, kind == "isolated");
            let last = reports.last().unwrap();
            let status = last
                .identity
                .as_ref()
                .map(|i| (i.chain.summary(), i.chain.revocation, i.historical));
            println!(
                "{} {file} {kind} · {} · {status:?}",
                reports.len(),
                last.message
            );
        }
        assert_eq!(source, std::fs::read(&path)?);
    }
    Ok(())
}

pub(crate) fn pdfium(engine: &pdfium_render::prelude::Pdfium) -> Result<()> {
    let Some(root) = fixtures() else {
        return Ok(());
    };
    for file in CASES {
        let path = root.join(format!("{file}.pdf"));
        let source = std::fs::read(&path)?;
        let pdf = engine.load_pdf_from_byte_slice(&source, None)?;
        let reports = inspect(&source, &pdf);
        validate(&reports, file, false);
        assert_eq!(source, std::fs::read(path)?);
    }
    Ok(())
}

#[test]
fn unknown_revocation_is_never_a_success() {
    let mut chain = Chain {
        path: vec![],
        problems: vec![],
        status: 0,
        policy: 0,
        revocation: Revocation::Unknown,
    };
    for state in [
        Revocation::Unknown,
        Revocation::Offline,
        Revocation::Revoked,
        Revocation::NotChecked,
    ] {
        chain.revocation = state;
        assert!(!chain.trusted());
    }
    chain.revocation = Revocation::Clear;
    chain.policy = 1;
    assert!(!chain.trusted());
    chain.policy = 0;
    chain.status = 1;
    assert!(!chain.trusted());
}
