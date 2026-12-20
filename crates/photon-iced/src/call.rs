//! The call area: where the call stands, who is in it, and each video track's newest picture.

use iced::Widget as _;
use iced::widget::{column, text};
use iced::window;
use iced::{Element, Size, Task};
use photon_api::calls::{CallPrefs, CallStatus, CallVm};
use photon_api::frames::{FrameSink, FrameTarget, VideoTrack};
use photon_api::frontend::CallView;

use crate::share_window;
use crate::share_zoom::ZoomMsg;
use crate::shell::Message;
use crate::stage::{Slot, Stage, StageMsg, VolumeChange, slots};
use crate::tile_chrome::fallback_name;
use crate::video::VideoFrames;
use crate::windows::{Windows, open_size, window_title};

/// The call as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct CallArea {
    call: CallVm,
    frames: VideoFrames,
    stage: Stage,
    windows: Windows,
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

    /// The windows popped-out screens are in.
    #[must_use]
    pub const fn windows(&self) -> &Windows {
        &self.windows
    }

    /// Opens a window of its own for the watched screen `target`. Nothing happens when it is
    /// not a screen with a picture, or already has a window.
    pub fn pop_out(&mut self, target: FrameTarget) -> Task<Message> {
        let Some(picture) = self.frames.picture(&target) else {
            return Task::none();
        };
        if target.track != VideoTrack::Screen || self.windows.is_popped(&target) {
            return Task::none();
        }
        let (width, height) = open_size(picture.width, picture.height);
        let (id, open) = window::open(window::Settings {
            size: Size::new(width, height),
            // A close request is the shell's to answer, so it can put the screen back.
            exit_on_close_request: false,
            ..window::Settings::default()
        });
        self.windows.pop_out(target.clone(), id);
        self.stage.unpin(&Slot::Video(target.clone()));
        tracing::info!(user = %target.user, "screen share popped out into its own window");
        open.map(|_| Message::Done)
    }

    /// Closes `target`'s window, which puts the screen back on the stage.
    pub fn put_back(&mut self, target: &FrameTarget) -> Task<Message> {
        self.windows.put_back(target).map_or_else(Task::none, |id| {
            tracing::info!(user = %target.user, "screen share put back");
            window::close(id)
        })
    }

    /// The user asked window `id` to close: closes it if it is a pop-out, and says so.
    pub fn close_requested(&mut self, id: window::Id) -> Option<Task<Message>> {
        let target = self.windows.target_of(id)?.clone();
        Some(self.put_back(&target))
    }

    /// Window `id` is gone: its screen goes back to the stage.
    pub fn window_closed(&mut self, id: window::Id) {
        if self.windows.forget(id).is_some() {
            tracing::info!(?id, "pop-out window closed");
        }
    }

    /// Closes the windows whose share ended, or all of them once the call is over.
    pub fn close_dead_windows(&mut self) -> Task<Message> {
        let gone = if self.call.status == CallStatus::Idle {
            self.windows.clear()
        } else {
            let frames = &self.frames;
            self.windows
                .retain_live(|target| frames.picture(target).is_some())
        };
        Task::batch(gone.into_iter().map(window::close))
    }

    /// What pop-out window `id` shows, or `None` when it is not one.
    #[must_use]
    pub fn window_view(&self, id: window::Id) -> Option<Element<'_, Message>> {
        let target = self.windows.target_of(id)?;
        Some(share_window::view(target, &self.stage, &self.frames))
    }

    /// The title of pop-out window `id`, or `None` when it is not one.
    #[must_use]
    pub fn window_title(&self, id: window::Id) -> Option<String> {
        let target = self.windows.target_of(id)?;
        let theirs = self
            .call
            .participants
            .iter()
            .any(|person| person.user == target.user);
        let name = theirs.then(|| fallback_name(&target.user));
        Some(window_title(name.as_deref()))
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
        let area = column![text(status_line(&self.call.status))].spacing(4);
        let stage = self
            .stage
            .view(&self.call.participants, &self.frames, &self.windows)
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
