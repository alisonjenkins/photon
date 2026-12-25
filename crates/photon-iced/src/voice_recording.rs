//! Recording a voice message: the line above the field that says how it goes, and what can
//! be done with it.
//!
//! The core holds the recording ([`photon_api::voice_recording`]). One made in another chat
//! is never thrown away without asking.

use iced::Center;
use iced::Element;
use iced::Length;
use iced::Widget as _;
use iced::widget::Row;
use iced::widget::progress_bar;
use iced::widget::row;
use iced::widget::text;
use photon_api::DraftId;
use photon_api::video_recording::FilmSource;
use photon_api::voice_messages::clock;
use photon_api::voice_recording::RecordingState;
use photon_api::voice_recording::VoiceRecording;
use photon_text::tr;

use crate::encryption::Words;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;
use crate::video_recording::film_buttons;

/// The button beside the field.
pub const RECORD: &str = "Record";
pub const STOP: &str = "Stop";
pub const SEND: &str = "Send voice message";
pub const SEND_AGAIN: &str = "Send again";
pub const DISCARD: &str = "Discard";
pub const CLOSE: &str = "Close";
pub const START_OVER: &str = "Discard it and record";
pub const KEEP: &str = "Keep it";

pub const OPENING: &str = "Opening the microphone…";
pub const SENDING: &str = "Sending the voice message…";
pub const NOT_SENT: &str = "The voice message was not sent.";
/// Asked before a recording made in another chat gives way.
pub const ELSEWHERE: &str = "A voice message you recorded in another chat is not sent yet.";

const LEVEL_WIDTH: f32 = 120.0;

/// What recording reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceRecordingMsg {
    /// The Record button. Asks first when a recording waits in another chat.
    Record,
    /// Give up the one in another chat, and record.
    StartOver,
    /// Leave the one in another chat as it is.
    Keep,
    /// The microphone opened or did not, or the recording was sent or was not.
    Done,
    Stop,
    Send,
    Discard,
}

const fn send(message: VoiceRecordingMsg) -> Message {
    Message::VoiceRecording(message)
}

/// The recording as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct RecordingArea {
    /// Voice messages can be recorded here.
    pub can_record: bool,
    recording: Option<VoiceRecording>,
    /// The chat where Record was pressed while a recording waits in another.
    asked_in: Option<DraftId>,
}

impl RecordingArea {
    pub fn show(&mut self, recording: Option<&VoiceRecording>) {
        self.recording = recording.cloned();
        if self.recording.is_none() {
            self.asked_in = None;
        }
    }

    /// Whether the composer of `draft` has the Record button.
    #[must_use]
    pub fn offers(&self, draft: Option<&DraftId>) -> bool {
        let here = self.recording.as_ref().map(|recording| &recording.draft);
        self.can_record && draft.is_some() && here != draft
    }

    /// Whether a recording that is not sent waits in another chat than `draft`.
    #[must_use]
    pub fn waits_elsewhere(&self, draft: &DraftId) -> bool {
        self.recording.as_ref().is_some_and(|recording| {
            recording.draft != *draft && !matches!(recording.state, RecordingState::Failed(_))
        })
    }

    /// Whether the microphone hears for another chat than `draft`.
    #[must_use]
    pub fn hears_for_another(&self, draft: Option<&DraftId>) -> bool {
        self.recording.as_ref().is_some_and(|recording| {
            draft != Some(&recording.draft)
                && matches!(
                    recording.state,
                    RecordingState::Starting | RecordingState::Recording
                )
        })
    }

    /// Ask in the chat of `draft` whether the recording in another may go, or stop asking.
    pub fn ask(&mut self, draft: Option<DraftId>) {
        self.asked_in = draft;
    }

    /// The line above the field of `draft`, if there is something to say. Where `videos` can be
    /// recorded, it has the ways to them.
    #[must_use]
    pub fn view(
        &self,
        draft: Option<&DraftId>,
        videos: &[FilmSource],
        say: Words,
    ) -> Option<Element<'_, Message>> {
        let draft = draft?;
        let recording = self.recording.as_ref()?;
        if recording.draft == *draft {
            return Some(line_of(recording, videos, say));
        }
        (self.asked_in.as_ref() == Some(draft)).then(|| {
            row![
                note(tr(ELSEWHERE)),
                button(tr(START_OVER), VoiceRecordingMsg::StartOver),
                button(tr(KEEP), VoiceRecordingMsg::Keep),
            ]
            .spacing(8)
            .align_y(Center)
            .boxed()
        })
    }
}

fn note<'a>(line: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(line)
        .size(look::size::SMALL)
        .style(look::quiet_text)
        .boxed()
}

fn button<'a>(label: &'static str, message: VoiceRecordingMsg) -> Element<'a, Message> {
    let style = if matches!(message, VoiceRecordingMsg::Send) {
        look::primary
    } else {
        look::ghost
    };
    focusable_button(text(label).size(look::size::SMALL), send(message))
        .style(style)
        .boxed()
}

fn line_of<'a>(
    recording: &VoiceRecording,
    videos: &[FilmSource],
    say: Words,
) -> Element<'a, Message> {
    let mut line = Row::<Element<'_, Message>>::new().spacing(8).align_y(Center);
    let length = clock(recording.length);
    let discard = button(tr(DISCARD), VoiceRecordingMsg::Discard);
    let begun = matches!(
        recording.state,
        RecordingState::Starting | RecordingState::Recording | RecordingState::Failed(_)
    );
    let line = match recording.state {
        RecordingState::Starting => line.push(note(tr(OPENING))).push(discard),
        RecordingState::Recording => {
            let level = progress_bar(0.0..=100.0, f32::from(recording.level))
                .length(Length::Fixed(LEVEL_WIDTH))
                .girth(8);
            line = line
                .push(note(tr!("Recording {length}", length = length)))
                .push(level.boxed());
            line.push(button(tr(STOP), VoiceRecordingMsg::Stop))
                .push(button(tr(SEND), VoiceRecordingMsg::Send))
                .push(discard)
        }
        RecordingState::Stopped => line
            .push(note(tr!("Voice message, {length}", length = length)))
            .push(button(tr(SEND), VoiceRecordingMsg::Send))
            .push(discard),
        RecordingState::Sending => line.push(note(tr(SENDING))),
        RecordingState::NotSent => line
            .push(note(tr(NOT_SENT)))
            .push(button(tr(SEND_AGAIN), VoiceRecordingMsg::Send))
            .push(discard),
        RecordingState::Failed(why) => line
            .push(note(say(why)))
            .push(button(tr(CLOSE), VoiceRecordingMsg::Discard)),
    };
    // The last, so that no other button moves when they go.
    line.extend(film_buttons(if begun { videos } else { &[] }))
        .wrap()
        .vertical_spacing(4)
        .boxed()
}
