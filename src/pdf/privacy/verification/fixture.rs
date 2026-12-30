use anyhow::Result;
use lopdf::{Dictionary, Document, Object, Stream, dictionary, xref::XrefType};
use std::io::Write;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::pdf) enum Kind {
    Standard,
    Complex,
    Shared,
    Signed,
    Modern,
}

pub(in crate::pdf) fn fixture(kind: Kind) -> Result<Vec<u8>> {
    let mut pdf = Document::with_version("1.7");
    pdf.reference_table.cross_reference_type = XrefType::CrossReferenceTable;
    let pages = pdf.new_object_id();
    let first = pdf.new_object_id();
    let visible =
        pdf.add_object(dictionary! {"Type"=>"OCG","Name"=>Object::string_literal("Labels")});
    let private = pdf.add_object(
        dictionary! {"Type"=>"OCG","Name"=>Object::string_literal("PRIVATE_LAYER_NAME")},
    );
    let font =
        pdf.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"});
    let image = pdf.add_object(Stream::new(
        dictionary! {
            "Type"=>"XObject","Subtype"=>"Image","Width"=>5,"Height"=>1,"BitsPerComponent"=>8,
            "ColorSpace"=>"DeviceRGB",
        },
        b"PRIVATE_IMAGE01".to_vec(),
    ));
    let body = pdf.add_object(Stream::new(
        Dictionary::new(),
        br#"
        q 0.10 0.35 0.46 rg 40 315 360 85 re f Q
        BT /F1 24 Tf 1 1 1 rg 62 362 Td (Visible header) Tj ET
        /OC /Show BDC
            BT /F1 18 Tf 0.1 0.1 0.12 rg 42 258 Td (Preserve this text) Tj ET
            /OC /Hide BDC
              q 1 0 0 rg 50 110 300 75 re f Q
              q 120 0 0 80 120 210 cm /SecretPicture Do Q
              BT /F1 16 Tf 0 0 0 rg 40 40 Td (PRIVATE_LAYER_TEXT) Tj ET
            EMC
        EMC
    "#
        .to_vec(),
    ));
    let xmp=pdf.add_object(Stream::new(dictionary!{"Type"=>"Metadata","Subtype"=>"XML"},
        br#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:pdf="http://ns.adobe.com/pdf/1.3/" pdf:Keywords="PRIVATE_XMP_PACKET"/></rdf:RDF></x:xmpmeta>"#.to_vec()));
    let embedded = pdf.add_object(Stream::new(
        dictionary! {"Type"=>"EmbeddedFile","Subtype"=>"text/plain"},
        b"PRIVATE_ATTACHMENT_BYTES\n".repeat(12),
    ));
    let spec = pdf.add_object(dictionary! {
        "Type"=>"Filespec","F"=>Object::string_literal("PRIVATE_ATTACHMENT_NAME.txt"),
        "EF"=>dictionary!{"F"=>embedded}, "AFRelationship"=>"Data",
    });
    let tree = pdf.add_object(dictionary! {
        "Names"=>vec![Object::string_literal("PRIVATE_ATTACHMENT_NAME.txt"),spec.into()]
    });
    let names=pdf.add_object(dictionary!{
        "EmbeddedFiles"=>tree,
        "Dests"=>dictionary!{"Names"=>vec![Object::string_literal("keep-destination"),Object::Array(vec![first.into(),"Fit".into()])]},
    });
    let pin=pdf.add_object(dictionary!{
        "Type"=>"Annot","Subtype"=>"FileAttachment","FS"=>spec,"Rect"=>vec![42.into(),190.into(),65.into(),212.into()],
        "Contents"=>Object::string_literal("PRIVATE_ATTACHMENT_PIN"),
    });
    let reply=pdf.add_object(dictionary!{
        "Type"=>"Annot","Subtype"=>"Text","IRT"=>pin,"Rect"=>vec![70.into(),190.into(),92.into(),212.into()],
        "Contents"=>Object::string_literal("PRIVATE_ATTACHMENT_REPLY"),
    });
    let popup=pdf.add_object(dictionary!{
        "Type"=>"Annot","Subtype"=>"Popup","Parent"=>pin,"Rect"=>vec![42.into(),80.into(),154.into(),180.into()],
        "Contents"=>Object::string_literal("PRIVATE_ATTACHMENT_POPUP"),
    });
    pdf.get_dictionary_mut(pin)?.set("Popup", popup);
    let note = pdf.add_object(dictionary! {
        "Type"=>"Annot","Subtype"=>"Text","Rect"=>vec![300.into(),190.into(),322.into(),212.into()],
        "Contents"=>Object::string_literal("Visible note"),
    });
    let annotations = pdf.add_object(Object::Array(vec![
        pin.into(),
        reply.into(),
        popup.into(),
        note.into(),
    ]));
    let resources = pdf.add_object(dictionary! {
        "Font"=>dictionary!{"F1"=>font},
        "Properties"=>dictionary!{"Show"=>visible,"Hide"=>private},
        "XObject"=>dictionary!{"SecretPicture"=>image},
    });
    pdf.objects.insert(first,dictionary!{
        "Type"=>"Page","Parent"=>pages,"MediaBox"=>vec![0.into(),0.into(),440.into(),440.into()],
        "Resources"=>resources,"Contents"=>body,"Annots"=>annotations,"AF"=>vec![spec.into()],
    }.into());
    let body2 = pdf.add_object(Stream::new(
        Dictionary::new(),
        b"BT /F1 18 Tf 40 300 Td (Second page is retained) Tj ET".to_vec(),
    ));
    let second = pdf.add_object(dictionary! {
        "Type"=>"Page","Parent"=>pages,"MediaBox"=>vec![0.into(),0.into(),440.into(),440.into()],
        "Resources"=>dictionary!{"Font"=>dictionary!{"F1"=>font}},"Contents"=>body2,
    });
    pdf.objects.insert(
        pages,
        dictionary! {
            "Type"=>"Pages","Kids"=>vec![first.into(),second.into()],"Count"=>2,
        }
        .into(),
    );
    let mut oc = dictionary! {
        "OCGs"=>vec![visible.into(),private.into()],
        "D"=>dictionary!{"BaseState"=>"ON","OFF"=>vec![private.into()],
            "Order"=>vec![visible.into(),private.into()]},
    };
    if kind == Kind::Complex {
        oc.set(
            "Configs",
            vec![
                dictionary! {"BaseState"=>"OFF","Name"=>Object::string_literal("Alternative")}
                    .into(),
            ],
        );
    }
    let mut catalog = dictionary! {
        "Type"=>"Catalog","Pages"=>pages,"Metadata"=>xmp,"Names"=>names,
        "AF"=>vec![spec.into()],"OCProperties"=>oc,
    };
    let info =
        pdf.add_object(dictionary! {"Author"=>Object::string_literal("PRIVATE_OLD_REVISION")});
    if kind == Kind::Shared {
        catalog.set("PrivateReference", info);
    }
    if kind == Kind::Signed {
        let sig = pdf.add_object(dictionary! {
            "Type"=>"Sig","Filter"=>"Adobe.PPKLite","SubFilter"=>"adbe.pkcs7.detached",
            "Contents"=>Object::string_literal("Synthetic placeholder"),
            "ByteRange"=>vec![0.into(),1.into(),2.into(),1.into()],
        });
        let field = pdf.add_object(
            dictionary! {"FT"=>"Sig","V"=>sig,"T"=>Object::string_literal("Synthetic signature")},
        );
        catalog.set("AcroForm", dictionary! {"Fields"=>vec![field.into()]});
    }
    let root = pdf.add_object(catalog);
    pdf.trailer.set("Root", root);
    pdf.trailer.set("Info", info);
    pdf.add_object(Object::string_literal("PRIVATE_UNUSED_OBJECT"));
    pdf.add_object(Stream::new(
        Dictionary::new(),
        b"PRIVATE_UNUSED_STREAM\n".repeat(32),
    ));
    pdf.compress();
    let mut bytes = Vec::new();
    if kind == Kind::Modern {
        pdf.save_modern(&mut bytes)?;
    } else {
        pdf.save_to(&mut bytes)?;
        let previous = Document::load_mem(&bytes)?.xref_start;
        bytes.push(b'\n');
        let offset = bytes.len();
        writeln!(
            bytes,
            "{} 0 obj\n<< /Title (PRIVATE_CURRENT_INFO) >>\nendobj",
            info.0
        )?;
        let xref = bytes.len();
        writeln!(
            bytes,
            "xref\n0 1\n0000000000 65535 f \n{} 1\n{offset:010} 00000 n \ntrailer\n<< /Root {} 0 R /Info {} 0 R /Size {} /Prev {previous} >>\nstartxref\n{xref}\n%%EOF",
            info.0,
            root.0,
            info.0,
            pdf.max_id + 1
        )?;
    }
    Ok(bytes)
}
