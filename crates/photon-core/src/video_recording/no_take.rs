//! The browser records nothing yet: it has no encoder for it.

use std::sync::Arc;

use photon_api::DraftId;
use photon_api::drafts::DraftAttachment;
use photon_api::strings::MessageId;
use photon_api::video_recording::FilmSource;
use photon_api::video_recording::FilmingState;

use super::VideoRecorder;
use crate::camera_effect::CameraEffectControl;
use crate::device_check::CallStart;
use crate::device_check::CheckDevices;

/// Stands in for the open camera and microphone.
pub struct Devices(#[allow(dead_code, reason = "never made")] Arc<()>);

/// Never made here.
#[allow(dead_code, reason = "the shape of the real one")]
pub struct Take(Option<Devices>);

impl Take {
    pub const fn end(&mut self) -> Option<Devices> {
        self.0.take()
    }

    pub fn recorded(self) -> std::future::Ready<Option<DraftAttachment>> {
        drop(self.0);
        std::future::ready(None)
    }
}

/// Whether a screen can be recorded: never here.
pub const fn films_screen(_recorder: &VideoRecorder) -> bool {
    false
}

#[allow(clippy::unused_async, reason = "the shape of the real one")]
pub async fn record(
    recorder: Arc<VideoRecorder>,
    _devices: CheckDevices,
    _effects: Arc<CameraEffectControl>,
    _chosen: CallStart,
    draft: DraftId,
    source: FilmSource,
) {
    let turn = recorder.begin(&draft, source);
    let why = FilmingState::Failed(MessageId::CameraDidNotStart);
    recorder.show(turn, |shown| shown.state = why);
}
