//! Never compiled into unit tests. In memory mode even construction is skipped.
use super::{Events, Notice};
use anyhow::Result;
use windows::Foundation::TypedEventHandler;
use windows::Media::Core::MediaSource;
use windows::Media::Playback::{MediaPlayer, MediaPlayerFailedEventArgs};
use windows::Media::SpeechSynthesis::SpeechSynthesisStream;
use windows::core::IInspectable;

pub(super) struct Player {
    player: MediaPlayer,
    stream: SpeechSynthesisStream,
    source: MediaSource,
    ended: i64,
    failed: i64,
}

impl Player {
    pub fn new(stream: SpeechSynthesisStream, ticket: u64, events: &Events) -> Result<Self> {
        let source = MediaSource::CreateFromStream(&stream, &stream.ContentType()?)?;
        let player = MediaPlayer::new()?;
        player.SetAutoPlay(false)?;
        let done = events.clone();
        let ended = player.MediaEnded(&TypedEventHandler::<MediaPlayer, IInspectable>::new(
            move |_, _| {
                done.emit(Notice::Finished(ticket));
                Ok(())
            },
        ))?;
        let error = events.clone();
        let failed = player.MediaFailed(&TypedEventHandler::<
            MediaPlayer,
            MediaPlayerFailedEventArgs,
        >::new(move |_, _| {
            error.emit(Notice::Failed(
                Some(ticket),
                "無法播放 Windows 語音，請檢查音訊裝置".into(),
            ));
            Ok(())
        }))?;
        let result = Self {
            player,
            stream,
            source,
            ended,
            failed,
        };
        result.player.SetSource(&result.source)?;
        Ok(result)
    }

    pub fn playing(&self, on: bool) -> Result<()> {
        if on {
            self.player.Play()?;
        } else {
            self.player.Pause()?;
        }
        Ok(())
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.player.RemoveMediaEnded(self.ended);
        let _ = self.player.RemoveMediaFailed(self.failed);
        let _ = self.player.Pause();
        let _ = self.player.Close();
        let _ = self.source.Close();
        let _ = self.stream.Close();
    }
}
