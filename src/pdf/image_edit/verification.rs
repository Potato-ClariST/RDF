//! Synthetic PDFium verification shared by the integration test. Each
//! invocation references one transparent XObject twice and on another page.
use super::*;
use eframe::egui::Color32;
use image::{Rgb, RgbImage, Rgba};
use lopdf::{Object, Stream, dictionary};

fn fixture(rotation: i32, style: &str) -> Result<Vec<u8>> {
    let mut pdf = lopdf::Document::with_version("1.7");
    let pages = pdf.new_object_id();
    let font =
        pdf.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"});
    let pixels = RgbImage::from_fn(120, 80, |x, _y| {
        if x < 60 {
            Rgb([240, 20, 30])
        } else {
            Rgb([10, 40, 240])
        }
    });
    let mask = image::GrayImage::from_fn(120, 80, |_, y| {
        image::Luma([if y < 20 {
            0
        } else if y < 40 {
            128
        } else {
            255
        }])
    });
    let alpha = pdf.add_object(Stream::new(
        dictionary! {
            "Type"=>"XObject","Subtype"=>"Image","ColorSpace"=>"DeviceGray","BitsPerComponent"=>8,
            "Width"=>120,"Height"=>80
        },
        mask.into_raw(),
    ));
    let image = pdf.add_object(Stream::new(
        dictionary! {
            "Type"=>"XObject","Subtype"=>"Image","ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8,
            "Width"=>120,"Height"=>80,"SMask"=>alpha
        },
        pixels.into_raw(),
    ));
    let resources = pdf.add_object(dictionary! {
        "XObject"=>dictionary!{"I"=>image},"Font"=>dictionary!{"F"=>font}
    });
    let first = match style {
        "signature" => "120 0 0 80 40 90 cm /RDFFillAndSign BMC /I Do EMC",
        "tagged" => "120 0 0 80 40 90 cm /Figure BMC /I Do EMC",
        "clip" => "120 0 0 80 40 90 cm 0 0 .75 1 re W n /I Do",
        "skew" => "120 5 0 80 40 90 cm /I Do",
        "mirror" => "-120 0 0 80 160 90 cm /I Do",
        "turned" => "0 -120 80 0 40 190 cm /I Do",
        _ => "120 0 0 80 40 90 cm /I Do",
    };
    let extra = if style == "ocr" {
        "BT /F 12 Tf 3 Tr 50 122 Td (Hidden) Tj ET"
    } else {
        ""
    };
    let stream = format!(
        "q 0.2 0.8 0.2 rg 0 0 400 300 re f Q\nq {first} Q\nq 120 0 0 80 220 90 cm /I Do Q\nq 0 0 0 rg 111 115 9 12 re f Q\nBT /F 13 Tf 42 220 Td (Keep this text) Tj ET\n{extra}\n"
    );
    let contents = pdf.add_object(Stream::new(dictionary! {}, stream.into_bytes()));
    let mut children = Vec::new();
    for _ in 0..2 {
        let page = pdf.add_object(dictionary! {
            "Type"=>"Page","Parent"=>pages,"Resources"=>resources,"Contents"=>contents,
            "MediaBox"=>vec![0.into(),0.into(),400.into(),300.into()],
            "CropBox"=>vec![10.into(),10.into(),390.into(),290.into()],"Rotate"=>rotation
        });
        children.push(Object::Reference(page));
    }
    pdf.objects.insert(
        pages,
        dictionary! {"Type"=>"Pages","Count"=>2,"Kids"=>children}.into(),
    );
    let root = pdf.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    pdf.trailer.set("Root", root);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes)?;
    Ok(bytes)
}

fn document<'a>(engine: &'a Engine, rotation: i32, style: &str) -> Result<Document<'a>> {
    let source = Source::new(fixture(rotation, style)?);
    let mut doc = Document::new(source.open(engine, None)?, None);
    doc.source = Some(source);
    Ok(doc)
}

fn first(doc: &Document<'_>) -> Result<Item> {
    let page = doc.pdf.pages().get(0)?;
    let (index, object) = page
        .objects()
        .iter()
        .enumerate()
        .find(|(_, o)| o.as_image_object().is_some())
        .context("missing image")?;
    Ok(Item {
        index,
        kind: Kind::Image,
        bounds: viewport_bounds(&page, object.bounds()?.to_rect())?,
    })
}

fn plan<'a>(
    doc: &mut Document<'a>,
    engine: &'a Engine,
    path: Option<&Path>,
) -> Result<(Box<Draft>, ColorImage)> {
    let selected = first(doc)?;
    let Event::PicturePreview(draft, preview) = doc.handle(
        engine,
        Request::PreparePicture(0, selected, path.map(Path::to_owned)),
    )?
    else {
        anyhow::bail!("missing preview")
    };
    Ok((draft, preview))
}

fn pixel(image: &ColorImage, area: Rect, u: f32, v: f32) -> Color32 {
    let p = area.min + area.size() * vec2(u, v);
    image[(
        (p.x * image.width() as f32) as usize,
        (p.y * image.height() as f32) as usize,
    )]
}

fn similar(a: Color32, b: Color32) {
    assert!(
        a.to_array()
            .into_iter()
            .zip(b.to_array())
            .all(|(x, y)| x.abs_diff(y) <= 4),
        "{a:?} != {b:?}"
    );
}

fn frame(doc: &Document<'_>, page: i32) -> Result<ColorImage> {
    let width = doc.pdf.pages().get(page)?.width().value as i32 * 2;
    draw(&doc.pdf, Render { page, width })
}

fn outside_unchanged(before: &ColorImage, after: &ColorImage, item: Item) {
    assert_eq!(before.size, after.size);
    let extent = vec2(before.width() as f32, before.height() as f32);
    let area = Rect::from_min_max(
        (item.bounds.min.to_vec2() * extent).to_pos2(),
        (item.bounds.max.to_vec2() * extent).to_pos2(),
    )
    .expand(2.);
    for (i, (a, b)) in before.pixels.iter().zip(&after.pixels).enumerate() {
        if a != b {
            let point = pos2((i % before.width()) as f32, (i / before.width()) as f32);
            assert!(
                area.contains(point),
                "changed outside selected picture {point:?} vs {area:?}"
            );
        }
    }
}

fn verify_foreground(doc: &Document<'_>, frame: &ColorImage) -> Result<()> {
    let page = doc.pdf.pages().get(0)?;
    let over = page
        .objects()
        .iter()
        .find_map(|obj| {
            if obj.as_path_object().is_some() {
                let bounds = viewport_bounds(&page, obj.bounds().ok()?.to_rect()).ok()?;
                if bounds.width() < 0.1 && bounds.height() < 0.1 {
                    return Some(bounds);
                }
            }
            None
        })
        .context("missing vector overlay")?;
    assert_eq!(pixel(frame, over, 0.5, 0.5), Color32::BLACK);
    Ok(())
}

fn replace_file(path: &Path) -> Result<()> {
    RgbaImage::from_fn(96, 96, |x, y| {
        if x < 24 || y < 24 {
            Rgba([0, 0, 0, 0])
        } else {
            Rgba([245, 175, 5, 255])
        }
    })
    .save(path)?;
    Ok(())
}

pub(in crate::pdf) fn verify(engine: &Engine) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let directory = std::env::var_os("RDF_VERIFY_PICTURES_DIR")
        .map_or_else(|| temp.path().to_owned(), PathBuf::from);
    let photo = directory.join("replacement.png");
    replace_file(&photo)?;
    verify_created(engine, temp.path(), &photo)?;
    verify_second(engine, &photo)?;
    let crop = Rect::from_min_max(pos2(0.5, 0.), pos2(1., 1.));
    for (turn, style) in [
        (0, "plain"),
        (90, "plain"),
        (180, "plain"),
        (270, "plain"),
        (0, "mirror"),
        (90, "turned"),
    ] {
        let mut doc = document(engine, turn, style)?;
        let old = first(&doc)?;
        let original = frame(&doc, 0)?;
        let other = frame(&doc, 1)?;
        let (draft, preview) = plan(&mut doc, engine, None)?;
        let path = |label: &str| directory.join(format!("{label}-{style}-{turn}.pdf"));
        doc.save(&path("Input"))?;
        let expected = ImageSource::Picture(crate::page_text::Picture {
            index: old.index,
            bounds: old.bounds,
        })
        .render(engine, &doc.pdf, 0, &crate::job::Job::default())?;
        for x in [0.1, 0.3, 0.7, 0.9] {
            for y in [0.1, 0.3, 0.7, 0.9] {
                similar(pixel(&expected, FULL, x, y), pixel(&preview, FULL, x, y));
            }
        }
        assert!(!doc.info().dirty && doc.undo.is_empty());
        let (stale, _) = plan(&mut doc, engine, Some(&photo))?;
        doc.handle(engine, Request::Edit(0, Edit::ModifyPicture(draft, crop)))?;
        let changed = first(&doc)?;
        assert!((changed.bounds.left() - old.bounds.center().x).abs() < 0.0004);
        assert!((changed.bounds.max - old.bounds.max).length() < 0.0004);
        let cropped = frame(&doc, 0)?;
        outside_unchanged(&original, &cropped, old);
        verify_foreground(&doc, &cropped)?;
        for x in [0.61, 0.72, 0.85] {
            for y in [0.11, 0.35, 0.6, 0.9] {
                similar(
                    pixel(&original, old.bounds, x, y),
                    pixel(&cropped, old.bounds, x, y),
                );
            }
        }
        assert!(cropped != original);
        assert!(frame(&doc, 1)? == other);
        assert!(
            doc.handle(engine, Request::Edit(0, Edit::ModifyPicture(stale, FULL)))
                .is_err()
        );
        assert_eq!(doc.undo.len(), 1);
        doc.save(&path("Cropped"))?;
        let reopened = open(engine, path("Cropped"))?;
        assert!(frame(&reopened, 0)? == cropped);

        let (replace, _) = plan(&mut doc, engine, Some(&photo))?;
        doc.handle(engine, Request::Edit(0, Edit::ModifyPicture(replace, FULL)))?;
        let new = first(&doc)?;
        assert!((new.bounds.center() - changed.bounds.center()).length() < 0.0004);
        let replaced = frame(&doc, 0)?;
        outside_unchanged(&original, &replaced, old);
        verify_foreground(&doc, &replaced)?;
        similar(
            pixel(&replaced, new.bounds, 0.1, 0.55),
            Color32::from_rgb(51, 204, 51),
        );
        similar(
            pixel(&replaced, new.bounds, 0.86, 0.83),
            Color32::from_rgb(245, 175, 5),
        );
        assert!(frame(&doc, 1)? == other);
        assert!(
            doc.pdf
                .pages()
                .get(0)?
                .text()?
                .all()
                .contains("Keep this text")
        );
        doc.save(&path("Replaced"))?;
        let reopened = open(engine, path("Replaced"))?;
        let saved = lopdf::Document::load(path("Replaced"))?;
        let resources = placed_text::page_resources(&saved, saved.page_iter().next().unwrap())?;
        assert_eq!(saved.get_dict_in_dict(&resources, b"XObject")?.len(), 2);
        assert!(frame(&reopened, 0)? == replaced);
        for (undo, expected) in [
            (true, &cropped),
            (true, &original),
            (false, &cropped),
            (false, &replaced),
        ] {
            doc.restore(engine, undo)?;
            assert!(&frame(&doc, 0)? == expected);
        }
    }
    for style in ["signature", "tagged", "ocr", "clip", "skew"] {
        let mut doc = document(engine, 0, style)?;
        let original = frame(&doc, 0)?;
        assert!(
            doc.inspect_picture(engine, 0, first(&doc)?).is_err(),
            "{style}"
        );
        assert!(plan(&mut doc, engine, None).is_err(), "{style}");
        assert!(plan(&mut doc, engine, Some(&photo)).is_err(), "{style}");
        assert!(doc.undo.is_empty() && !doc.info().dirty);
        assert!(frame(&doc, 0)? == original);
    }
    let mut doc = document(engine, 0, "plain")?;
    let (draft, _) = plan(&mut doc, engine, None)?;
    let mut other = document(engine, 0, "plain")?;
    assert!(
        other
            .handle(engine, Request::Edit(0, Edit::ModifyPicture(draft, crop)))
            .is_err()
    );
    let (draft, _) = plan(&mut doc, engine, None)?;
    assert!(
        doc.handle(
            engine,
            Request::Edit(0, Edit::ModifyPicture(draft, FULL.expand(0.4)))
        )
        .is_err()
    );
    doc.access.edit = false;
    assert!(plan(&mut doc, engine, Some(&photo)).is_err());
    assert!(doc.undo.is_empty() && other.undo.is_empty());
    Ok(())
}

fn verify_created(engine: &Engine, tmp: &Path, photo: &Path) -> Result<()> {
    let jpeg = tmp.join("replace.jpg");
    RgbImage::from_pixel(120, 80, Rgb([24, 68, 204])).save(&jpeg)?;
    let mut doc = Document::new(image_document(engine, std::slice::from_ref(&jpeg))?, None);
    let mut original = first(&doc)?;
    let (draft, preview) = plan(&mut doc, engine, None)?;
    similar(
        pixel(&preview, FULL, 0.5, 0.5),
        Color32::from_rgb(24, 68, 204),
    );
    let region = Rect::from_min_max(pos2(0.25, 0.25), pos2(0.75, 0.75));
    doc.handle(engine, Request::Edit(0, Edit::ModifyPicture(draft, region)))?;
    let cropped = first(&doc)?;
    assert!((original.bounds.center() - cropped.bounds.center()).length() < 0.0004);
    assert!(
        (cropped.bounds.size() - original.bounds.size() * 0.5)
            .abs()
            .max_elem()
            < 0.0004
    );
    let (draft, _) = plan(&mut doc, engine, Some(photo))?;
    doc.handle(engine, Request::Edit(0, Edit::ModifyPicture(draft, FULL)))?;
    original = first(&doc)?;
    let moved = original.bounds.translate(vec2(0.06, 0.05));
    doc.handle(
        engine,
        Request::Edit(
            0,
            Edit::Object(page_objects::Edit {
                item: original,
                change: page_objects::Change::Transform(moved),
            }),
        ),
    )?;
    let (draft, _) = plan(&mut doc, engine, Some(&jpeg))?;
    // Changing an external file after preview must not affect the edit.
    RgbImage::from_pixel(12, 80, Rgb([230, 4, 1])).save(&jpeg)?;
    doc.handle(engine, Request::Edit(0, Edit::ModifyPicture(draft, FULL)))?;
    let replaced = first(&doc)?;
    assert!((replaced.bounds.center() - moved.center()).length() < 0.0004);
    similar(
        pixel(&frame(&doc, 0)?, replaced.bounds, 0.5, 0.5),
        Color32::from_rgb(24, 68, 204),
    );
    let original_frame = frame(&doc, 0)?;
    let path = tmp.join("created.pdf");
    doc.save(&path)?;
    let reopened = open(engine, path)?;
    assert!(frame(&reopened, 0)? == original_frame);
    let bad = tmp.join("unreadable.png");
    std::fs::write(&bad, b"not a picture")?;
    assert!(plan(&mut doc, engine, Some(&bad)).is_err());
    RgbaImage::new(32, 24).save(&bad)?;
    assert!(plan(&mut doc, engine, Some(&bad)).is_err());
    assert_eq!(doc.undo.len(), 4);
    Ok(())
}

fn verify_second(engine: &Engine, photo: &Path) -> Result<()> {
    let mut doc = document(engine, 270, "plain")?;
    let second = {
        let page = doc.pdf.pages().get(0)?;
        let (index, object) = page
            .objects()
            .iter()
            .enumerate()
            .filter(|(_, o)| o.as_image_object().is_some())
            .nth(1)
            .unwrap();
        Item {
            index,
            kind: Kind::Image,
            bounds: viewport_bounds(&page, object.bounds()?.to_rect())?,
        }
    };
    let original = frame(&doc, 0)?;
    let other = frame(&doc, 1)?;
    let Event::PicturePreview(change, _) = doc.handle(
        engine,
        Request::PreparePicture(0, second, Some(photo.to_owned())),
    )?
    else {
        anyhow::bail!("no preview")
    };
    doc.handle(engine, Request::Edit(0, Edit::ModifyPicture(change, FULL)))?;
    let changed = frame(&doc, 0)?;
    assert!(original != changed);
    outside_unchanged(&original, &changed, second);
    assert!(frame(&doc, 1)? == other);
    Ok(())
}
