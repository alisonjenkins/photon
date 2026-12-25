//! The browser records nothing yet: it has no encoder for it.

use std::sync::Arc;

use photon_api::DraftId;
use photon_api::strings::MessageId;
use photon_api::voice_recording::RecordingState;

use super::Recorded;
use super::VoiceRecorder;
use crate::device_check::CheckDevices;

/// Stands in for an open microphone.
pub(super) struct Microphone(#[allow(dead_code, reason = "never made")] Arc<()>);

/// Never made here.
#[allow(dead_code, reason = "the shape of the real one")]
pub(super) struct Take(Option<Microphone>);

impl Take {
    pub(super) const fn end(&mut self) -> Option<Microphone> {
        self.0.take()
    }

    pub(super) fn recorded(self) -> std::future::Ready<Option<Recorded>> {
        drop(self.0);
        std::future::ready(None)
    }
}

#[allow(clippy::unused_async, reason = "the shape of the real one")]
pub async fn record(
    recorder: Arc<VoiceRecorder>,
    _devices: CheckDevices,
    _microphone: Option<String>,
    draft: DraftId,
) {
    let turn = recorder.begin(&draft);
    let why = RecordingState::Failed(MessageId::MicrophoneUnsupported);
    recorder.show(turn, |shown| shown.state = why);
}
