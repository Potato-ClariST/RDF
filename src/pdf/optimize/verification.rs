//! Synthetic camera image, searchable scan layer, links, annotations, shared
//! artwork, transparency, form field and attachment. No user files are read.
use super::*;
use lopdf::{Object as O, Stream, dictionary};
use std::fs;

fn coast(w: u32, h: u32, season: u32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((w * h * 3) as usize);
    let mut seed = 54u32 + season;
    let hills: Vec<_> = (0..w)
        .map(|x| {
            let t = x as f32 / w as f32;
            let ridge = 0.46
                + 0.075 * (t * 8. + season as f32).sin()
                + 0.03 * (t * 16.).cos()
                + 0.009 * (t * 90.).sin();
            (ridge, ridge + 0.072 + 0.07 * (t * 9.).cos())
        })
        .collect();
    for y in 0..h {
        let v = y as f32 / h as f32;
        let wave = (v * 230.).sin() * 4. + (v * 81.).cos() * 2.;
        for (x, &(far, near)) in hills.iter().enumerate() {
            let u = x as f32 / w as f32;
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = (seed >> 24) as f32 / 255. - 0.5;
            let sun = ((u - 0.68) * 1.6).powi(2) + (v - 0.27).powi(2);
            let (rgb, grain) = if v > 0.625 {
                let light = (1. - (u - 0.68).abs() * 5.).max(0.) * (noise + 0.4) * 54.;
                (
                    [63. + light, 141. + light, 154. + light],
                    wave + noise * 30. - (v - 0.625) * 90.,
                )
            } else if v > near + noise * 0.014 {
                ([19., 57., 79.], noise * 42.)
            } else if v > far + noise * 0.005 {
                ([95., 126., 146.], noise * 29.)
            } else if sun < 0.008 {
                ([255., 236., 175.], noise * 4.)
            } else {
                (
                    [76. + v * 290., 159. + v * 70., 184. - v * 30.],
                    noise * 14.,
                )
            };
            pixels.extend(rgb.map(|c| (c + grain) as u8));
        }
    }
    pixels
}

fn image(w: u32, h: u32, gray: bool, bytes: Vec<u8>) -> Stream {
    let space = if gray { "DeviceGray" } else { "DeviceRGB" };
    Stream::new(
        dictionary! {
            "Type"=>"XObject","Subtype"=>"Image","Width"=>w as i64,"Height"=>h as i64,
            "ColorSpace"=>space,"BitsPerComponent"=>8
        },
        bytes,
    )
}

#[test]
fn resizing_preserves_density_of_both_axes_and_rejects_ambiguous_pixels() -> Result<()> {
    let item = placements::Placement {
        id: (1, 0),
        page: 0,
        inches: [0.25, 0.5],
    };
    let mut skipped = Skipped::default();
    let mut shrink = |picture: &mut Stream| {
        images::shrink(
            picture,
            &item,
            Options::default(),
            &mut skipped,
            &Job::default(),
        )
    };
    let pixels = coast(320, 240, 0);
    let mut rgb = image(320, 240, false, pixels.clone());
    let change = shrink(&mut rgb)?.unwrap();
    assert_eq!(change.reduced, [100, 75]);
    assert_eq!(rgb.dict.get(b"Filter")?.as_name()?, b"DCTDecode");
    assert_eq!(rgb.dict.get(b"ColorSpace")?.as_name()?, b"DeviceRGB");
    let mut tiny = image(320, 240, true, vec![128; 320 * 240]);
    tiny.compress()?;
    let old = tiny.clone();
    assert!(shrink(&mut tiny)?.is_none());
    assert_eq!(tiny, old);
    let mut metadata = image(320, 240, false, Vec::new());
    metadata.dict.set("Filter", "DCTDecode");
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut metadata.content, 95).encode(
        &pixels,
        320,
        240,
        image::ExtendedColorType::Rgb8,
    )?;
    metadata
        .content
        .splice(2..2, [0xff, 0xfe, 0, 6, b'N', b'O', b'T', b'E']);
    let old = metadata.clone();
    assert!(shrink(&mut metadata)?.is_none());
    assert_eq!(metadata, old);
    for (key, value) in [
        ("ColorSpace", O::from("DeviceCMYK")),
        ("BitsPerComponent", O::from(16)),
        ("Width", O::from(65536)),
        ("Filter", O::from("JPXDecode")),
        ("Decode", O::Array(vec![1.into(), 0.into()])),
        ("Height", O::from(241)),
        ("OC", O::Reference((9, 0))),
        ("DecodeParms", dictionary! {"Predictor"=>15}.into()),
    ] {
        let mut picture = image(320, 240, false, pixels.clone());
        picture.dict.set(key, value);
        let original = picture.clone();
        assert!(shrink(&mut picture)?.is_none(), "{key}");
        assert_eq!(picture, original);
    }
    assert_eq!(skipped.larger, 1);
    assert_eq!(skipped.unsupported, 9);
    Ok(())
}

#[test]
fn image_roles_sharing_user_units_rotation_and_strict_stream_parsing() -> Result<()> {
    let make = |content: &str| {
        let mut pdf = File::with_version("1.7");
        let pages = pdf.new_object_id();
        let photo = pdf.add_object(image(80, 80, true, vec![42; 6400]));
        let drawing = pdf.add_object(Stream::new(dictionary! {}, content.as_bytes().to_vec()));
        let objects = pdf.add_object(dictionary! {"Photo"=>photo});
        let page = pdf.add_object(dictionary! {
            "Type"=>"Page","Parent"=>pages,"Contents"=>drawing,"UserUnit"=>2,
            "Resources"=>dictionary!{"XObject"=>objects}
        });
        pdf.objects.insert(
            pages,
            dictionary! {"Type"=>"Pages","Count"=>1,"Kids"=>vec![O::Reference(page)]}.into(),
        );
        let root = pdf.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
        pdf.trailer.set("Root", root);
        (pdf, objects)
    };
    let (mut pdf, objects) = make("q 1 0 0 1 48 32 cm 0 72 -36 0 12 10 cm /Photo Do Q");
    let mut skipped = Skipped::default();
    let collect =
        |file: &File, skip: &mut Skipped| placements::collect(file, &Job::default(), skip);
    let found = collect(&pdf, &mut skipped)?;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].inches, [2., 1.]);
    pdf.add_object(dictionary! {"XObject"=>objects});
    assert!(collect(&pdf, &mut skipped)?.is_empty());
    assert_eq!(skipped.shared, 1);
    let (pdf, _) = make("/Photo Do q 50 0 0 80 0 0 cm /Photo Do Q");
    assert!(collect(&pdf, &mut skipped)?.is_empty());
    assert_eq!(skipped.shared, 2);
    for invalid in [
        "q /Photo Do",
        "/Photo Do Q",
        "/Photo Do (unterminated string",
        "/OC /Hidden BDC /Photo Do EMC",
        "72 10 0 72 0 0 cm /Photo Do",
    ] {
        let (pdf, _) = make(invalid);
        assert!(collect(&pdf, &mut skipped)?.is_empty(), "{invalid}");
    }
    assert_eq!(skipped.unsupported, 5);
    let (mut pdf, _) = make("/Photo Do");
    pdf.add_object(dictionary! {"Type"=>"DocTimeStamp"});
    assert!(collect(&pdf, &mut skipped).is_err());
    Ok(())
}

#[test]
fn optimization_requires_copy_and_edit_access_and_refuses_protected_or_signed_inputs() {
    assert!(permitted(Access::default()));
    for access in [
        Access {
            edit: false,
            ..Default::default()
        },
        Access {
            copy: false,
            ..Default::default()
        },
        Access {
            signed: true,
            ..Default::default()
        },
        Access {
            protected: true,
            ..Default::default()
        },
    ] {
        assert!(!permitted(access));
    }
}

fn coastal_pdf() -> Result<Vec<u8>> {
    let mut pdf = File::with_version("1.7");
    let parent = pdf.new_object_id();
    let pages: [ObjectId; 5] = std::array::from_fn(|_| pdf.new_object_id());
    let font =
        pdf.add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica"});
    let bold = pdf
        .add_object(dictionary! {"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica-Bold"});
    let shared = pdf.add_object(image(80, 80, false, coast(80, 80, 0)));
    let mask = pdf.add_object(image(
        80,
        80,
        true,
        (0..6400).map(|i| (i % 80 * 3) as u8).collect(),
    ));
    let mut badge = image(80, 80, false, coast(80, 80, 2));
    badge.dict.set("SMask", mask);
    let badge = pdf.add_object(badge);
    let form = pdf.add_object(dictionary! {
        "Type"=>"Annot","Subtype"=>"Widget","FT"=>"Tx","P"=>pages[4],
        "T"=>O::string_literal("Station"),"V"=>O::string_literal("FIELD_KEEP"),
        "Rect"=>vec![54.into(),110.into(),210.into(),138.into()],
        "DA"=>O::string_literal("/R 11 Tf 0 g")
    });
    for (i, &id) in pages.iter().enumerate() {
        let n = i + 1;
        let mut xobjects = dictionary! {"Shared"=>shared};
        let mut content = format!(
            "0.02 0.47 0.48 rg 54 653 33 5 re f\nBT /B 11 Tf 54 621 Td (NORTH COAST     /     FIELD JOURNAL     +     0{n}) Tj ET\n0.06 0.16 0.24 rg BT /B 35 Tf 54 562 Td (The quiet harbour) Tj ET\nBT /R 14 Tf 54 530 Td (Morning light on the eastern shore.) Tj ET\n"
        );
        if i < 4 {
            let (w, h) = if i == 0 { (1440, 900) } else { (720, 450) };
            let mut data = coast(w, h, i as u32);
            let gray = i == 3;
            if gray {
                data = data.as_chunks::<3>().0.iter().map(|rgb| rgb[1]).collect();
            }
            let mut photo = image(w, h, gray, data);
            if i == 0 {
                let mut jpeg = Vec::new();
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 96).encode(
                    &photo.content,
                    w,
                    h,
                    image::ExtendedColorType::Rgb8,
                )?;
                photo.set_content(jpeg);
                photo.dict.set("Filter", "DCTDecode");
            } else if i == 2 {
                photo.compress()?;
            }
            xobjects.set("Coast", pdf.add_object(photo));
            let scale = if i == 0 {
                "432 0 0 270 54 214"
            } else {
                "216 0 0 135 54 349"
            };
            content.push_str(&format!("q {scale} cm /Coast Do Q\nq 0.94 0.98 0.97 rg 54 345 48 18 re f Q\nBT /R 11 Tf 70 402 Td 3 Tr (OCR_KEEP_0{n}) Tj ET\n"));
        } else {
            xobjects.set("Badge", badge);
            content.push_str("q 108 0 0 108 54 368 cm /Badge Do Q\nBT /B 15 Tf 54 321 Td (Transparency and form control) Tj ET\n");
        }
        content.push_str("q 25 0 0 25 461 620 cm /Shared Do Q\n0.04 0.35 0.36 rg 54 181 432 1 re f\nBT /B 11 Tf 54 158 Td 0 Tr (STATION   14    /    LOW TIDE    /    06.30) Tj ET\n");
        let stream = pdf.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        let link = pdf.add_object(dictionary! {
            "Type"=>"Annot","Subtype"=>"Link",
            "Rect"=>vec![54.into(),150.into(),250.into(),175.into()],
            "Dest"=>vec![pages[n%5].into(),"Fit".into()],"Border"=>vec![0.into(),0.into(),0.into()]
        });
        let mut annots = vec![O::Reference(link)];
        if i == 4 {
            annots.push(O::Reference(form));
        }
        if i == 0 {
            annots.push(O::Reference(pdf.add_object(dictionary! {
                "Type"=>"Annot","Subtype"=>"Text","Contents"=>O::string_literal("NOTE_KEEP"),
                "Rect"=>vec![460.into(),135.into(),478.into(),153.into()]
            })));
        }
        pdf.objects.insert(id,dictionary!{
            "Type"=>"Page","Parent"=>parent,"Rotate"=>((i%4) as i32)*90,
            "MediaBox"=>vec![0.into(),0.into(),540.into(),720.into()],
            "CropBox"=>vec![12.into(),9.into(),528.into(),708.into()],
            "Resources"=>dictionary!{"Font"=>dictionary!{"R"=>font,"B"=>bold},"XObject"=>xobjects},
            "Contents"=>stream,"Annots"=>annots
        }.into());
    }
    pdf.objects.insert(
        parent,
        dictionary! {"Type"=>"Pages","Kids"=>pages.map(O::Reference).to_vec(),"Count"=>5}.into(),
    );
    let xmp = pdf.add_object(Stream::new(
        dictionary! {"Type"=>"Metadata","Subtype"=>"XML"},
        b"<xmp>METADATA_KEEP</xmp>".to_vec(),
    ));
    let payload = pdf.add_object(Stream::new(
        dictionary! {"Type"=>"EmbeddedFile"},
        b"ATTACHMENT_KEEP".to_vec(),
    ));
    let file=pdf.add_object(dictionary!{"Type"=>"Filespec","F"=>O::string_literal("sample.txt"),"EF"=>dictionary!{"F"=>payload}});
    let catalog=pdf.add_object(dictionary!{
        "Type"=>"Catalog","Pages"=>parent,"Metadata"=>xmp,
        "Names"=>dictionary!{"EmbeddedFiles"=>dictionary!{"Names"=>vec![O::string_literal("sample.txt"),file.into()]}},
        "AcroForm"=>dictionary!{"Fields"=>vec![O::Reference(form)],"DR"=>dictionary!{"Font"=>dictionary!{"R"=>font}}}
    });
    let info = pdf.add_object(dictionary! {"Title"=>O::string_literal("COASTAL_KEEP")});
    pdf.trailer.set("Root", catalog);
    pdf.trailer.set("Info", info);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes)?;
    Ok(bytes)
}

fn inspect(original: &[u8], optimized: &[u8]) -> Result<()> {
    let mut original = File::load_mem(original)?;
    let mut copy = File::load_mem(optimized)?;
    let mut changed = 0;
    // Compare reachable objects. The writer allocates a fresh cross-reference
    // stream, which describes file offsets rather than document contents.
    for id in original.traverse_objects(|_| {}) {
        let object = original.get_object(id)?;
        let other = copy.get_object(id)?;
        if object != other {
            let (a, b) = (object.as_stream()?, other.as_stream()?);
            if a.dict == b.dict && a.content == b.content {
                continue;
            }
            assert_eq!(a.dict.get(b"Subtype")?.as_name()?, b"Image");
            assert!(a.dict.get(b"Width")?.as_i64()? > b.dict.get(b"Width")?.as_i64()?);
            assert_eq!(b.dict.get(b"Filter")?.as_name()?, b"DCTDecode");
            assert_eq!(a.dict.get(b"ColorSpace")?, b.dict.get(b"ColorSpace")?);
            let color = image::load_from_memory(&b.content)?.color();
            let gray = b.dict.get(b"ColorSpace")?.as_name()? == b"DeviceGray";
            assert_eq!(
                color,
                if gray {
                    image::ColorType::L8
                } else {
                    image::ColorType::Rgb8
                }
            );
            changed += 1;
        }
    }
    assert_eq!(changed, 4);
    let markers = std::cell::RefCell::new(String::new());
    copy.traverse_objects(|obj| match obj {
        O::Stream(s) if !s.dict.has(b"Width") => {
            markers
                .borrow_mut()
                .push_str(&String::from_utf8_lossy(&s.decompressed_content().unwrap()));
        }
        O::String(s, _) => markers.borrow_mut().push_str(&String::from_utf8_lossy(s)),
        _ => {}
    });
    let markers = markers.into_inner();
    for marker in [
        "ATTACHMENT_KEEP",
        "COASTAL_KEEP",
        "FIELD_KEEP",
        "NOTE_KEEP",
        "METADATA_KEEP",
        "OCR_KEEP_01",
        "OCR_KEEP_04",
    ] {
        assert!(markers.contains(marker), "missing {marker}");
    }
    Ok(())
}

fn preview_task(options: Options, page: i32, job: Job) -> Task {
    Task::Preview { options, page, job }
}

// PDFium recognises this synthetic non-empty signature field without
// requiring a real certificate, a private key or network access.
fn signature_field(data: &[u8]) -> Result<Vec<u8>> {
    let mut pdf = File::load_mem(data)?;
    let value = pdf.add_object(dictionary! {
        "Type"=>"Sig","Filter"=>"Adobe.PPKLite","SubFilter"=>"adbe.pkcs7.detached",
        "ByteRange"=>vec![0.into(),10.into(),16.into(),20.into()],
        "Contents"=>O::string_literal("SYNTHETIC SIGNATURE")
    });
    let field = pdf.add_object(
        dictionary! {"FT"=>"Sig","V"=>value,"T"=>O::string_literal("Synthetic verification")},
    );
    pdf.catalog_mut()?
        .get_mut(b"AcroForm")?
        .as_dict_mut()?
        .get_mut(b"Fields")?
        .as_array_mut()?
        .push(field.into());
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn verify(engine: &Engine) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let path = dir.join("Harbour.pdf");
    let out = dir.join("Harbour-optimized.pdf");
    let bytes = coastal_pdf()?;
    fs::write(&path, &bytes)?;
    let mut docs = Documents {
        recovery: recovery::Store::new(Some(dir)),
        ..Default::default()
    };
    docs.handle(engine, Request::Open(path.clone()))?;
    let options = Options::default();
    let cancelled = Job::default();
    cancelled.cancel();
    assert!(
        docs.optimize_task(engine, preview_task(options, 0, cancelled.clone()))
            .is_err()
    );
    assert!(
        docs.optimize_task(
            engine,
            preview_task(Options { dpi: 0, ..options }, 0, Job::default())
        )
        .is_err()
    );
    let Event::Optimized(reply) = docs.handle(
        engine,
        Request::Optimize(preview_task(options, 0, Job::default())),
    )?
    else {
        anyhow::bail!("worker failed to dispatch optimization")
    };
    let Reply::Preview(p) = reply? else {
        anyhow::bail!("missing preview")
    };
    assert_eq!(p.changed, 4);
    assert_eq!(p.skipped.masks, 2);
    assert_eq!(p.skipped.shared, 1);
    assert_eq!(p.before, bytes.len());
    assert!(p.after < p.before);
    let sample = p.sample.as_ref().unwrap();
    assert_eq!(sample.page, 0);
    assert_eq!(sample.original, [1440, 900]);
    assert_eq!(sample.reduced, [900, 563]);
    assert_eq!(sample.parts.len(), 5);
    assert_ne!(sample.parts[0].before.pixels, sample.parts[0].after.pixels);
    let candidate = p.candidate.as_ref().unwrap();
    assert_eq!(candidate.data.len(), p.after);
    assert!(!out.exists());
    let save = |path: &Path, job: Job| Task::Save {
        candidate: candidate.clone(),
        path: path.to_owned(),
        job,
    };
    assert!(docs.optimize_task(engine, save(&out, cancelled)).is_err());
    assert!(!out.exists());
    for dest in [
        &path,
        &dir.join("bad.png"),
        &dir.join("recovery").join("draft.pdf"),
    ] {
        assert!(
            docs.optimize_task(engine, save(dest, Job::default()))
                .is_err()
        );
    }
    assert!(
        matches!(docs.optimize_task(engine,save(&out,Job::default()))?,Reply::Saved(ref name) if name==&out)
    );
    assert!(
        docs.optimize_task(engine, save(&out, Job::default()))
            .is_err()
    );
    assert_eq!(fs::read(&out)?, candidate.data.as_ref());
    inspect(&bytes, candidate.data.as_ref())?;
    let output = candidate.data.open(engine, None)?;
    let before = &docs.tabs[0].1.pdf;
    for page in 0..5 {
        let key = Render { page, width: 620 };
        let a = draw(before, key)?;
        let b = draw(&output, key)?;
        assert_eq!(a.size, b.size);
        if page == 4 {
            assert_eq!(a.pixels, b.pixels);
        } else {
            let changed = a
                .pixels
                .iter()
                .zip(&b.pixels)
                .filter(|(x, y)| x != y)
                .count();
            let sum: f64 = a
                .pixels
                .iter()
                .zip(&b.pixels)
                .map(|(x, y)| {
                    f64::from(x.r().abs_diff(y.r()))
                        + f64::from(x.g().abs_diff(y.g()))
                        + f64::from(x.b().abs_diff(y.b()))
                })
                .sum();
            assert!(changed > 300);
            let delta = sum / (changed as f64 * 3.);
            eprintln!(
                "Image optimization page {} · {changed} changed pixels · mean channel delta {delta:.3}",
                page + 1
            );
            assert!(delta < 14., "page {} mean channel delta {delta}", page + 1);
            assert!(
                output
                    .pages()
                    .get(page)?
                    .text()?
                    .all()
                    .contains(&format!("OCR_KEEP_0{}", page + 1))
            );
        }
    }
    let no_reduction = preview_task(
        Options {
            dpi: 600,
            ..options
        },
        2,
        Job::default(),
    );
    let Reply::Preview(no) = docs.optimize_task(engine, no_reduction)? else {
        unreachable!()
    };
    assert_eq!(no.changed, 0);
    assert_eq!(no.skipped.small, 4);
    assert_eq!(no.before, no.after);
    assert!(no.candidate.is_none());
    let edited = dir.join("edited.pdf");
    docs.handle(engine, Request::Edit(1, Edit::Rotate))?;
    assert!(
        docs.optimize_task(engine, save(&edited, Job::default()))
            .is_err()
    );
    assert!(!edited.exists());
    let signed = dir.join("signature-field.pdf");
    let signature_data = signature_field(&bytes)?;
    fs::write(&signed, &signature_data)?;
    docs.handle(engine, Request::Open(signed.clone()))?;
    assert!(docs.tabs[docs.active.unwrap()].1.access.signed);
    assert!(
        docs.optimize_task(engine, preview_task(options, 0, Job::default()))
            .is_err()
    );
    assert!(
        docs.optimize_task(engine, save(&edited, Job::default()))
            .is_err()
    );
    assert_eq!(fs::read(signed)?, signature_data);
    let protected = dir.join("protected.pdf");
    let password = "Synthetic-17";
    let protected_data = Protection::new(password)?.seal(&bytes)?;
    fs::write(&protected, &protected_data)?;
    docs.handle(
        engine,
        Request::Unlock(protected.clone(), Secret::new(password.into())),
    )?;
    assert!(docs.tabs[docs.active.unwrap()].1.access.protected);
    assert!(
        docs.optimize_task(engine, preview_task(options, 0, Job::default()))
            .is_err()
    );
    assert!(
        docs.optimize_task(engine, save(&edited, Job::default()))
            .is_err()
    );
    assert_eq!(fs::read(protected)?, protected_data);
    assert_eq!(fs::read(&path)?, bytes);
    if let Some(folder) = std::env::var_os("RDF_VERIFY_OPTIMIZE_DIR") {
        let qa = PathBuf::from(folder);
        fs::create_dir_all(&qa)?;
        write_new_file(&qa.join("Harbour.pdf"), &bytes)?;
        write_new_file(&qa.join("Harbour-optimized.pdf"), &candidate.data)?;
        write_new_file(&qa.join("Harbour-protected.pdf"), &protected_data)?;
        write_new_file(&qa.join("Harbour-signature-field.pdf"), &signature_data)?;
        for (name, image) in [
            ("Before.png", &sample.parts[0].before),
            ("After.png", &sample.parts[0].after),
        ] {
            image::save_buffer(
                qa.join(name),
                image.as_raw(),
                image.width() as u32,
                image.height() as u32,
                image::ColorType::Rgba8,
            )?;
        }
    }
    Ok(())
}
