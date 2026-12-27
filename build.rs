use std::{env, fs, io::Write, path::PathBuf};

use epaint_default_fonts::{EMOJI_ICON, HACK_REGULAR, NOTO_EMOJI_REGULAR, UBUNTU_LIGHT};
use flate2::{Compression, write::DeflateEncoder};

fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for (name, bytes) in [
        ("hack", HACK_REGULAR),
        ("ubuntu", UBUNTU_LIGHT),
        ("noto-emoji", NOTO_EMOJI_REGULAR),
        ("icons", EMOJI_ICON),
    ] {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(bytes)?;
        fs::write(out.join(name), encoder.finish()?)?;
    }
    Ok(())
}
