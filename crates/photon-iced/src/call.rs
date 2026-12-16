//! The call area: where the call stands, who is in it, and each video track's newest picture.

use std::sync::Arc;

use iced::Element;
use iced::widget::{column, row, shader, text};
use photon_api::calls::{CallStatus, CallVm, ParticipantRow};
use photon_api::frames::FrameSink;
use photon_api::frontend::CallView;

use crate::shell::Message;
use crate::tile::VideoTile;
use crate::video::VideoFrames;

/// Each video tile's size; pictures are fitted inside it with their aspect ratio kept.
const TILE_WIDTH: f32 = 320.0;
const TILE_HEIGHT: f32 = 180.0;

/// The call as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct CallArea {
    call: CallVm,
    frames: VideoFrames,
}

impl CallView for CallArea {
    fn show_call(&mut self, call: &CallVm) {
        self.call.clone_from(call);
    }

    fn frames(&mut self) -> &mut impl FrameSink {
        &mut self.frames
    }
}

impl CallArea {
    /// The pictures kept for each video track.
    #[must_use]
    pub const fn video(&self) -> &VideoFrames {
        &self.frames
    }

    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        let mut area = column![text(status_line(&self.call.status))].spacing(4);
        for person in self.call.participants.iter() {
            area = area.push(text(participant_line(person)));
        }
        let tiles = self.frames.pictures().map(|(target, picture)| {
            shader(VideoTile::new(target.clone(), Arc::clone(picture)))
                .width(TILE_WIDTH)
                .height(TILE_HEIGHT)
                .into()
        });
        area.push(row(tiles).spacing(8)).into()
    }
}

/// The line the area shows for `status`. Every state is named here, with no catch-all arm,
/// so a new state does not compile until this GUI says how to draw it (spec 016 SC-004).
#[must_use]
pub fn status_line(status: &CallStatus) -> String {
    match status {
        CallStatus::Idle => "Not in a call.".to_owned(),
        CallStatus::Joining => "Joining the call…".to_owned(),
        CallStatus::Connected => "In the call.".to_owned(),
        CallStatus::Reconnecting { attempt } => format!("Reconnecting (try {attempt})…"),
        CallStatus::Failed(failure) => failure.to_string(),
        CallStatus::Leaving => "Leaving the call…".to_owned(),
    }
}

fn participant_line(person: &ParticipantRow) -> String {
    let mut line = person.user.as_str().to_owned();
    if person.speaking {
        line.push_str(" (speaking)");
    }
    if person.microphone_muted {
        line.push_str(" (muted)");
    }
    line
}
