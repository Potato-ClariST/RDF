//! Manual Windows-only integration check. Excluded from all normal test runs.
//! Requires express permission to create and delete one temporary AppContainer
//! profile, one staging directory, two private program copies and a fixture.
use super::*;
use eframe::egui::Color32;
use lopdf::{Document, Object, Stream, dictionary};
use std::fs;

fn fixture() -> Result<Vec<u8>> {
    let mut pdf = Document::with_version("1.7");
    let pages = pdf.new_object_id();
    let mut kids = vec![];
    for (color, angle) in [("1 0 0", 0), ("0 0 1", 90)] {
        let commands = format!("{color} rg 0 0 72 144 re f\n");
        let stream = pdf.add_object(Stream::new(dictionary! {}, commands.into_bytes()));
        let page = pdf.add_object(dictionary! {
            "Type"=>"Page", "Parent"=>pages, "Contents"=>stream, "Resources"=>dictionary!{},
            "MediaBox"=>vec![0.into(),0.into(),72.into(),144.into()], "Rotate"=>angle,
        });
        kids.push(Object::Reference(page));
    }
    pdf.objects.insert(
        pages,
        dictionary! {"Type"=>"Pages","Kids"=>kids,"Count"=>2}.into(),
    );
    let root = pdf.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    pdf.trailer.set("Root", root);
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes)?;
    Ok(bytes)
}

fn next(session: &mut Session) -> Result<Update> {
    let deadline = Instant::now() + TIMEOUT + Duration::from_secs(20);
    loop {
        if let Some(event) = session.poll() {
            return match event {
                Update::Ended(Err(err)) => Err(err),
                other => Ok(other),
            };
        }
        ensure!(
            Instant::now() < deadline,
            "no response from the isolated renderer"
        );
        thread::sleep(CHECK);
    }
}

#[test]
#[ignore = "requires explicit permission to create a temporary Windows LPAC profile and two copies"]
fn native_guard_smoke() -> Result<()> {
    ensure!(
        std::env::var("RDF_VERIFY_GUARD_NATIVE").as_deref()
            == Ok("temporary-profile-and-test-copies"),
        "requires explicit one-session consent"
    );
    let test_exe = std::env::current_exe()?;
    // Cargo 1.101 puts the test binary in build/rdf/<hash>/out.
    // Locate the parent profile directory, never a sibling from a different build.
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let target = test_exe
        .ancestors()
        .find(|path| path.file_name().is_some_and(|name| name == profile))
        .context("cannot locate local test target")?;
    let program = target.join("rdf-guard.exe");
    ensure!(
        program.is_file(),
        "build the corresponding rdf-guard.exe first"
    );
    let library =
        PathBuf::from(std::env::var_os("RDF_PDFIUM_DIR").context("no local PDFium configured")?)
            .join("pdfium.dll");
    let temp = tempfile::Builder::new()
        .prefix("guard-fixture-")
        .tempdir_in(target)?;
    let source = temp.path().join("synthetic.pdf");
    let bytes = fixture()?;
    fs::write(&source, &bytes)?;
    let (mut session, bridge) = Session::channels();
    let title = source.clone();
    let root = temp.path().to_owned();
    session.supervisor = Some(thread::spawn(move || {
        run(&title, &program, &library, &root, bridge)
    }));

    ensure!(
        matches!(next(&mut session)?, Update::Opened(2)),
        "incorrect page count"
    );
    let mut dirs = fs::read_dir(temp.path())?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|p| p.is_dir());
    let stage = dirs.next().context("missing staging directory")?;
    ensure!(
        dirs.next().is_none()
            && fs::read_dir(&stage)?.count() == 2
            && stage.join("RDFGuard.exe").is_file()
            && stage.join("pdfium.dll").is_file(),
        "unexpected staging contents"
    );
    drop(dirs);
    for (page, zoom, expected, color) in [
        (0, 0, [180, 360], Color32::RED),
        (1, 0, [320, 160], Color32::BLUE),
        (1, 150, [288, 144], Color32::BLUE),
        (0, 100, [96, 192], Color32::RED),
    ] {
        let view = View {
            page,
            width: 320,
            height: 360,
            zoom,
        };
        ensure!(session.request(view), "request failed");
        let Update::Image(reply, Raster { image, density }) = next(&mut session)? else {
            anyhow::bail!("missing image")
        };
        ensure!(
            reply == view && image.size == expected && (zoom == 0 || density == zoom * 100),
            "unexpected view or dimensions {:?} {:?}",
            reply,
            image.size
        );
        let center = image[(image.width() / 2, image.height() / 2)];
        for (x, y) in [
            (2, 2),
            (expected[0] - 3, 2),
            (2, expected[1] - 3),
            (expected[0] - 3, expected[1] - 3),
        ] {
            ensure!(image[(x, y)] == color, "incorrect color at corner {x}, {y}");
        }
        ensure!(
            center == color,
            "page {} pixel {:?} expected {:?}",
            page + 1,
            center.to_array(),
            color.to_array()
        );
        eprintln!(
            "RDF verified raster page {} zoom {} size {:?}",
            page + 1,
            zoom,
            expected
        );
        if let Some(folder) = std::env::var_os("RDF_GUARD_CAPTURE") {
            let folder = PathBuf::from(folder);
            ensure!(folder.canonicalize()?.parent() == Some(target.canonicalize()?.as_path()));
            let file = folder.join(format!("guard-{}-{zoom}.png", page + 1));
            let writer = fs::File::create_new(file)?;
            let rgb = image
                .pixels
                .iter()
                .flat_map(|pixel| pixel.to_array())
                .collect::<Vec<_>>();
            image::ImageEncoder::write_image(
                image::codecs::png::PngEncoder::new(writer),
                &rgb,
                image.width() as u32,
                image.height() as u32,
                image::ExtendedColorType::Rgba8,
            )?;
        }
    }
    session.cancel();
    ensure!(
        matches!(next(&mut session)?, Update::Ended(Ok(()))),
        "cancellation did not finish"
    );
    ensure!(
        !stage.try_exists()? && fs::read_dir(temp.path())?.count() == 1,
        "staging cleanup failed"
    );
    ensure!(fs::read(&source)? == bytes, "original document changed");
    temp.close()?;
    Ok(())
}
