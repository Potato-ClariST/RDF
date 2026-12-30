use super::*;
use crate::pdf::{Edit, Event, Request, recovery, write_new_file};
use std::{
    fs,
    io::{Cursor, Write},
};
use zip::{ZipWriter, write::SimpleFileOptions};

fn archive(parts: &[(&str, &str)]) -> Result<Vec<u8>> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, xml) in parts {
        writer.start_file(*name, SimpleFileOptions::default())?;
        writer.write_all(xml.as_bytes())?;
    }
    Ok(writer.finish()?.into_inner())
}

const WORD_TYPES: &str = r#"<Types><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
const WORD: &str = r#"<w:document xmlns:w="word"><w:body>
    <w:p><w:r><w:t>First &amp; second</w:t></w:r></w:p>
    <w:p><w:r><w:br w:type="page"/><w:t>Next page</w:t></w:r></w:p>
    <w:sectPr><w:pgSz w:orient="landscape" w:w="15840" w:h="12240"/></w:sectPr>
</w:body></w:document>"#;

#[test]
fn invalid_packages_macros_and_format_mismatches_stop() -> Result<()> {
    let job = Job::default();
    let mut notes = Notes::new();
    let parts = [
        ("[Content_Types].xml", WORD_TYPES),
        ("word/document.xml", WORD),
    ];
    assert!(Package::read(b"not an archive", Kind::Word, &job, &mut notes).is_err());
    assert!(Package::read(&archive(&parts)?, Kind::Sheet, &job, &mut notes).is_err());
    let mut with_macro = parts.to_vec();
    with_macro.push(("word/vbaProject.bin", "placeholder"));
    assert!(Package::read(&archive(&with_macro)?, Kind::Word, &job, &mut notes).is_err());
    let mut with_shape = parts.to_vec();
    with_shape.push(("word/activeX/control.xml", "<placeholder/>"));
    assert!(Package::read(&archive(&with_shape)?, Kind::Word, &job, &mut notes).is_err());
    Ok(())
}

#[test]
fn shared_strings_cached_formula_and_hidden_rows() -> Result<()> {
    let bytes = archive(&[
        (
            "[Content_Types].xml",
            r#"<Types><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>"#,
        ),
        (
            "xl/workbook.xml",
            r#"<workbook xmlns:r="rel"><sheets><sheet name="Measurements" r:id="rId2"/></sheets></workbook>"#,
        ),
        (
            "xl/sharedStrings.xml",
            r#"<sst><si><r><t>Stored </t></r><r><t>value</t></r></si></sst>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships><Relationship Id="rId2" Type="rels/worksheet" Target="worksheets/sheet2.xml"/></Relationships>"#,
        ),
        (
            "xl/worksheets/sheet2.xml",
            r#"<worksheet><sheetData>
          <row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1"><f>1+1</f><v>61</v></c></row>
          <row r="2" hidden="1"><c r="A2"><v>999</v></c></row>
          <row r="3"><c r="B3"><f>SUM(B1:B2)</f></c></row>
        </sheetData></worksheet>"#,
        ),
    ])?;
    let mut notes = Notes::new();
    let package = Package::read(&bytes, Kind::Sheet, &Job::default(), &mut notes)?;
    let sections = sheet::read(&package, &mut notes)?;
    let model::Block::Table(grid) = &sections[0].blocks[1] else {
        panic!("No data grid")
    };
    assert_eq!(grid.rows.len(), 2);
    assert_eq!(grid.rows[0].cells[0].text.value, "Stored value");
    assert_eq!(grid.rows[0].cells[1].text.value, "61");
    assert_eq!(grid.rows[1].cells[1].text.value, "=SUM(B1:B2)");
    Ok(())
}

fn long_table(engine: &Engine, dir: &Path) -> Result<()> {
    let mut xml = String::from(
        "<document><body><tbl><tr><trPr><tblHeader/></trPr><tc><p><r><t>RepeatHeader</t></r></p></tc></tr>",
    );
    for number in 1..=107 {
        xml.push_str(&format!(
            "<tr><tc><p><r><t>Row-{number:03}</t></r></p></tc></tr>"
        ));
    }
    xml.push_str("</tbl></body></document>");
    let path = dir.join("table.docx");
    fs::write(
        &path,
        archive(&[
            ("[Content_Types].xml", WORD_TYPES),
            ("word/document.xml", &xml),
        ])?,
    )?;
    let Reply::Preview { doc, .. } = convert(engine, path, &Job::default())? else {
        unreachable!()
    };
    assert!(doc.pages >= 3);
    let pdf = doc.bytes.open(engine, None)?;
    let mut content = String::new();
    for page in pdf.pages().as_range() {
        let text = visible_text(&pdf.pages().get(page)?)?;
        assert!(text.contains("RepeatHeader"));
        content.push_str(&text);
    }
    for number in 1..=107 {
        assert_eq!(content.matches(&format!("Row-{number:03}")).count(), 1);
    }
    Ok(())
}

fn run(docs: &mut Documents<'_>, engine: &Engine, task: Task) -> Result<Reply> {
    docs.office_import(engine, task)
}

pub(crate) fn verify(engine: &Engine) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    long_table(engine, dir)?;
    let mut docs = Documents {
        recovery: recovery::Store::new(Some(dir)),
        ..Default::default()
    };
    docs.handle(engine, Request::Example)?;
    docs.handle(engine, Request::Edit(0, Edit::Rotate))?;
    let revision = docs.tabs[0].1.revision;
    let expected = docs.tabs[0].1.export_source()?;
    let path = dir.join("Basic.docx");
    let source = archive(&[
        ("[Content_Types].xml", WORD_TYPES),
        ("word/document.xml", WORD),
    ])?;
    fs::write(&path, &source)?;
    let cancelled = Job::default();
    cancelled.cancel();
    assert!(
        run(
            &mut docs,
            engine,
            Task::Convert {
                path: path.clone(),
                job: cancelled.clone()
            }
        )
        .is_err()
    );
    let event = docs.handle(
        engine,
        Request::OfficeImport(Task::Convert {
            path: path.clone(),
            job: Job::default(),
        }),
    )?;
    let Event::OfficeImport(Reply::Preview { doc, page, image }) = event else {
        unreachable!()
    };
    assert_eq!(page, 0);
    assert_eq!(doc.pages, 2);
    assert!(image.width() > image.height());
    let preview = |page| Task::Preview {
        doc: Arc::clone(&doc),
        page,
        job: Job::default(),
    };
    assert!(matches!(
        run(&mut docs, engine, preview(1))?,
        Reply::Preview { page: 1, .. }
    ));
    assert!(run(&mut docs, engine, preview(2)).is_err());
    let pdf = doc.bytes.open(engine, None)?;
    assert!(visible_text(&pdf.pages().get(0)?)?.contains("First & second"));
    assert!(visible_text(&pdf.pages().get(1)?)?.contains("Next page"));
    let save = |path: PathBuf, job| Task::Save {
        doc: Arc::clone(&doc),
        path,
        job,
    };
    let output = dir.join("Basic.pdf");
    assert!(run(&mut docs, engine, save(path.clone(), Job::default())).is_err());
    assert!(run(&mut docs, engine, save(output.clone(), cancelled)).is_err());
    assert!(!output.try_exists()?);
    assert_eq!(fs::read(&path)?, source);
    // A later change to the Office input must not change the reviewed PDF.
    fs::write(&path, b"Replacement synthetic data")?;
    run(&mut docs, engine, save(output.clone(), Job::default()))?;
    assert_eq!(fs::read(&output)?.as_slice(), doc.bytes.as_ref());
    assert!(run(&mut docs, engine, save(output, Job::default())).is_err());
    assert_eq!(fs::read(path)?, b"Replacement synthetic data");
    if let Some(folder) = std::env::var_os("RDF_VERIFY_OFFICE_IMPORT_DIR") {
        let folder = Path::new(&folder);
        for (kind, extension, marker) in [
            ("word", "docx", "RDF-WORD"),
            ("sheet", "xlsx", "RDF-SHEET"),
            ("slides", "pptx", "RDF-SLIDE"),
        ] {
            let path = folder.join(format!("Import-{kind}.{extension}"));
            let source = fs::read(&path)?;
            let Reply::Preview { doc, .. } = run(
                &mut docs,
                engine,
                Task::Convert {
                    path: path.clone(),
                    job: Job::default(),
                },
            )
            .context(kind)?
            else {
                unreachable!()
            };
            assert_eq!(doc.pages, 2, "{kind}");
            for index in 0..2 {
                let rendered = run(
                    &mut docs,
                    engine,
                    Task::Preview {
                        doc: Arc::clone(&doc),
                        page: index,
                        job: Job::default(),
                    },
                )?;
                assert!(matches!(rendered,Reply::Preview{page,..} if page==index));
                let pdf = doc.bytes.open(engine, None)?;
                let text = visible_text(&pdf.pages().get(index)?)?;
                let plain: String = text.split_whitespace().collect();
                assert!(
                    plain.contains(&format!("{marker}-0{}", index + 1)),
                    "{kind}: {plain}"
                );
                assert!(!plain.contains("HIDDEN"));
            }
            let destination = dir.join(format!("Import-{kind}.pdf"));
            run(
                &mut docs,
                engine,
                Task::Save {
                    doc: Arc::clone(&doc),
                    path: destination.clone(),
                    job: Job::default(),
                },
            )?;
            assert_eq!(fs::read(&path)?, source);
            let bytes = fs::read(destination)?;
            assert_eq!(bytes.as_slice(), doc.bytes.as_ref());
            write_new_file(&folder.join(format!("Import-{kind}.pdf")), &bytes)?;
        }
    }
    assert_eq!(docs.tabs.len(), 1);
    assert_eq!(docs.tabs[0].1.revision, revision);
    assert!(docs.tabs[0].1.info().dirty && docs.tabs[0].1.info().can_undo);
    assert_eq!(docs.tabs[0].1.export_source()?.as_ref(), expected.as_ref());
    Ok(())
}
