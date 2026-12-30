use super::*;
use crate::placed_text::Font;
use lopdf::{Document as Pdf, Object, Stream, dictionary};
use std::{
    fs,
    io::{Cursor, Read},
};

impl Preview {
    pub(crate) fn for_dialog_test() -> Box<Self> {
        let options = Options {
            format: Format::Word,
            pages: vec![0, 1],
        };
        let pages = options
            .pages
            .iter()
            .map(|&source| {
                let size = vec2(540., 720.);
                let bounds = Rect::from_min_size(Pos2::ZERO, size);
                let mut blocks = vec![Block {
                    bounds,
                    content: Content::Picture(Picture {
                        png: vec![],
                        thumbnail: ColorImage::filled([190, 110], eframe::egui::Color32::BLUE),
                    }),
                }];
                let kind = if source == 0 {
                    blocks.push(Block {
                        bounds,
                        content: Content::Paragraph(Text {
                            value: "城市與海岸".into(),
                            style: Style {
                                size: 14.,
                                rgb: [0; 3],
                                bold: false,
                            },
                        }),
                    });
                    Kind::Editable
                } else {
                    Kind::Scan
                };
                Page {
                    source,
                    size,
                    blocks,
                    kind,
                    upright: false,
                    simplified: false,
                    annotated: false,
                }
            })
            .collect();
        let candidate = Candidate {
            tab: 3,
            revision: 0,
            format: Format::Word,
            bytes: Source::new(vec![0; 1500]),
        };
        Box::new(Self {
            candidate,
            options,
            pages,
        })
    }
}

// Synthetic landscape, no image assets or network input.
fn coast() -> Vec<u8> {
    image::RgbImage::from_fn(480, 180, |x, y| {
        let wave = ((x as f32 * 0.035).cos() * 13.) as i32;
        let c = if (x as i32 - 354).pow(2) + (y as i32 - 48).pow(2) < 27 * 27 {
            [246, 157, 85]
        } else if y > 125 {
            [23, 112, 140]
        } else if y as i32 > 106 + wave {
            [15, 78, 101]
        } else if y as i32 > 75 - wave {
            [104, 166, 169]
        } else {
            [210, 235, 232]
        };
        image::Rgb(c)
    })
    .into_raw()
}

fn sample() -> Result<(Vec<u8>, bool)> {
    let mut pdf = Pdf::with_version("1.7");
    let root = pdf.new_object_id();
    let title = "城市與海岸";
    let (font, font_id, cjk) = match Font::build(&mut pdf, title, false) {
        Ok((font, id)) => (font, id, true),
        Err(_) => {
            let (font, id) = Font::build(&mut pdf, "City and Coast", false)?;
            (font, id, false)
        }
    };
    let title = font.line(
        if cjk { title } else { "City and Coast" },
        32.,
        PdfMatrix::new(1., 0., 0., 1., 60., 650.),
    )?;
    let regular =
        pdf.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"});
    let bold = pdf
        .add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica-Bold"});
    let photo = pdf.add_object(Stream::new(
        dictionary! {"Type"=>"XObject","Subtype"=>"Image",
        "Width"=>480,"Height"=>180,"ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8},
        coast(),
    ));
    let mut children = vec![];
    for (n, angle) in [0, 90, 180, 270, 90, 0, 0].into_iter().enumerate() {
        let mut content = String::new();
        match n{
            0..=3=>{
                content.push_str(&format!("0.05 0.24 0.34 rg {title}\nBT /F2 11 Tf 60 704 Td (FIELD NOTES  /  0{}) Tj ET\n",n+1));
                content.push_str("BT /F1 13 Tf 60 618 Td (Harbour study <east> & islands) Tj ET\nq 480 0 0 180 60 406 cm /Coast Do Q\n");
                for (row,values) in [["Site","Depth","Status"],["East","12 m","Clear"],["Bay","08 m","=1+1"]].iter().enumerate(){
                    for (col,value) in values.iter().enumerate(){
                        let x=60+170*col;
                        let y=350-34*row;
                        let f=if row==0{2}else{1};
                        content.push_str(&format!("BT /F{f} 14 Tf {x} {y} Td ({value}) Tj ET\n"));
                    }
                }
                content.push_str("0.05 0.45 0.4 rg 60 334 480 1 re f\nBT /F1 11 Tf 60 180 Td (Sample report - local test) Tj ET\nBT /F1 11 Tf 0 4 Td (OUTSIDE_CROP) Tj ET\n");
            }
            4=>content.push_str("q 480 0 0 180 60 406 cm /Coast Do Q\nBT /F1 11 Tf 3 Tr 70 497 Td (OCR_PRIVATE) Tj ET\n"),
            5=>content.push_str("BT /F1 13 Tf 80 300 Td (COVERED_PRIVATE) Tj ET\n0.1 0.2 0.3 rg 65 278 220 60 re f\n"),
            _=>{}
        }
        let stream = pdf.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        let id = pdf.add_object(dictionary! {
            "Type"=>"Page","Parent"=>root,"Contents"=>stream,
            "MediaBox"=>vec![0.into(),0.into(),600.into(),760.into()],
            "CropBox"=>vec![20.into(),20.into(),580.into(),740.into()],
            "Rotate"=>angle,
            "Resources"=>dictionary!{"Font"=>dictionary!{"F0"=>font_id,"F1"=>regular,"F2"=>bold},
                "XObject"=>dictionary!{"Coast"=>photo}}
        });
        children.push(Object::Reference(id));
    }
    pdf.objects.insert(
        root,
        dictionary! {"Type"=>"Pages","Count"=>7,"Kids"=>children}.into(),
    );
    let catalog = pdf.add_object(dictionary! {"Type"=>"Catalog","Pages"=>root});
    pdf.trailer.set("Root", catalog);
    pdf.compress();
    let mut bytes = vec![];
    pdf.save_to(&mut bytes)?;
    Ok((bytes, cjk))
}

fn verify_package(bytes: &[u8], format: Format, cjk: bool) -> Result<()> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut text = String::new();
    let mut images = 0;
    for n in 0..archive.len() {
        let mut part = archive.by_index(n)?;
        assert!(part.enclosed_name().is_some());
        if part.name()?.ends_with(".png") {
            images += 1;
            let mut png = vec![];
            part.read_to_end(&mut png)?;
            let image = image::load_from_memory(&png)?.to_rgb8();
            if images <= 4 {
                assert!((image.width() as i32 - 960).abs() <= 2);
                assert!((image.height() as i32 - 360).abs() <= 2);
                assert_eq!(image.get_pixel(708, 96).0, [246, 157, 85]);
            }
        } else {
            assert!(part.name()?.ends_with(".xml") || part.name()?.ends_with(".rels"));
            let mut xml = String::new();
            part.read_to_string(&mut xml)?;
            let mut parser = quick_xml::Reader::from_str(&xml);
            while parser.read_event()? != quick_xml::events::Event::Eof {}
            text.push_str(&xml);
        }
    }
    assert_eq!(images, 6);
    for excluded in [
        "OCR_PRIVATE",
        "COVERED_PRIVATE",
        "OUTSIDE_CROP",
        "TargetMode=",
        "<f>",
        "macroEnabled",
    ] {
        assert!(!text.contains(excluded), "{format:?} leaked {excluded}");
    }
    for required in [
        "&lt;east&gt; &amp; islands",
        "=1+1",
        "FIELD NOTES / 04",
        if cjk {
            "城市與海岸"
        } else {
            "City and Coast"
        },
    ] {
        assert!(text.contains(required), "{format:?} missing {required}");
    }
    match format {
        Format::Word => {
            assert_eq!(text.matches("<w:tbl>").count(), 4);
            assert_eq!(text.matches("<w:sectPr>").count(), 7);
        }
        Format::Excel => {
            assert_eq!(text.matches("<sheet name=").count(), 7);
            assert!(text.contains("inlineStr"));
        }
        Format::PowerPoint => {
            assert_eq!(text.matches("<a:tbl>").count(), 4);
            assert_eq!(text.matches("<p:sldId ").count(), 7);
        }
    }
    Ok(())
}

fn request(format: Format, pages: Vec<i32>, job: Job) -> Task {
    Task::Preview {
        options: Options { format, pages },
        job,
    }
}

fn save(candidate: &Candidate, path: &Path, job: Job) -> Task {
    Task::Save {
        candidate: candidate.clone(),
        path: path.to_owned(),
        job,
    }
}

pub(crate) fn verify(engine: &Engine) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let path = dir.join("Bay.pdf");
    let (bytes, cjk) = sample()?;
    fs::write(&path, &bytes)?;
    let mut docs = Documents {
        recovery: recovery::Store::new(Some(dir)),
        ..Default::default()
    };
    docs.handle(engine, Request::Open(path.clone()))?;
    let cancelled = Job::default();
    cancelled.cancel();
    for pages in [
        vec![],
        vec![0, 0],
        vec![-1],
        vec![7],
        vec![0; MAX_PAGES + 1],
    ] {
        assert!(
            docs.office_export(request(Format::Word, pages, Job::default()))
                .is_err()
        );
    }
    assert!(
        docs.office_export(request(Format::Word, vec![0], cancelled.clone()))
            .is_err()
    );
    for access in [
        Access {
            protected: true,
            ..Default::default()
        },
        Access {
            signed: true,
            ..Default::default()
        },
        Access {
            copy: false,
            ..Default::default()
        },
    ] {
        docs.tabs[0].1.access = access;
        assert!(
            docs.office_export(request(Format::Word, vec![0], Job::default()))
                .is_err()
        );
    }
    docs.tabs[0].1.access = Access::default();
    let mut outputs = vec![path.clone()];
    for format in [Format::Word, Format::Excel, Format::PowerPoint] {
        let task = request(format, (0..7).collect(), Job::default());
        let Event::OfficeExported(result) = docs.handle(engine, Request::OfficeExport(task))?
        else {
            panic!("missing Office event")
        };
        let Reply::Preview(preview) = result? else {
            panic!("missing preview")
        };
        for (index, page) in preview.pages.iter().take(4).enumerate() {
            assert_eq!(page.kind, Kind::Editable, "page {}", index + 1);
            assert_eq!(page.counts(), [4, 9, 1]);
            assert_eq!(page.upright, index != 0);
            assert_eq!(page.size, vec2(560., 720.));
            assert!(page.simplified);
        }
        assert_eq!(preview.pages[4].kind, Kind::Scan);
        assert_eq!(preview.pages[4].size, vec2(720., 560.));
        assert_eq!(preview.pages[5].kind, Kind::Flattened);
        assert_eq!(preview.pages[6].kind, Kind::Empty);
        let candidate = &preview.candidate;
        verify_package(&candidate.bytes, format, cjk)?;
        let out = path.with_extension(format.extension());
        assert!(
            docs.office_export(save(candidate, &path, Job::default()))
                .is_err()
        );
        assert!(
            docs.office_export(save(candidate, &out, cancelled.clone()))
                .is_err()
        );
        assert!(!out.exists());
        let Reply::Saved(result) = docs.office_export(save(candidate, &out, Job::default()))?
        else {
            panic!("save failed")
        };
        assert_eq!(result, out);
        assert!(
            docs.office_export(save(candidate, &out, Job::default()))
                .is_err()
        );
        assert_eq!(fs::read(&out)?, candidate.bytes.as_ref());
        outputs.push(out);
        assert_eq!(bytes, fs::read(&path)?);
    }
    let Reply::Preview(reordered) =
        docs.office_export(request(Format::Word, vec![3, 0], Job::default()))?
    else {
        unreachable!()
    };
    assert_eq!(reordered.pages[0].source, 3);
    let stale = dir.join("changed.docx");
    let mut other = reordered.candidate.clone();
    other.tab += 1;
    assert!(
        docs.office_export(save(&other, &stale, Job::default()))
            .is_err()
    );
    docs.handle(engine, Request::Edit(0, Edit::Rotate))?;
    assert!(
        docs.office_export(save(&reordered.candidate, &stale, Job::default()))
            .is_err()
    );
    assert!(!stale.exists());
    assert_eq!(bytes, fs::read(&path)?);
    // Local verification fixture only. Never reuse or replace an existing path.
    if let Some(folder) = std::env::var_os("RDF_VERIFY_OFFICE_EXPORT_DIR") {
        let dest = PathBuf::from(folder);
        fs::create_dir(&dest)?;
        for file in outputs {
            let mut out = fs::File::create_new(dest.join(file.file_name().unwrap()))?;
            out.write_all(&fs::read(file)?)?;
        }
    }
    Ok(())
}
