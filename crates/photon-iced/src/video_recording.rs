//! Recording a video for a chat: what is recorded above the field while it records, and
//! what can be done with it.
//!
//! The core makes the recording ([`photon_api::video_recording`]). Once it is attached it is
//! the draft's, like any other file.

use std::sync::Arc;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::Row;
use iced::widget::column;
use iced::widget::container;
use iced::widget::shader;
use iced::widget::text;
use photon_api::DraftId;
use photon_api::drafts::DraftAttachment;
use photon_api::video_recording::FilmSource;
use photon_api::video_recording::FilmingState;
use photon_api::video_recording::LONGEST;
use photon_api::video_recording::VideoRecording;
use photon_api::video_recording::preview;
use photon_api::voice_messages::clock;
use photon_text::tr;

use crate::encryption::Words;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;
use crate::tile::VideoTile;
use crate::video::VideoFrames;

/// The ways in, beside a voice message that was just begun.
pub const FILM: &str = "Video instead";
pub const FILM_SCREEN: &str = "Screen instead";
pub const ATTACH: &str = "Stop and attach";
/// The same, once the camera is off.
pub const ATTACH_ENDED: &str = "Attach video";
pub const DISCARD: &str = "Discard";
pub const CLOSE: &str = "Close";

pub const OPENING: &str = "Starting your camera…";
/// While the desktop asks for a screen.
pub const PICKING: &str = "Pick what to record…";
pub const NO_SCREEN: &str = "The screen could not be recorded.";
pub const FINISHING: &str = "Finishing the video…";

/// The most room the picture takes. A chat beside a call is narrower than this.
const PICTURE: (f32, f32) = (400.0, 225.0);

/// What recording reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoRecordingMsg {
    /// Record for the open chat, in place of a voice message.
    Record(FilmSource),
    /// The camera or the screen opened, or did not.
    Opened,
    /// Stop, and attach the video to the draft it is for.
    Attach,
    /// The file to attach, and where; `None` when there is none.
    Finished(Option<(DraftId, DraftAttachment)>),
    Discard,
}

const fn send(message: VideoRecordingMsg) -> Message {
    Message::VideoRecording(message)
}

/// The recording as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct FilmingArea {
    /// What can be recorded here.
    pub sources: Vec<FilmSource>,
    recording: Option<VideoRecording>,
}

impl FilmingArea {
    pub fn show(&mut self, recording: Option<&VideoRecording>) {
        self.recording = recording.cloned();
    }

    /// Whether one is made for the composer of `draft`.
    #[must_use]
    pub fn is_for(&self, draft: Option<&DraftId>) -> bool {
        self.recording.as_ref().map(|recording| &recording.draft) == draft && draft.is_some()
    }

    /// Whether one that can still be attached is for another chat than `draft`.
    #[must_use]
    pub fn waits_elsewhere(&self, draft: Option<&DraftId>) -> bool {
        self.recording.as_ref().is_some_and(|recording| {
            draft != Some(&recording.draft)
                && matches!(
                    recording.state,
                    FilmingState::Recording | FilmingState::Ended
                )
        })
    }

    /// Whether the camera records for another chat than `draft`.
    #[must_use]
    pub fn films_for_another(&self, draft: Option<&DraftId>) -> bool {
        self.recording.as_ref().is_some_and(|recording| {
            draft != Some(&recording.draft)
                && matches!(
                    recording.state,
                    FilmingState::Starting | FilmingState::Recording
                )
        })
    }

    /// What is above the field of `draft`, if a video is made for it.
    #[must_use]
    pub fn view<'a>(
        &'a self,
        draft: Option<&DraftId>,
        frames: &'a VideoFrames,
        say: Words,
    ) -> Option<Element<'a, Message>> {
        let recording = self.recording.as_ref().filter(|_| self.is_for(draft))?;
        let line = line_of(recording, say);
        if recording.state != FilmingState::Recording {
            return Some(line);
        }
        Some(column![picture(recording.source, frames), line].spacing(8).boxed())
    }
}

/// The picture; a camera's is the way round a mirror shows it.
fn picture(source: FilmSource, frames: &VideoFrames) -> Element<'_, Message> {
    let target = preview();
    let inside = frames.picture(&target).map_or_else(
        || note(tr(OPENING)),
        |picture| {
            let video = VideoTile::new(target.clone(), Arc::clone(picture), frames.gpu().clone());
            shader(video.mirrored(source == FilmSource::Camera)).width(Fill).height(Fill).boxed()
        },
    );
    let (width, height) = PICTURE;
    container(container(inside).center_x(Fill).center_y(height).style(look::island))
        .width(Fill.max(width))
        .boxed()
}

fn note<'a>(line: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(line)
        .size(look::size::SMALL)
        .style(look::quiet_text)
        .boxed()
}

fn button<'a>(label: &'static str, message: VideoRecordingMsg) -> Element<'a, Message> {
    let style = if message == VideoRecordingMsg::Attach {
        look::primary
    } else {
        look::ghost
    };
    focusable_button(text(label).size(look::size::SMALL), send(message))
        .style(style)
        .boxed()
}

/// The ways from a voice message that was just begun to a video of one of `sources`.
pub fn film_buttons<'a>(sources: &[FilmSource]) -> impl Iterator<Item = Element<'a, Message>> {
    sources.iter().map(|source| {
        let label = match source {
            FilmSource::Camera => tr(FILM),
            FilmSource::Screen => tr(FILM_SCREEN),
        };
        button(label, VideoRecordingMsg::Record(*source))
    })
}

fn line_of<'a>(recording: &VideoRecording, say: Words) -> Element<'a, Message> {
    let line = Row::<Element<'_, Message>>::new().spacing(8).align_y(Center);
    let length = clock(recording.length);
    let discard = button(tr(DISCARD), VideoRecordingMsg::Discard);
    let line = match recording.state {
        FilmingState::Starting => {
            let opening = match recording.source {
                FilmSource::Camera => tr(OPENING),
                FilmSource::Screen => tr(PICKING),
            };
            line.push(note(opening)).push(discard)
        }
        FilmingState::Recording => line
            .push(note(tr!(
                "Recording {length} of {longest}",
                length = length,
                longest = clock(LONGEST)
            )))
            .push(button(tr(ATTACH), VideoRecordingMsg::Attach))
            .push(discard),
        FilmingState::Ended => line
            .push(note(tr!("Video, {length}", length = length)))
            .push(button(tr(ATTACH_ENDED), VideoRecordingMsg::Attach))
            .push(discard),
        FilmingState::Finishing => line.push(note(tr(FINISHING))),
        FilmingState::Failed(why) => line
            .push(note(say(why)))
            .push(button(tr(CLOSE), VideoRecordingMsg::Discard)),
        FilmingState::NoScreen => line
            .push(note(tr(NO_SCREEN)))
            .push(button(tr(CLOSE), VideoRecordingMsg::Discard)),
    };
    let silent = recording
        .no_sound
        .map(|why| note(tr!("Without sound: {why}", why = say(why))));
    line.extend(silent).wrap().vertical_spacing(4).boxed()
}
