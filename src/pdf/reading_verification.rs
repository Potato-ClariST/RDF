//! Generate the same linked PDF for the PDFium checks and Windows walkthrough.
use super::*;
use lopdf::{Object as O, Stream, dictionary};

fn fixture() -> Result<Vec<u8>> {
    let mut pdf = lopdf::Document::with_version("1.7");
    let root = pdf.new_object_id();
    let regular =
        pdf.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"});
    let bold = pdf
        .add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica-Bold"});
    let pages = [
        pdf.new_object_id(),
        pdf.new_object_id(),
        pdf.new_object_id(),
    ];
    let mut links = Vec::new();
    let direct = vec![O::from(pages[2]), O::from("Fit")];
    let width = vec![O::from(pages[1]), O::from("FitH"), O::Integer(600)];
    for (n,action) in [
        dictionary!{"Dest"=>direct},
        dictionary!{"A"=>dictionary!{"S"=>"GoTo","D"=>width}},
        dictionary!{"A"=>dictionary!{"S"=>"URI","URI"=>O::string_literal("https://example.invalid/coast/notes?edition=2")}},
        dictionary!{"A"=>dictionary!{"S"=>"URI","URI"=>O::string_literal("file:///example-not-supported.pdf")}},
        dictionary!{"F"=>2,"Dest"=>vec![O::from(pages[1]),O::from("Fit")]},
    ].into_iter().enumerate() {
        let y=482-44*n as i32;
        let mut annotation=dictionary!{
            "Type"=>"Annot","Subtype"=>"Link","Rect"=>vec![56.into(),y.into(),475.into(),(y+28).into()],
            "Border"=>vec![0.into(),0.into(),0.into()]
        };
        for (k,v) in action.iter(){annotation.set(k.clone(),v.clone());}
        links.push(O::Reference(pdf.add_object(annotation)));
    }
    for (i, title) in [
        "A walk by the water",
        "Along the breakwater",
        "A changing shoreline",
    ]
    .iter()
    .enumerate()
    {
        let mut content = format!(
            "0.02 0.44 0.45 rg 56 713 32 5 re f\nBT /B 12 Tf 56 688 Td (COASTAL FIELD NOTES     /     0{}) Tj ET\n0.07 0.15 0.24 rg BT /B 34 Tf 56 630 Td ({title}) Tj ET\n",
            i + 1
        );
        let subtitle = [
            "A short guide to recording the morning tide.",
            "Follow the outer wall to the last sheltered inlet.",
            "Compare your sketches at the end of the walk.",
        ][i];
        content.push_str(&format!(
            "BT /R 18 Tf 56 593 Td ({subtitle}) Tj ET\n0.8 0.86 0.9 rg 56 555 448 1 re f\n"
        ));
        if i == 0 {
            for (n, item) in [
                "01     Jump to page 3",
                "02     View the route at page width",
                "03     Visit the field notebook",
                "04     Local file link",
            ]
            .iter()
            .enumerate()
            {
                let y = 490 - n * 44;
                content.push_str(&format!(
                    "0.1 0.32 0.72 rg BT /B 16 Tf 56 {y} Td ({item}) Tj ET\n"
                ));
            }
        } else {
            for (n, text) in [
                "Wait for the foam to settle on the sand.",
                "Mark the waterline on the sketch.",
                "Note the time and direction of the current.",
            ]
            .iter()
            .enumerate()
            {
                let y = 490 - n * 38;
                content.push_str(&format!(
                    "0.17 0.26 0.35 rg BT /R 18 Tf 56 {y} Td ({text}) Tj ET\n"
                ));
            }
        }
        let end = [
            "Start at the old stone pier and follow the path.",
            "Look back towards the harbour.",
            "Keep the drawings together for the next visit.",
        ][i];
        content.push_str(&format!("0.93 0.97 0.97 rg 42 54 476 105 re f\n0.02 0.39 0.39 rg BT /B 12 Tf 56 124 Td (FIELD TIP) Tj ET\n0.07 0.15 0.24 rg BT /R 18 Tf 56 84 Td ({end}) Tj ET\n"));
        let stream = pdf.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        let mut page = dictionary! {
            "Type"=>"Page","Parent"=>root,"MediaBox"=>vec![0.into(),0.into(),560.into(),760.into()],
            "Resources"=>dictionary!{"Font"=>dictionary!{"R"=>regular,"B"=>bold}},
            "Contents"=>stream
        };
        if i == 0 {
            page.set("Annots", links.clone());
        }
        pdf.objects.insert(pages[i], page.into());
    }
    pdf.objects.insert(
        root,
        dictionary! {
            "Type"=>"Pages","Count"=>3,"Kids"=>pages.map(O::Reference).to_vec()
        }
        .into(),
    );
    let catalog = pdf.add_object(dictionary! {"Type"=>"Catalog","Pages"=>root});
    pdf.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes)?;
    Ok(bytes)
}

pub(super) fn verify(engine: &Engine) -> Result<()> {
    use links::{Target, View};
    let bytes = fixture()?;
    let mut doc = Document::new(engine.load_pdf_from_byte_vec(bytes.clone(), None)?, None);
    let check = |layer: PageText| {
        assert_eq!(layer.links.len(), 4);
        assert!(layer.links[0].hit(pos2(0.2, 0.345)));
        assert_eq!(
            layer.links[0].target,
            Target::Page {
                page: 2,
                view: View::Page,
                top: 0.
            }
        );
        let Target::Page {
            page: 1,
            view: View::Width,
            top,
        } = layer.links[1].target
        else {
            panic!("unexpected FitH link {:?}", layer.links[1].target)
        };
        assert!((top - 160. / 760.).abs() < 0.002, "got {top}");
        assert!(
            matches!(&layer.links[2].target, Target::Web(url) if url.host_str()==Some("example.invalid"))
        );
        assert_eq!(layer.links[3].target, Target::Unsupported);
    };
    let a = text_layer(&doc.pdf, 0)?;
    let b = text_layer(&doc.pdf, 1)?;
    let span = TextSpan {
        anchor: (0, a.matches("Start")[0].anchor),
        end: (1, b.matches("breakwater")[0].end),
    };
    check(a);
    let Event::CopiedSelection(copy) = doc.handle(engine, Request::CopySpan(span))? else {
        unreachable!()
    };
    assert!(
        copy.starts_with("Start at the old stone pier") && copy.ends_with("breakwater"),
        "{copy}"
    );
    doc.handle(
        engine,
        Request::Edit(
            0,
            Edit::MarkAcross(span, crate::review::Markup::Highlight, [120, 224, 172]),
        ),
    )?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("linked.pdf");
    doc.save(&path)?;
    let reopened = open(engine, path)?;
    check(text_layer(&reopened.pdf, 0)?);
    if let Some(folder) = std::env::var_os("RDF_VERIFY_READING").map(PathBuf::from) {
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join("Reading.pdf"), bytes)?;
        std::fs::write(folder.join("ExpectedCopy.txt"), copy)?;
    }
    Ok(())
}
