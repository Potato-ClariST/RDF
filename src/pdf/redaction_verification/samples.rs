use super::*;
use crate::placed_text::Font;
use lopdf::{Dictionary, Document, Object, Stream, dictionary};

fn pattern(pdf: &mut Document) -> lopdf::ObjectId {
    let mut image = Vec::new();
    for y in 0..48 {
        for x in 0..48 {
            let rgb = if (14..34).contains(&x) && (14..34).contains(&y) {
                [219, 22, 174]
            } else {
                [41, 109, 143]
            };
            image.extend(rgb);
        }
    }
    pdf.add_object(Stream::new(
        dictionary! {
            "Type"=>"XObject","Subtype"=>"Image","Width"=>48,"Height"=>48,"ColorSpace"=>"DeviceRGB",
            "BitsPerComponent"=>8,"Alt"=>Object::string_literal("BLOCK_SHARED_IMAGE"),
        },
        image,
    ))
}

pub(super) fn source() -> Result<(Vec<u8>, bool)> {
    let mut pdf = Document::with_version("1.7");
    let tree = pdf.new_object_id();
    let mut pages = Vec::new();
    let font = |pdf: &mut Document, name: &str| {
        pdf.add_object(dictionary! {
            "Type"=>"Font","Subtype"=>"Type1","BaseFont"=>name,"Encoding"=>"WinAnsiEncoding"
        })
    };
    let heading = font(&mut pdf, "Helvetica-Bold");
    let regular = font(&mut pdf, "Helvetica");
    let mono = font(&mut pdf, "Courier");
    let mut fonts = dictionary! {"Title"=>heading,"Body"=>regular,"Code"=>mono};
    let mixed = "公開資訊    機密    文件存檔";
    let (line, has_local) = if let Ok((face, id)) = Font::build(&mut pdf, mixed, false) {
        fonts.set("F0", id);
        (
            face.line(mixed, 19., PdfMatrix::new(1., 0., 0., 1., 42., 318.))?,
            true,
        )
    } else {
        (
            "BT /Code 19 Tf 42 318 Td (OPEN    BLOCK    KEEP) Tj ET".into(),
            false,
        )
    };
    let image = pattern(&mut pdf);
    let nested=pdf.add_object(Stream::new(dictionary!{
        "Type"=>"XObject","Subtype"=>"Form","BBox"=>vec![0.into(),0.into(),280.into(),64.into()],
        "Resources"=>dictionary!{"Font"=>fonts.clone()},
    },b"BT /Code 18 Tf 14 16 Td (BLOCK_NESTED_SECRET) Tj ET".to_vec()));
    let wrapper=pdf.add_object(Stream::new(dictionary!{
        "Type"=>"XObject","Subtype"=>"Form","BBox"=>vec![0.into(),0.into(),280.into(),64.into()],
        "Resources"=>dictionary!{"XObject"=>dictionary!{"Child"=>nested}},
    },b"q /Child Do Q".to_vec()));
    let resources = pdf.add_object(dictionary! {
        "Font"=>fonts,"XObject"=>dictionary!{"Photo"=>image,"Outer"=>wrapper},
    });
    let uri=pdf.add_object(dictionary!{
        "Type"=>"Annot","Subtype"=>"Link","Rect"=>vec![42.into(),272.into(),220.into(),302.into()],
        "Border"=>vec![0.into(),0.into(),0.into()],
        "A"=>dictionary!{"S"=>"URI","URI"=>Object::string_literal("https://example.invalid/BLOCK_LINK")},
        "Contents"=>Object::string_literal("BLOCK_NOTE"),
    });
    let field=pdf.add_object(dictionary!{
        "Type"=>"Annot","Subtype"=>"Widget","FT"=>"Tx","F"=>2,
        "T"=>Object::string_literal("BLOCK_FIELD_NAME"),"V"=>Object::string_literal("BLOCK_FIELD_VALUE"),
        "Rect"=>vec![60.into(),140.into(),130.into(),158.into()],
    });
    let first = r#"
        BT /Title 26 Tf 42 438 Td (PUBLIC FIELD NOTES) Tj ET
        BT /Code 20 Tf 42 365 Td (KEEP   HIDE739   TAIL) Tj ET
        BT /Body 18 Tf 42 281 Td (Reference number SAFE-24) Tj ET
        q 0 0 0 RG 2 w 42 245 m 375 245 l S Q
        q 0 0 1 rg 42 64 110 70 re f Q
        q 70 0 0 70 220 60 cm /Photo Do Q
        q 70 0 0 70 310 60 cm /Photo Do Q
        q 0 0 0 RG 2 w 180 65 m 400 65 l S Q
        q BT /Body 12 Tf 3 Tr 42 187 Td (BLOCK_INVISIBLE) Tj ET Q
        q 0 0 1 1 re W n BT /Body 12 Tf 43 164 Td (BLOCK_CLIP) Tj ET Q
        q BT /Body 12 Tf 42 214 Td (BLOCK_BEHIND) Tj ET 1 1 1 rg 36 200 230 30 re f Q
        BT /Body 14 Tf 540 12 Td (BLOCK_OFFPAGE) Tj ET
    "#;
    let rotated = r#"
        BT /Body 21 Tf 48 415 Td (Rotated public) Tj ET
        BT /Code 18 Tf 48 335 Td (BLOCK_ROTATED) Tj ET
        q 1 0 0 1 48 200 cm /Outer Do Q
        q 0 0 0 rg 45 72 122 50 re f Q
        BT /Body 11 Tf 45 4 Td (BLOCK_CROPPED) Tj ET
    "#;
    let bilingual = format!("BT /Body 20 Tf 42 438 Td (Public English) Tj ET\n{line}");
    let untouched = r#"
        BT /Title 24 Tf 42 438 Td (UNTOUCHED PAGE) Tj ET
        BT /Body 16 Tf 42 395 Td (Keep these words and drawing.) Tj ET
        q 0 0 0 rg 42 274 155 42 re f Q
        q 1 0 0 rg 0 0 0 RG 2 w 238 274 118 42 re B Q
        q 0 0 1 RG 3 w 42 158 300 38 re S Q
    "#;
    let scan = "q 300 0 0 300 60 80 cm /Photo Do Q";
    for (index, commands) in [first, rotated, &bilingual, untouched, scan]
        .into_iter()
        .enumerate()
    {
        let contents = pdf.add_object(Stream::new(Dictionary::new(), commands.as_bytes().to_vec()));
        let mut page = dictionary! {
            "Type"=>"Page","Parent"=>tree,
            "MediaBox"=>vec![0.into(),0.into(),420.into(),500.into()],
            "Resources"=>resources,"Contents"=>contents,
        };
        if index == 0 {
            page.set("Annots", vec![uri.into(), field.into()]);
            page.set("Thumb", image);
        }
        if index == 1 {
            page.set("Rotate", 90);
            page.set(
                "CropBox",
                vec![15.into(), 25.into(), 405.into(), 475.into()],
            );
        }
        let id = pdf.add_object(page);
        pages.push(Object::Reference(id));
    }
    pdf.objects.insert(
        tree,
        dictionary! {"Type"=>"Pages","Count"=>pages.len() as i64,"Kids"=>pages}.into(),
    );
    let root = pdf.add_object(dictionary! {
        "Type"=>"Catalog","Pages"=>tree,
        "AcroForm"=>dictionary!{"Fields"=>vec![field.into()]},
    });
    pdf.trailer.set("Root", root);
    let info = pdf.add_object(dictionary! {"Author"=>Object::string_literal("BLOCK_PROPERTIES")});
    pdf.trailer.set("Info", info);
    pdf.add_object(Stream::new(Dictionary::new(), b"BLOCK_ORPHAN\n".repeat(16)));
    let mut bytes = Vec::new();
    pdf.compress();
    pdf.save_to(&mut bytes)?;
    Ok((bytes, has_local))
}

pub(super) fn marks(pdf: &PdfDocument<'_>) -> Result<Vec<Mark>> {
    let mut out = Vec::new();
    for (index, l, b, r, t) in [
        (0, 120., 350., 217., 387.),
        (0, 217., 57., 293., 133.),
        (1, 42., 323., 230., 357.),
        (1, 43., 195., 334., 265.),
        (4, 139., 159., 281., 301.),
    ] {
        let page = pdf.pages().get(index)?;
        let rect = PdfRect::new_from_values(b, l, t, r);
        out.push(Mark {
            page: index,
            bounds: viewport_bounds(&page, rect)?,
        });
    }
    let page = pdf.pages().get(2)?;
    let text = page.text()?;
    let mut private = Rect::NOTHING;
    for ch in text.chars().iter() {
        if matches!(
            ch.unicode_char(),
            Some('機' | '密' | 'B' | 'L' | 'O' | 'C' | 'K')
        ) && ch.origin_y()?.value < 350.
        {
            let bounds = viewport_bounds(&page, ch.tight_bounds()?)?;
            if (0.28..0.53).contains(&bounds.center().x) {
                private = private.union(bounds);
            }
        }
    }
    ensure!(private.is_positive(), "Expected a synthetic private span");
    out.push(Mark {
        page: 2,
        bounds: private.expand(0.011),
    });
    Ok(out)
}

pub(super) fn quarter_turns() -> Result<Vec<u8>> {
    let mut pdf = Document::with_version("1.7");
    let tree = pdf.new_object_id();
    let mono = pdf.add_object(dictionary! {
        "Type"=>"Font", "Subtype"=>"Type1", "BaseFont"=>"Courier", "Encoding"=>"WinAnsiEncoding",
    });
    let commands = b"BT /Code 20 Tf 42 365 Td (KEEP   HIDE739   TAIL) Tj ET
        q 0 0 0 RG 2 w 42 245 m 375 245 l S Q
        BT /Code 12 Tf 42 6 Td (BLOCK_CROPPED) Tj ET";
    let contents = pdf.add_object(Stream::new(Dictionary::new(), commands.to_vec()));
    let mut kids = Vec::new();
    for angle in [0, 90, 180, 270] {
        let id = pdf.add_object(dictionary! {
            "Type"=>"Page", "Parent"=>tree, "Rotate"=>angle, "Contents"=>contents,
            "Resources"=>dictionary!{"Font"=>dictionary!{"Code"=>mono}},
            "MediaBox"=>vec![(-12).into(),(-9).into(),420.into(),500.into()],
            "CropBox"=>vec![15.into(),25.into(),405.into(),475.into()],
        });
        kids.push(Object::Reference(id));
    }
    pdf.objects.insert(
        tree,
        dictionary! {"Type"=>"Pages","Count"=>4,"Kids"=>kids}.into(),
    );
    let root = pdf.add_object(dictionary! {"Type"=>"Catalog","Pages"=>tree});
    pdf.trailer.set("Root", root);
    let mut out = Vec::new();
    pdf.save_to(&mut out)?;
    Ok(out)
}
