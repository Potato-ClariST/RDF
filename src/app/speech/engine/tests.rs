use super::*;

#[test]
fn memory_clock_pauses_resumes_and_finishes_without_an_audio_device() {
    assert!(memory_only());
    let mut output = Output::Memory {
        left: Duration::from_secs(4),
        since: None,
    };
    assert!(output.timeout().is_none());
    output.playing(true).unwrap();
    assert!(output.timeout().unwrap() <= Duration::from_secs(4));
    output.playing(false).unwrap();
    assert!(output.timeout().is_none());
    output.playing(true).unwrap();
    assert!(output.timeout().unwrap() <= Duration::from_secs(4));
}

#[test]
fn verification_rejects_missing_samples_and_malformed_waves() {
    for header in [
        b"".as_slice(),
        b"RIFF\0\0\0\0WAVE",
        b"RIFF\0\0\0\0WAVEdata\xff\xff\xff\xff",
    ] {
        assert!(wave_info(header).is_err());
    }
}

#[test]
fn silent_worker_requires_explicit_play_and_reports_completion() -> Result<()> {
    assert!(memory_only());
    let ctx = Context::default();
    let client = Client::start(&ctx)?;
    let wait = Duration::from_secs(12);
    let default = match client.rx.recv_timeout(wait)? {
        Notice::Voices(_, id) => id,
        Notice::Failed(None, message) if message.contains("請先在 Windows 安裝語音套件") =>
        {
            return Ok(());
        }
        Notice::Failed(_, message) => anyhow::bail!(message),
        _ => panic!("unexpected worker event"),
    };
    client.tx.send(Command::Prepare {
        ticket: 91,
        voice: default,
        text: "Hello 1".into(),
        rate: 150,
    })?;
    let wave = match client.rx.recv_timeout(wait)? {
        Notice::Ready(91, Some(wave)) => wave,
        Notice::Failed(_, message) => anyhow::bail!(message),
        _ => panic!("expected memory audio"),
    };
    assert!(wave.nonzero);
    client.tx.send(Command::Play(91))?;
    client.tx.send(Command::Pause(91))?;
    assert!(matches!(
        client
            .rx
            .recv_timeout(wave.duration + Duration::from_millis(60)),
        Err(RecvTimeoutError::Timeout)
    ));
    client.tx.send(Command::Play(91))?;
    assert!(matches!(
        client.rx.recv_timeout(wait)?,
        Notice::Finished(91)
    ));
    Ok(())
}

#[test]
fn installed_voice_synthesizes_real_wave_samples_entirely_in_memory() -> Result<()> {
    assert!(memory_only());
    let _runtime = crate::ocr::windows_ocr::Runtime::init()?;
    let voices = SpeechSynthesizer::AllVoices()?;
    if voices.Size()? == 0 {
        // A minimal Windows runner may not include a language voice pack.
        println!("No installed speech voices on this runner");
        assert!(Synthesizer::load().is_err());
        return Ok(());
    }
    let engine = Synthesizer::load()?;
    let voice = engine
        .installed
        .iter()
        .map(|(v, _)| v)
        .find(|v| v.language.starts_with("en"))
        .unwrap_or(&engine.installed[0].0);
    let sample = "This is an offline reading test. A blue boat crossed the bay.";
    let render = |rate| -> Result<Wave> {
        let stream = engine.render(sample, &voice.id, rate)?;
        let wave = inspect(&stream)?;
        stream.Close()?;
        assert!(wave.nonzero && wave.bytes > 44 && !wave.duration.is_zero());
        println!(
            "{} · {} · {}% · {:?}",
            voice.name, voice.language, rate, wave
        );
        Ok(wave)
    };
    let slow = render(75)?;
    let fast = render(150)?;
    assert!(slow.duration > fast.duration);
    if let Some((zh, _)) = engine
        .installed
        .iter()
        .find(|(v, _)| v.language.starts_with("zh"))
    {
        let stream = engine.render("繁體中文，這是離線朗讀測試。", &zh.id, 100)?;
        let wave = inspect(&stream)?;
        stream.Close()?;
        assert!(wave.nonzero);
        println!("{} · {} · {:?}", zh.name, zh.language, wave);
    }
    Ok(())
}
