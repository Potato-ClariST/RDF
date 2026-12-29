//! Real PDFium save, reopen and history checks for the annotation palette.
use super::*;
use crate::review::{Markup, Outline, Rgb};

const FIRST: [Rgb; 7] = [
    [70, 222, 129],
    [128, 65, 204],
    [222, 92, 11],
    [23, 148, 171],
    [217, 23, 46],
    [0, 136, 87],
    [255, 106, 168],
];
const SECOND: [Rgb; 7] = [
    [255, 106, 168],
    [217, 23, 46],
    [0, 136, 87],
    [128, 65, 204],
    [0, 76, 190],
    [222, 92, 11],
    [55, 190, 255],
];

fn check(doc: &Document<'_>, engine: &Engine, expected: &[Rgb]) -> Result<()> {
    let raw = doc.snapshot()?;
    let pdf = lopdf::Document::load_mem(&raw.bytes)?;
    let layer = read_layer(&doc.pdf, 1, Some((engine, &raw.bytes)))?;
    assert_eq!(layer.annotations.len(), expected.len());
    for (n, &color) in expected.iter().enumerate() {
        let dict = annotation_edit::annotation(&pdf, 1, n)?;
        assert_eq!(
            annotation_edit::color(&pdf, dict),
            Some(color),
            "PDF colour {n}"
        );
        assert_eq!(layer.annotations[n].color, Some(color), "picker colour {n}");
        assert_eq!(layer.annotations[n].highlight, n == 0);
        assert!(layer.annotations[n].editable);
    }
    Ok(())
}

pub(super) fn verify(engine: &Engine) -> Result<()> {
    let mut doc = Document::new(example(engine)?, None);
    doc.edit(engine, 0, Edit::InsertBlank(Default::default()))?;
    for (x, y, title, size, bold, color) in [
        (0.12, 0.09, "REVIEW / FIELD NOTES", 12., true, [10, 77, 199]),
        (0.12, 0.16, "Harbour survey", 27., true, [17, 32, 59]),
        (0.12, 0.28, "Meet at East Pier", 19., false, [28, 45, 68]),
        (0.12, 0.35, "Check water samples", 19., false, [28, 45, 68]),
        (
            0.12,
            0.42,
            "Cancel the extra boat",
            19.,
            false,
            [28, 45, 68],
        ),
        (0.17, 0.59, "Site A", 16., true, [28, 45, 68]),
        (0.585, 0.59, "Site B", 16., true, [28, 45, 68]),
        (0.12, 0.75, "Reviewed", 16., true, [128, 65, 204]),
        (0.12, 0.89, "Next visit on Friday", 15., false, [28, 45, 68]),
    ] {
        doc.edit(
            engine,
            1,
            Edit::Text {
                position: PagePosition { x, y },
                text: title.into(),
                style: placed_text::Style { size, bold, color },
            },
        )
        .with_context(|| format!("test label {title}"))?;
    }
    let key = Render {
        page: 1,
        width: 760,
    };
    let temp = tempfile::tempdir()?;
    let export = |doc: &Document<'_>, name: &str| -> Result<()> {
        if let Some(path) = std::env::var_os("RDF_VERIFY_FIND") {
            doc.save(&PathBuf::from(path).join(format!("{name}.pdf")))?;
        }
        Ok(())
    };
    let layer = text_layer(&doc.pdf, 1)?;
    let matching = |query| layer.matches(query)[0];
    export(&doc, "ColorSource")?;
    let tasks = [
        Edit::Review(
            Review::Text(Markup::Highlight, matching("East Pier")),
            FIRST[0],
        ),
        Edit::Review(
            Review::Text(Markup::Underline, matching("water samples")),
            FIRST[1],
        ),
        Edit::Review(
            Review::Text(Markup::Strikeout, matching("extra boat")),
            FIRST[2],
        ),
        Edit::Review(
            Review::Shape(
                Outline::Rectangle,
                Rect::from_min_max(pos2(0.12, 0.555), pos2(0.38, 0.65)),
            ),
            FIRST[3],
        ),
        Edit::Review(
            Review::Shape(
                Outline::Ellipse,
                Rect::from_min_max(pos2(0.51, 0.555), pos2(0.77, 0.65)),
            ),
            FIRST[4],
        ),
        Edit::Ink(
            vec![pos2(0.33, 0.77), pos2(0.38, 0.80), pos2(0.51, 0.74)],
            FIRST[5],
        ),
        Edit::Comment {
            position: PagePosition { x: 0.53, y: 0.89 },
            text: "確認時間".into(),
            color: FIRST[6],
        },
    ];
    let mut previous = draw(&doc.pdf, key)?.pixels;
    for (n, edit) in tasks.into_iter().enumerate() {
        doc.edit(engine, 1, edit)?;
        check(&doc, engine, &FIRST[..=n])?;
        let now = draw(&doc.pdf, key)?.pixels;
        assert!(now != previous, "unchanged pixels adding mark {n}");
        previous = now;
    }
    export(&doc, "Colors")?;
    let initial = temp.path().join("before.pdf");
    doc.save(&initial)?;
    let mut doc = open(engine, initial)?;
    check(&doc, engine, &FIRST)?;
    for (n, &color) in SECOND.iter().enumerate() {
        doc.edit(engine, 1, Edit::Recolor { index: n, color })?;
        let now = draw(&doc.pdf, key)?.pixels;
        assert!(now != previous, "unchanged pixels recolouring mark {n}");
        doc.restore(engine, true)?;
        assert!(previous == draw(&doc.pdf, key)?.pixels, "undo mark {n}");
        doc.restore(engine, false)?;
        assert!(now == draw(&doc.pdf, key)?.pixels, "redo mark {n}");
        previous = now;
    }
    check(&doc, engine, &SECOND)?;
    export(&doc, "Recolored")?;
    let after = temp.path().join("after.pdf");
    doc.save(&after)?;
    let opened = open(engine, after)?;
    check(&opened, engine, &SECOND)?;
    assert!(previous == draw(&opened.pdf, key)?.pixels);
    assert_eq!(
        text_layer(&opened.pdf, 1)?.annotations[6].note.as_deref(),
        Some("確認時間")
    );
    Ok(())
}
