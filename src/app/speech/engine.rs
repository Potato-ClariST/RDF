//! Offline WinRT speech. Keep the synthesizer, audio and apartment on one worker.
use anyhow::{Result, ensure};
use eframe::egui::Context;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows::Media::SpeechSynthesis::{SpeechSynthesisStream, SpeechSynthesizer, VoiceInformation};
use windows::Storage::Streams::DataReader;
use windows::core::HSTRING;

#[cfg(not(test))]
mod player;

#[cfg(test)]
mod tests;

#[derive(Clone)]
pub(super) struct Voice {
    pub id: String,
    pub name: String,
    pub language: String,
}

pub(super) enum Command {
    Prepare {
        ticket: u64,
        text: String,
        voice: String,
        rate: u16,
    },
    Pause(u64),
    Play(u64),
    Stop,
}

pub(super) enum Notice {
    Voices(Vec<Voice>, String),
    Ready(u64, Option<Wave>),
    Finished(u64),
    Failed(Option<u64>, String),
}

pub(super) struct Client {
    pub tx: Sender<Command>,
    pub rx: Receiver<Notice>,
}

impl Client {
    pub fn start(ctx: &Context) -> Result<Self> {
        let (tx, input) = mpsc::channel();
        let (output, rx) = mpsc::channel();
        let events = Events {
            output,
            ctx: ctx.clone(),
        };
        std::thread::Builder::new()
            .name("RDF speech".into())
            .spawn(move || {
                if let Err(error) = run(input, &events) {
                    events.emit(Notice::Failed(
                        None,
                        format!("無法啟用 Windows 離線語音 · {error}"),
                    ));
                }
            })?;
        Ok(Self { tx, rx })
    }
}

#[derive(Clone)]
struct Events {
    output: Sender<Notice>,
    ctx: Context,
}

impl Events {
    fn emit(&self, notice: Notice) {
        if self.output.send(notice).is_ok() {
            self.ctx.request_repaint();
        }
    }
}

pub(super) fn memory_only() -> bool {
    // Any value (including a misspelling) opts into silent verification.
    cfg!(test) || std::env::var_os("RDF_SPEECH_TEST").is_some()
}

struct Synthesizer {
    synth: SpeechSynthesizer,
    installed: Vec<(Voice, VoiceInformation)>,
}

impl Synthesizer {
    fn load() -> Result<Self> {
        let voices = SpeechSynthesizer::AllVoices()?;
        let mut installed = Vec::new();
        for index in 0..voices.Size()? {
            let info = voices.GetAt(index)?;
            installed.push((
                Voice {
                    id: info.Id()?.to_string(),
                    name: info.DisplayName()?.to_string(),
                    language: info.Language()?.to_string(),
                },
                info,
            ));
        }
        ensure!(!installed.is_empty(), "請先在 Windows 安裝語音套件");
        let synth = SpeechSynthesizer::new()?;
        Ok(Self { synth, installed })
    }

    fn render(&self, text: &str, id: &str, rate: u16) -> Result<SpeechSynthesisStream> {
        let (_, voice) = self
            .installed
            .iter()
            .find(|(v, _)| v.id == id)
            .ok_or_else(|| anyhow::anyhow!("語音已移除，請重新選擇"))?;
        self.synth.SetVoice(voice)?;
        self.synth
            .Options()?
            .SetSpeakingRate(f64::from(rate.clamp(50, 200)) / 100.)?;
        // PDF contents must never be interpreted as SSML.
        Ok(self
            .synth
            .SynthesizeTextToStreamAsync(&HSTRING::from(text))?
            .get()?)
    }
}

fn run(input: Receiver<Command>, events: &Events) -> Result<()> {
    let _runtime = crate::ocr::windows_ocr::Runtime::init()?;
    let engine = Synthesizer::load()?;
    let voices = engine.installed.iter().map(|(v, _)| v.clone()).collect();
    events.emit(Notice::Voices(
        voices,
        engine.synth.Voice()?.Id()?.to_string(),
    ));
    let silent = memory_only();
    let mut current: Option<(u64, Output)> = None;
    loop {
        let command = match current.as_ref().and_then(|(_, out)| out.timeout()) {
            Some(wait) => match input.recv_timeout(wait) {
                Ok(command) => command,
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    if let Some((ticket, _)) = current.take() {
                        events.emit(Notice::Finished(ticket));
                    }
                    continue;
                }
            },
            None => match input.recv() {
                Ok(command) => command,
                Err(_) => break,
            },
        };
        match command {
            Command::Stop => current = None,
            Command::Prepare {
                ticket,
                text,
                voice,
                rate,
            } => {
                current = None;
                let prepared = engine
                    .render(&text, &voice, rate)
                    .and_then(|stream| Output::prepare(stream, ticket, silent, events));
                match prepared {
                    Ok((output, wave)) => {
                        current = Some((ticket, output));
                        // Nothing plays until the UI authorizes this exact ticket.
                        events.emit(Notice::Ready(ticket, wave));
                    }
                    Err(e) => {
                        events.emit(Notice::Failed(Some(ticket), format!("無法準備朗讀 · {e}")))
                    }
                }
            }
            Command::Play(ticket) | Command::Pause(ticket) => {
                if let Some((id, out)) = &mut current
                    && *id == ticket
                    && let Err(e) = out.playing(matches!(command, Command::Play(_)))
                {
                    current = None;
                    events.emit(Notice::Failed(Some(ticket), format!("無法播放語音 · {e}")));
                }
            }
        }
    }
    Ok(())
}

enum Output {
    Memory {
        left: Duration,
        since: Option<Instant>,
    },
    #[cfg(not(test))]
    Device(player::Player),
}

impl Output {
    fn prepare(
        stream: SpeechSynthesisStream,
        ticket: u64,
        silent: bool,
        events: &Events,
    ) -> Result<(Self, Option<Wave>)> {
        #[cfg(not(test))]
        if !silent {
            return Ok((
                Self::Device(player::Player::new(stream, ticket, events)?),
                None,
            ));
        }
        #[cfg(test)]
        let _ = (ticket, silent, events);
        let wave = inspect(&stream)?;
        stream.Close()?;
        let memory = Self::Memory {
            left: wave.duration,
            since: None,
        };
        Ok((memory, Some(wave)))
    }

    fn timeout(&self) -> Option<Duration> {
        match self {
            Self::Memory { left, since } => since.map(|t| left.saturating_sub(t.elapsed())),
            #[cfg(not(test))]
            Self::Device(_) => None,
        }
    }

    fn playing(&mut self, on: bool) -> Result<()> {
        match self {
            Self::Memory { left, since } => {
                if let Some(start) = since.take() {
                    *left = left.saturating_sub(start.elapsed());
                }
                if on {
                    *since = Some(Instant::now());
                }
                Ok(())
            }
            #[cfg(not(test))]
            Self::Device(player) => player.playing(on),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Wave {
    pub bytes: usize,
    pub duration: Duration,
    pub nonzero: bool,
}

fn inspect(stream: &SpeechSynthesisStream) -> Result<Wave> {
    let size = stream.Size()?;
    ensure!(
        (44..=64 * 1024 * 1024).contains(&size),
        "語音資料大小不正確"
    );
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    let length = reader.LoadAsync(size as u32)?.get()?;
    ensure!(u64::from(length) == size, "語音資料不完整");
    let mut data = vec![0; length as usize];
    reader.ReadBytes(&mut data)?;
    reader.Close()?;
    wave_info(&data)
}

fn wave_info(data: &[u8]) -> Result<Wave> {
    ensure!(
        data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WAVE"),
        "預期 WAV 語音"
    );
    let mut rest = &data[12..];
    let mut bytes_per_second = 0;
    let mut samples = &[][..];
    while rest.len() >= 8 {
        let len = u32::from_le_bytes(rest[4..8].try_into()?) as usize;
        let payload = rest
            .get(8..)
            .and_then(|bytes| bytes.get(..len))
            .ok_or_else(|| anyhow::anyhow!("WAV 資料不完整"))?;
        match &rest[..4] {
            b"fmt " if len >= 16 => {
                bytes_per_second = u32::from_le_bytes(payload[8..12].try_into()?)
            }
            b"data" => samples = payload,
            _ => (),
        }
        rest = rest.get(8 + len + len % 2..).unwrap_or_default();
    }
    ensure!(
        bytes_per_second > 0 && !samples.is_empty(),
        "缺少 WAV 音訊資料"
    );
    Ok(Wave {
        bytes: data.len(),
        duration: Duration::from_secs_f64(samples.len() as f64 / f64::from(bytes_per_second)),
        nonzero: samples.iter().any(|&sample| sample != 0),
    })
}
