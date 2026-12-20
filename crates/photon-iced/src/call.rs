//! The call area: where the call stands, who is in it, and each video track's newest picture.

use iced::Element;
use iced::Length;
use iced::Widget as _;
use iced::widget::{column, row, shader, text};
use photon_api::calls::{CallPrefs, CallStatus, CallVm};
use photon_api::frames::FrameSink;
use photon_api::frontend::CallView;

use crate::share_zoom::ZoomMsg;
use crate::shell::Message;
use crate::stage::{Stage, StageMsg, VolumeChange, slots};
use crate::tile::GpuConnector;
use crate::video::VideoFrames;

/// The call as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct CallArea {
    call: CallVm,
    frames: VideoFrames,
    stage: Stage,
}

impl CallView for CallArea {
    fn show_call(&mut self, call: &CallVm) {
        self.call.clone_from(call);
        if call.status == CallStatus::Idle {
            self.stage.reset();
        }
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

    /// Apply a stage message; the volume the core should play a person at, if it changed one.
    pub fn stage_update(&mut self, message: StageMsg) -> Option<VolumeChange> {
        self.stage.update(message)
    }

    /// Whether a call is held (joining, in it, reconnecting, failed or leaving), so the
    /// window makes room for the stage.
    #[must_use]
    pub fn held(&self) -> bool {
        self.call.status != CallStatus::Idle
    }

    /// Whether a screen share fills the stage as a watch party.
    #[must_use]
    pub fn watching(&self) -> bool {
        let slots = slots(
            &self.call.participants,
            self.frames.pictures().map(|(target, _)| target),
        );
        self.stage.watching(&slots)
    }

    /// Apply a zoom key to the watched screen, if there is one.
    pub fn zoom_key(&mut self, step: ZoomMsg) {
        let slots = slots(
            &self.call.participants,
            self.frames.pictures().map(|(target, _)| target),
        );
        if let Some(target) = self.stage.zoomable(&slots, &self.call.participants) {
            self.stage.update(StageMsg::Zoom(target, step));
        }
    }

    /// Take the user's call settings: how a speaking person's tile shows it.
    pub const fn show_prefs(&mut self, prefs: &CallPrefs) {
        self.stage.set_look(prefs.speaking);
    }

    /// The call as the core last published it.
    #[must_use]
    pub const fn vm(&self) -> &CallVm {
        &self.call
    }

    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        // One pixel, drawn first: it hands iced's device to the GPU slot before any call video
        // arrives, so the first GPU frame is not refused for lack of a device.
        let connector = shader(GpuConnector::new(self.frames.gpu().clone()))
            .width(Length::Fixed(1.0))
            .height(Length::Fixed(1.0));
        let area =
            column![row![text(status_line(&self.call.status)), connector].spacing(4)].spacing(4);
        let stage = self
            .stage
            .view(&self.call.participants, &self.frames)
            .map(Message::Stage);
        area.push(stage.boxed()).boxed()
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
