//! Fixed little-endian records. Neither peer sends paths, commands, rich text,
//! compressed images or variable-length error messages to the other.
use anyhow::{Result, ensure};
use eframe::egui::{Color32, ColorImage};
use std::io::{Read, Write};
use zeroize::Zeroizing;

pub(super) const MAX_DOCUMENT: usize = 128 * 1024 * 1024;
pub(super) const MAX_PAGES: u32 = 100_000;
pub(crate) const EDGE: u32 = 4096;
pub(super) const PIXELS: u32 = 8 * 1024 * 1024;
const MAGIC: u32 = u32::from_le_bytes(*b"RG02");
const READY: [u32; 8] = [MAGIC, 1, 0, 0, 0, 0, 0, 0];
const OPEN: u32 = 2;
const COUNT: u32 = 3;
const RENDER: u32 = 4;
const RGBA: u32 = 5;
const FAILED: [u32; 8] = [MAGIC, 6, 0, 0, 0, 0, 0, 0];
const CLOSE: [u32; 8] = [MAGIC, 7, 0, 0, 0, 0, 0, 0];

fn write(out: &mut impl Write, words: [u32; 8]) -> Result<()> {
    let mut bytes = [0u8; 32];
    for (chunk, n) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        chunk.copy_from_slice(&n.to_le_bytes());
    }
    out.write_all(&bytes)?;
    Ok(())
}

fn read(input: &mut impl Read) -> Result<[u32; 8]> {
    let mut bytes = [0u8; 32];
    input.read_exact(&mut bytes)?;
    let chunks = bytes.as_chunks::<4>().0;
    let words = std::array::from_fn(|i| u32::from_le_bytes(chunks[i]));
    ensure!(
        words != FAILED,
        "無法在受限制模式讀取這份 PDF，請確認檔案未損壞或加密。"
    );
    ensure!(words[0] == MAGIC, "隔離程序通訊版本不相容");
    Ok(words)
}

fn document_len(len: usize) -> Result<u32> {
    ensure!(
        (1..=MAX_DOCUMENT).contains(&len),
        "受限制閱覽只接受 128 MiB 以內的非空白檔案。"
    );
    Ok(len as u32)
}

fn page_count(count: u32) -> Result<u32> {
    ensure!((1..=MAX_PAGES).contains(&count), "頁數超出受限制閱覽的上限");
    Ok(count)
}

pub(crate) struct Raster {
    pub image: ColorImage,
    /// Physical raster density, in hundredths of one percent of 96 DPI.
    pub density: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct View {
    pub page: u32,
    pub width: u32,
    pub height: u32,
    /// Zero fits the page. Otherwise percentage at 96 logical DPI.
    pub zoom: u32,
}

impl View {
    fn validate(&self, count: u32) -> Result<()> {
        ensure!(
            self.page < count
                && (1..=EDGE).contains(&self.width)
                && (1..=EDGE).contains(&self.height)
                && (self.zoom == 0 || (10..=400).contains(&self.zoom)),
            "頁碼或縮放範圍無效"
        );
        Ok(())
    }

    fn request(&self, seq: u32) -> [u32; 8] {
        [
            MAGIC,
            RENDER,
            seq,
            self.page,
            self.width,
            self.height,
            self.zoom,
            0,
        ]
    }

    fn length(&self, w: u32, h: u32) -> Result<u32> {
        ensure!(
            (1..=EDGE).contains(&w)
                && (1..=EDGE).contains(&h)
                && w.checked_mul(h).is_some_and(|n| n <= PIXELS)
                && (self.zoom != 0 || (w <= self.width && h <= self.height)),
            "隔離程序傳回無效的圖片大小"
        );
        Ok(w * h * 4)
    }

    fn check_density(&self, density: u32) -> Result<()> {
        // A 0.1 pt side rendered at 4096 pixels is the maximum fit density.
        let max = if self.zoom == 0 {
            307_200_000
        } else {
            self.zoom * 100
        };
        ensure!((1..=max).contains(&density), "隔離程序傳回無效的縮放比例");
        Ok(())
    }
}

pub(super) struct Client<R, W> {
    input: R,
    output: W,
    count: u32,
    seq: u32,
}

impl<R: Read, W: Write> Client<R, W> {
    pub fn open(mut input: R, mut output: W, bytes: &[u8]) -> Result<Self> {
        let len = document_len(bytes.len())?;
        ensure!(read(&mut input)? == READY, "隔離程序未就緒");
        write(&mut output, [MAGIC, OPEN, 0, 0, 0, 0, 0, len])?;
        output.write_all(bytes)?;
        output.flush()?;
        let [_, COUNT, 0, count, 0, 0, 0, 0] = read(&mut input)? else {
            anyhow::bail!("隔離程序未提供文件頁數")
        };
        Ok(Self {
            input,
            output,
            count: page_count(count)?,
            seq: 0,
        })
    }

    pub fn count(&self) -> u32 {
        self.count
    }

    pub fn close(mut self) -> Result<()> {
        write(&mut self.output, CLOSE)?;
        self.output.flush()?;
        Ok(())
    }

    pub fn render(&mut self, view: View) -> Result<Raster> {
        view.validate(self.count)?;
        self.seq = self
            .seq
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("閱覽次數已達上限"))?;
        write(&mut self.output, view.request(self.seq))?;
        self.output.flush()?;
        let [_, RGBA, seq, page, w, h, zoom, len] = read(&mut self.input)? else {
            anyhow::bail!("隔離程序傳回錯誤的圖片格式")
        };
        ensure!(
            seq == self.seq
                && page == view.page
                && zoom == view.zoom
                && len == view.length(w, h)?,
            "隔離程序回應與要求不一致"
        );
        let mut units = [0; 4];
        self.input.read_exact(&mut units)?;
        let density = u32::from_le_bytes(units);
        view.check_density(density)?;
        // No allocation until type, identity, lengths and dimensions agree.
        let mut image = ColorImage::filled([w as usize, h as usize], Color32::WHITE);
        self.input.read_exact(image.as_raw_mut())?;
        ensure!(
            image.pixels.iter().all(|p| p.a() == 255),
            "隔離程序傳回非不透明圖像"
        );
        Ok(Raster { image, density })
    }
}

pub(super) fn receive_document(
    input: &mut impl Read,
    output: &mut impl Write,
) -> Result<Zeroizing<Vec<u8>>> {
    write(output, READY)?;
    output.flush()?;
    let [_, OPEN, 0, 0, 0, 0, 0, len] = read(input)? else {
        anyhow::bail!("invalid open record")
    };
    document_len(len as usize)?;
    let mut data = Zeroizing::new(vec![0u8; len as usize]);
    input.read_exact(&mut data)?;
    Ok(data)
}

pub(super) fn fail(output: &mut impl Write) {
    let _ = write(output, FAILED);
    let _ = output.flush();
}

pub(super) fn serve(
    input: &mut impl Read,
    output: &mut impl Write,
    count: u32,
    mut render: impl FnMut(View) -> Result<Raster>,
) -> Result<()> {
    let count = page_count(count)?;
    write(output, [MAGIC, COUNT, 0, count, 0, 0, 0, 0])?;
    output.flush()?;
    for expected in 1..=u32::MAX {
        let record = read(input)?;
        if record == CLOSE {
            return Ok(());
        }
        let [_, RENDER, seq, page, width, height, zoom, 0] = record else {
            anyhow::bail!("invalid render record")
        };
        ensure!(seq == expected, "out of sequence");
        let view = View {
            page,
            width,
            height,
            zoom,
        };
        view.validate(count)?;
        let Raster { image, density } = render(view)?;
        view.check_density(density)?;
        let (w, h) = (
            u32::try_from(image.width())?,
            u32::try_from(image.height())?,
        );
        let len = view.length(w, h)?;
        ensure!(image.as_raw().len() == len as usize, "invalid raster");
        write(output, [MAGIC, RGBA, seq, page, w, h, zoom, len])?;
        output.write_all(&density.to_le_bytes())?;
        output.write_all(image.as_raw())?;
        output.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: View = View {
        page: 1,
        width: 900,
        height: 700,
        zoom: 0,
    };
    const RESPONSE: [u32; 8] = [MAGIC, RGBA, 1, 1, 2, 3, 0, 24];

    fn handshake() -> Vec<u8> {
        let mut out = Vec::new();
        write(&mut out, READY).unwrap();
        write(&mut out, [MAGIC, COUNT, 0, 2, 0, 0, 0, 0]).unwrap();
        out
    }

    #[test]
    fn close_requires_one_complete_reserved_record() -> Result<()> {
        let mut closing = Vec::new();
        write(&mut closing, CLOSE)?;
        let mut bad = closing.clone();
        bad[31] = 1;
        for mut bytes in [&closing[..0], &closing[..1], &closing[..31], &bad[..]] {
            assert!(serve(&mut bytes, &mut std::io::sink(), 2, |_| unreachable!()).is_err());
        }
        serve(
            &mut &closing[..],
            &mut std::io::sink(),
            2,
            |_| unreachable!(),
        )
    }

    #[test]
    fn fake_worker_exchanges_only_bounded_raw_pixels() -> Result<()> {
        let bytes = b"synthetic input";
        let mut input = Vec::new();
        write(&mut input, [MAGIC, OPEN, 0, 0, 0, 0, 0, bytes.len() as u32])?;
        input.extend(bytes);
        write(&mut input, VIEW.request(1))?;
        write(&mut input, CLOSE)?;
        let expected = input.clone();
        let mut input = input.as_slice();
        let mut reply = Vec::new();
        assert_eq!(receive_document(&mut input, &mut reply)?.as_slice(), bytes);
        let finished = serve(&mut input, &mut reply, 2, |view| {
            assert_eq!(view, VIEW);
            Ok(Raster {
                image: ColorImage::filled([2, 3], Color32::BLUE),
                density: 5000,
            })
        });
        finished?;
        assert!(input.is_empty());
        let mut sent = Vec::new();
        let mut client = Client::open(&reply[..], &mut sent, bytes)?;
        assert_eq!(client.count(), 2);
        let Raster { image, density } = client.render(VIEW)?;
        assert_eq!(density, 5000);
        assert_eq!(image.size, [2, 3]);
        assert!(image.pixels.iter().all(|p| *p == Color32::BLUE));
        client.close()?;
        assert_eq!(sent, expected);
        Ok(())
    }

    #[test]
    fn no_document_is_sent_before_the_exact_handshake() -> Result<()> {
        let mut sent = Vec::new();
        let mut input = Vec::new();
        fail(&mut input);
        assert!(Client::open(&input[..], &mut sent, b"example").is_err());
        assert!(sent.is_empty());
        assert!(Client::open(&handshake()[..], &mut sent, b"").is_err());
        assert!(sent.is_empty());
        assert!(document_len(MAX_DOCUMENT + 1).is_err());
        assert!(page_count(0).is_err() && page_count(MAX_PAGES + 1).is_err());
        Ok(())
    }

    #[test]
    fn malformed_or_stale_frames_are_rejected_before_display() -> Result<()> {
        for (index, value) in [
            (0, 0),
            (1, OPEN),
            (2, 0),
            (3, 0),
            (4, 0),
            (4, EDGE + 1),
            (5, u32::MAX),
            (6, 100),
            (7, u32::MAX),
        ] {
            let mut data = handshake();
            let mut wrong = RESPONSE;
            wrong[index] = value;
            write(&mut data, wrong)?;
            data.extend([255; 24]);
            let mut client = Client::open(&data[..], std::io::sink(), b"fixture")?;
            assert!(client.render(VIEW).is_err());
        }
        for (density, data) in [
            (5000u32, vec![255; 23]),
            (5000, vec![0; 24]),
            (0, vec![255; 24]),
            (u32::MAX, vec![255; 24]),
        ] {
            let mut input = handshake();
            write(&mut input, RESPONSE)?;
            input.extend(density.to_le_bytes());
            input.extend(data);
            assert!(
                Client::open(&input[..], std::io::sink(), b"fixture")?
                    .render(VIEW)
                    .is_err()
            );
        }
        assert!(VIEW.length(EDGE, EDGE).is_err());
        assert!(View { zoom: 100, ..VIEW }.check_density(10001).is_err());
        assert!(View { page: 2, ..VIEW }.validate(2).is_err());
        assert!(View { zoom: 401, ..VIEW }.validate(2).is_err());
        Ok(())
    }
}
