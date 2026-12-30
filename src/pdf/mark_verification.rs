//! Synthetic artwork only. Exercise the worker on rotated, cropped pages over
//! colored paper so a lost alpha channel is immediately visible.
use super::*;
use crate::marks::{Art, Placement, Symbol};

fn fixture() -> Result<Vec<u8>> {
    use lopdf::{Document, Object, Stream, dictionary};
    let mut doc = Document::with_version("1.7");
    let tree = doc.new_object_id();
    let mut pages = Vec::new();
    for turn in [0, 90, 180, 270] {
        let contents = doc.add_object(Stream::new(
            dictionary! {},
            b"0.72 0.9 0.8 rg 0 0 432 632 re f".to_vec(),
        ));
        let page = doc.add_object(dictionary! {
            "Type"=>"Page","Parent"=>tree,
            "MediaBox"=>vec![0.into(),0.into(),432.into(),632.into()],
            "CropBox"=>vec![16.into(),16.into(),416.into(),616.into()],
            "Rotate"=>turn,"Resources"=>dictionary!{},"Contents"=>contents,
        });
        pages.push(Object::Reference(page));
    }
    doc.set_object(tree, dictionary! {"Type"=>"Pages","Kids"=>pages,"Count"=>4});
    let root = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>tree});
    doc.trailer.set("Root", root);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes)?;
    Ok(bytes)
}

pub(super) fn verify(engine: &Engine) -> Result<()> {
    let source = fixture()?;
    let mut doc = Document::new(engine.load_pdf_from_byte_slice(&source, None)?, None);
    let temp = tempfile::tempdir()?;
    let directory = std::env::var_os("RDF_VERIFY_MARKS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| temp.path().to_path_buf());
    std::fs::create_dir_all(&directory)?;
    verify_scan(engine, &directory)?;
    std::fs::write(directory.join("Mark-paper.pdf"), &source)?;
    let signature = Arc::new(Art::draw(&[
        vec![
            pos2(30., 140.),
            pos2(180., 34.),
            pos2(70., 249.),
            pos2(240., 122.),
            pos2(275., 197.),
            pos2(310., 100.),
            pos2(350., 171.),
            pos2(530., 155.),
        ],
        vec![pos2(55., 237.), pos2(575., 201.)],
    ])?);
    let path = directory.join("Example-signature.png");
    std::fs::write(&path, &*signature.png()?)?;
    let imported = Arc::new(Art::import(&path)?);
    for page in 0..4 {
        let layer = text_layer(&doc.pdf, page)?;
        let previous = doc.pdf.pages().get(page)?.objects().len();
        let size = layer.size;
        let place = |art: Arc<Art>, x, y, width| {
            Request::Edit(
                page,
                Edit::PlaceMark(Placement {
                    bounds: art.bounds(size, pos2(x, y), width),
                    art,
                }),
            )
        };
        let circle = Arc::new(Symbol::Circle.art());
        let circle_at = || place(circle.clone(), 0.5, 0.5, 80.);
        doc.access.edit = false;
        doc.access.fill = true;
        assert!(doc.handle(engine, circle_at()).is_err());
        doc.access.edit = true;
        let Event::Updated(_, Refresh::PlacedMark(p, item)) = doc.handle(engine, circle_at())?
        else {
            anyhow::bail!("missing object selection")
        };
        assert_eq!(p, page);
        assert_eq!(item.index, previous);
        assert_eq!(item.kind, page_objects::Kind::Image);
        let layer = text_layer(&doc.pdf, page)?;
        let object = *layer.objects.last().context("missing circle")?;
        assert_eq!(object.index, item.index);
        assert!((object.bounds.center() - pos2(0.5, 0.5)).length() < 0.001);
        let key = Render { page, width: 800 };
        let preview = draw(&doc.pdf, key)?;
        let [w, h] = preview.size;
        assert_eq!(
            preview[(w / 2, h / 2)],
            preview[(3, 3)],
            "circle lost transparency at rotation {page}"
        );
        assert!(preview.pixels.iter().any(|p| p.r() < 65));
        let moved = Rect::from_center_size(pos2(0.72, 0.71), object.bounds.size() * 0.65);
        doc.handle(
            engine,
            Request::Edit(
                page,
                Edit::Object(page_objects::Edit {
                    item: object,
                    change: page_objects::Change::Transform(moved),
                }),
            ),
        )?;
        let resized = draw(&doc.pdf, key)?;
        assert!(resized.pixels != preview.pixels);
        doc.handle(engine, Request::Undo)?;
        assert!(draw(&doc.pdf, key)?.pixels == preview.pixels);
        doc.handle(engine, Request::Undo)?;
        assert!(text_layer(&doc.pdf, page)?.objects.is_empty());
        doc.handle(engine, Request::Redo)?;
        doc.handle(engine, Request::Redo)?;
        assert!(draw(&doc.pdf, key)?.pixels == resized.pixels);
        doc.handle(engine, place(signature.clone(), 0.35, 0.2, 133.))?;
        doc.handle(engine, place(imported.clone(), 0.75, 0.20, 58.))?;
        for (n, (symbol, _)) in Symbol::ALL.into_iter().enumerate() {
            doc.handle(
                engine,
                place(Arc::new(symbol.art()), 0.14 + 0.18 * n as f32, 0.41, 29.),
            )?;
        }
        assert_eq!(text_layer(&doc.pdf, page)?.objects.len(), 8);
    }
    let output = directory.join("Mark-result.pdf");
    doc.save(&output)?;
    let saved = open(engine, output)?;
    assert!(saved.pdf.signatures().is_empty());
    for page in 0..4 {
        assert_eq!(text_layer(&saved.pdf, page)?.objects.len(), 8);
        let key = Render { page, width: 670 };
        assert!(draw(&doc.pdf, key)?.pixels == draw(&saved.pdf, key)?.pixels);
    }
    Ok(())
}

fn verify_scan<'a>(engine: &'a Engine, directory: &Path) -> Result<()> {
    use lopdf::{Object, Stream, dictionary};
    let mut data = lopdf::Document::with_version("1.7");
    let tree = data.new_object_id();
    let font =
        data.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"});
    let image=data.add_object(Stream::new(dictionary!{"Type"=>"XObject","Subtype"=>"Image","ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8,"Width"=>2,"Height"=>2},vec![225;12]));
    // Both the scanned page and a small, separately tagged ordinary image
    // intersect the same hidden text as the new visual signature.
    let content=data.add_object(Stream::new(dictionary!{},
        b"q 400 0 0 600 0 0 cm /I Do Q /Artifact BMC q 80 0 0 80 160 260 cm /I Do Q EMC BT /F1 23 Tf 3 Tr 160 290 Td (Example) Tj ET".to_vec()));
    let page=data.add_object(dictionary!{"Type"=>"Page","Parent"=>tree,"MediaBox"=>vec![0.into(),0.into(),400.into(),600.into()],
        "Resources"=>dictionary!{"Font"=>dictionary!{"F1"=>font},"XObject"=>dictionary!{"I"=>image}},"Contents"=>content});
    data.set_object(
        tree,
        dictionary! {"Type"=>"Pages","Count"=>1,"Kids"=>vec![Object::Reference(page)]},
    );
    let root = data.add_object(dictionary! {"Type"=>"Catalog","Pages"=>tree});
    data.trailer.set("Root", root);
    let input = directory.join("Mark-OCR-input.pdf");
    data.save(&input)?;
    let mut doc = open(engine, input)?;
    let layer = |d: &mut Document<'a>| -> Result<PageText> {
        let Event::TextLayer(_, layer) = d.handle(engine, Request::ReadText(0))? else {
            anyhow::bail!("missing layer")
        };
        layer
    };
    let before = layer(&mut doc)?;
    assert_eq!(before.pictures.len(), 2);
    assert!(before.objects.is_empty());
    let art = Arc::new(Symbol::Check.art());
    doc.handle(
        engine,
        Request::Edit(
            0,
            Edit::PlaceMark(Placement {
                bounds: art.bounds(before.size, pos2(0.5, 0.5), 80.),
                art,
            }),
        ),
    )?;
    let after = layer(&mut doc)?;
    assert_eq!(after.pictures.len(), 3);
    assert_eq!(after.objects.len(), 1);
    let mark = after.objects[0];
    assert_eq!(mark.index, 3);
    assert_eq!(mark.bounds, before.pictures[1].bounds);
    let edit = |item, change| Request::Edit(0, Edit::Object(page_objects::Edit { item, change }));
    for picture in before.pictures {
        let ordinary = page_objects::Item {
            index: picture.index,
            bounds: picture.bounds,
            kind: page_objects::Kind::Image,
        };
        assert!(
            doc.handle(engine, edit(ordinary, page_objects::Change::Remove))
                .is_err()
        );
    }
    let dest = Rect::from_center_size(pos2(0.51, 0.5), mark.bounds.size() * 0.8);
    doc.handle(engine, edit(mark, page_objects::Change::Transform(dest)))?;
    let path = directory.join("Mark-OCR-result.pdf");
    doc.save(&path)?;
    let mut saved = open(engine, path)?;
    let final_layer = layer(&mut saved)?;
    assert_eq!(final_layer.objects.len(), 1);
    let moved = final_layer.objects[0];
    assert!((moved.bounds.center() - dest.center()).length() < 0.0001);
    saved.handle(engine, edit(moved, page_objects::Change::Remove))?;
    assert!(layer(&mut saved)?.objects.is_empty());
    assert_eq!(layer(&mut saved)?.pictures.len(), 2);
    saved.handle(engine, Request::Undo)?;
    assert_eq!(layer(&mut saved)?.objects, [moved]);
    Ok(())
}
