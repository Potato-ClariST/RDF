//! Read aloud with installed Windows voices. No document text is persisted.
use super::*;
use engine::{Client, Command, Notice, Voice, Wave};
use std::sync::mpsc::TryRecvError;
use unicode_segmentation::UnicodeSegmentation;

mod controls;
mod engine;
#[cfg(test)]
mod tests;

pub(super) struct Speech {
    visible: bool,
    tab_order: Vec<Id>,
    client: Option<Client>,
    voices: Vec<Voice>,
    voice: String,
    rate: u16,
    selection_only: Option<bool>,
    next_ticket: u64,
    job: Option<Job>,
    message: String,
    wave: Option<Wave>,
}

impl Default for Speech {
    fn default() -> Self {
        Self {
            visible: false,
            tab_order: Vec::new(),
            client: None,
            voices: Vec::new(),
            voice: String::new(),
            rate: 100,
            selection_only: None,
            next_ticket: 0,
            job: None,
            message: String::new(),
            wave: None,
        }
    }
}

struct Job {
    tab: Option<TabId>,
    page: i32,
    last: i32,
    selected: Option<TextSpan>,
    only_selection: bool,
    paragraphs: Vec<String>,
    index: usize,
    skipped: usize,
    spoke: bool,
    paused: bool,
    stage: Stage,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Loading,
    Next,
    Preparing(u64),
    Ready(u64),
}

impl Job {
    fn current(&self, ticket: u64) -> bool {
        matches!(self.stage, Stage::Preparing(id) | Stage::Ready(id) if id == ticket)
    }

    fn load(&mut self, text: &str) {
        self.paragraphs = paragraphs(text);
        self.index = 0;
        if self.paragraphs.is_empty() {
            self.skipped += 1;
        }
        self.stage = Stage::Next;
    }
}

/// Split a large page on its own line breaks and sentence boundaries. Bound
/// each invocation so a long unbroken line cannot queue minutes of speech.
fn paragraphs(text: &str) -> Vec<String> {
    const LIMIT: usize = 200;
    let mut parts = Vec::new();
    for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let mut part = String::new();
        let mut length = 0;
        for sentence in line.split_sentence_bounds() {
            let count = sentence.chars().count();
            if length + count > LIMIT && !part.is_empty() {
                parts.push(std::mem::take(&mut part));
                length = 0;
            }
            for c in sentence.chars() {
                if length == LIMIT {
                    if !part.trim().is_empty() {
                        parts.push(std::mem::take(&mut part));
                    } else {
                        part.clear();
                    }
                    length = 0;
                }
                part.push(c);
                length += 1;
            }
        }
        if !part.trim().is_empty() {
            parts.push(part);
        }
    }
    parts
}

impl Speech {
    fn connect(&mut self, ctx: &Context) -> bool {
        if self.client.is_some() {
            return true;
        }
        match Client::start(ctx) {
            Ok(client) => {
                self.client = Some(client);
                self.voices.clear();
                self.message.clear();
                true
            }
            Err(error) => {
                self.message = format!("無法啟動 Windows 離線語音 · {error}");
                false
            }
        }
    }

    fn command(&mut self, cmd: Command) {
        if self
            .client
            .as_ref()
            .is_none_or(|client| client.tx.send(cmd).is_err())
        {
            self.disconnect("Windows 語音已中斷。請按播放重試。".into());
        }
    }

    fn disconnect(&mut self, message: String) {
        self.client = None;
        self.job = None;
        self.voices.clear();
        self.message = message;
    }

    pub(super) fn stop(&mut self) {
        if self.job.take().is_some() {
            self.message = "已停止朗讀".into();
            self.command(Command::Stop);
        }
    }

    pub(super) fn close(&mut self) {
        self.stop();
        self.visible = false;
        self.tab_order.clear();
        self.message.clear();
        self.selection_only = None;
        self.wave = None;
    }

    pub(super) fn changing_page(&mut self, page: i32) {
        if self.job.as_ref().is_some_and(|job| job.page != page) {
            self.stop();
        }
    }

    fn toggle_pause(&mut self) {
        let Some(job) = &mut self.job else { return };
        job.paused = !job.paused;
        if let Stage::Ready(ticket) = job.stage {
            let cmd = if job.paused {
                Command::Pause(ticket)
            } else {
                Command::Play(ticket)
            };
            self.command(cmd);
        }
    }

    fn changed_voice(&mut self) {
        // A voice or speed change restarts only the current paragraph.
        if let Some(job) = &mut self.job
            && matches!(job.stage, Stage::Preparing(_) | Stage::Ready(_))
        {
            job.stage = Stage::Next;
            self.command(Command::Stop);
        }
    }

    fn process(&mut self, notice: Notice) {
        match notice {
            Notice::Voices(voices, default) => {
                if !voices.iter().any(|v| v.id == self.voice) {
                    self.voice = voices
                        .iter()
                        .find(|v| v.id == default)
                        .or_else(|| voices.first())
                        .map_or_else(String::new, |v| v.id.clone());
                }
                self.voices = voices;
            }
            Notice::Ready(ticket, wave) => {
                if let Some(job) = &mut self.job
                    && job.stage == Stage::Preparing(ticket)
                {
                    job.stage = Stage::Ready(ticket);
                    self.wave = wave;
                    if !job.paused {
                        self.command(Command::Play(ticket));
                    }
                }
            }
            Notice::Finished(ticket) => {
                if let Some(job) = &mut self.job
                    && job.stage == Stage::Ready(ticket)
                {
                    job.stage = Stage::Next;
                    job.index += 1;
                    job.spoke = true;
                }
            }
            Notice::Failed(Some(ticket), message) => {
                if self.job.as_ref().is_some_and(|job| job.current(ticket)) {
                    self.stop();
                    self.message = message;
                }
            }
            Notice::Failed(None, message) => self.disconnect(message),
        }
    }

    fn prepare(&mut self) {
        let Some(job) = &mut self.job else { return };
        if self.voices.is_empty() {
            return;
        }
        self.next_ticket = self.next_ticket.wrapping_add(1);
        let ticket = self.next_ticket;
        let text = job.paragraphs[job.index].clone();
        job.stage = Stage::Preparing(ticket);
        self.command(Command::Prepare {
            ticket,
            text,
            voice: self.voice.clone(),
            rate: self.rate,
        });
    }
}

impl Reader {
    fn can_speak(&self) -> bool {
        self.info.is_some()
            && self.access().copy
            && self.redactions.is_none()
            && self.organizer.is_none()
            && !self.dialog_open()
            && !self.busy
    }

    fn has_spoken_selection(&self) -> bool {
        if self.reading.single_column() {
            self.reading
                .column_selection()
                .is_some_and(|s| !s.trim().is_empty())
        } else {
            self.selection.is_some()
        }
    }

    fn only_selection(&self) -> bool {
        self.speech.job.as_ref().map_or_else(
            || {
                self.speech
                    .selection_only
                    .unwrap_or_else(|| self.has_spoken_selection())
            },
            |job| job.only_selection,
        )
    }

    fn speech_toggle(&mut self, ctx: &Context) {
        if !self.can_speak() {
            self.speech.stop();
            if !self.access().copy {
                self.status = "此文件不允許擷取文字朗讀".into();
            }
            return;
        }
        self.speech.visible = true;
        if self.speech.job.is_some() {
            self.speech.toggle_pause();
            ctx.request_repaint();
            return;
        }
        let only_selection = self.only_selection();
        if only_selection && !self.has_spoken_selection() {
            self.speech.message = "請先選取要朗讀的文字".into();
            return;
        }
        if !self.speech.connect(ctx) {
            return;
        }
        let selected = if only_selection && !self.reading.single_column() {
            self.selection
        } else {
            None
        };
        let page = selected.map_or(self.page, |s| *s.pages().start());
        let last = selected.map_or(
            if only_selection {
                page
            } else {
                self.count() - 1
            },
            |s| *s.pages().end(),
        );
        let mut job = Job {
            tab: self.active_tab,
            page,
            last,
            selected,
            only_selection,
            paragraphs: Vec::new(),
            index: 0,
            skipped: 0,
            spoke: false,
            paused: false,
            stage: Stage::Loading,
        };
        if only_selection && self.reading.single_column() {
            job.load(self.reading.column_selection().unwrap_or_default());
        }
        self.speech.job = Some(job);
        self.speech.message.clear();
        self.speech.wave = None;
        self.follow_speech(page, selected);
        ctx.request_repaint();
    }

    fn follow_speech(&mut self, page: i32, selected: Option<TextSpan>) {
        if self.page != page {
            self.navigate(page);
            self.selection = selected;
        }
    }

    pub(super) fn speech_tick(&mut self, ctx: &Context) {
        if !self.speech.visible {
            return;
        }
        if !self.can_speak() || ctx.input(|i| i.viewport().close_requested()) {
            self.speech.close();
            return;
        }
        if self.speech.job.as_ref().is_some_and(|job| {
            job.tab != self.active_tab || job.page != self.page || job.last >= self.count()
        }) {
            self.speech.stop();
        }
        while let Some(client) = &self.speech.client {
            match client.rx.try_recv() {
                Ok(notice) => self.speech.process(notice),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.speech
                        .disconnect("Windows 語音已中斷。請按播放重試。".into());
                    break;
                }
            }
        }
        let Some(job) = &mut self.speech.job else {
            return;
        };
        if job.paused {
            return;
        }
        if job.stage == Stage::Loading {
            match self.page_text.get(&job.page) {
                Some(Some(layer)) => {
                    let text = if let Some(span) = job.selected {
                        span.selected_text(job.page, layer)
                    } else {
                        reading::Settings::reading_text(layer)
                    };
                    job.load(&text);
                }
                Some(None) => {
                    self.speech.stop();
                    self.speech.message = format!("未能讀取第 {} 頁文字", self.page + 1);
                    return;
                }
                None => {
                    self.queue_text(self.page);
                    return;
                }
            }
        }
        if job.stage != Stage::Next {
            return;
        }
        if job.index < job.paragraphs.len() {
            self.speech.prepare();
        } else if job.page < job.last {
            job.page += 1;
            job.stage = Stage::Loading;
            job.paragraphs.clear();
            let (page, selection) = (job.page, job.selected);
            self.follow_speech(page, selection);
            ctx.request_repaint();
        } else {
            let message = if !job.spoke {
                "沒有可朗讀的文字，掃描頁請先辨識文字".into()
            } else if job.skipped > 0 {
                format!("已讀完，跳過 {} 頁沒有文字的頁面", job.skipped)
            } else if job.only_selection {
                "已讀完所選文字".into()
            } else {
                "已讀完文件".into()
            };
            self.speech.stop();
            self.speech.message = message;
        }
    }
}
