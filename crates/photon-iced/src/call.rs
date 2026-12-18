//! The call area: where the call stands, who is in it, and each video track's newest picture.

use std::sync::Arc;

use iced::Element;
use iced::widget::{column, row, shader, text};
use photon_api::calls::{CallStatus, CallVm, ParticipantRow};
use photon_api::frames::FrameSink;
use photon_api::frontend::CallView;
use photon_api::ids::UserId;
use photon_api::parts::{TileKind, TileParts, TileVm};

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
    let mut line = TileLine::default();
    TileVm {
        user: person.user.clone(),
        name: Arc::from(person.user.as_str()),
        kind: TileKind::Camera,
        speaking: person.speaking,
        microphone_muted: person.microphone_muted,
        unsupported: None,
    }
    .draw(&mut line);
    line.0
}

/// One tile's pieces as a line of text.
#[derive(Default)]
struct TileLine(String);

impl TileParts for TileLine {
    fn tile(&mut self, _user: &UserId, _kind: TileKind) {}

    fn name(&mut self, name: &str) {
        name.clone_into(&mut self.0);
    }

    fn mute_badge(&mut self) {
        self.0.push_str(" (muted)");
    }

    fn speaking(&mut self) {
        self.0.push_str(" (speaking)");
    }

    // The tiles here are lines of text; cards and notices come with the tile chrome task.
    fn avatar_card(&mut self) {}

    fn unsupported(&mut self, _notice: &str) {}
}
