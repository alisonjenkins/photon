//! [`VoiceRecordingApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::DraftId;
use photon_api::Observable;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::voice_recording::VoiceRecording;
use photon_api::voice_recording::VoiceRecordingApi;
use photon_client::MediaDetails;
use photon_client::VoiceNote;
use photon_platform::MaybeSend;
use tracing::Instrument as _;

use crate::Core;
use crate::client_port::MessagesPort;
use crate::client_port::OutgoingFile;
use crate::voice_recording::record;

/// What a voice message is called where it is shown or saved as a file.
const FILE_NAME: &str = "Voice message.ogg";

impl<P: MessagesPort + Clone + MaybeSend + 'static> VoiceRecordingApi for Core<P> {
    fn records_voice(&self) -> bool {
        cfg!(not(target_arch = "wasm32")) && self.device_checks().devices().is_some()
    }

    fn voice_recording(&self) -> Arc<Observable<Option<VoiceRecording>>> {
        self.media.recorder.seen()
    }

    fn record_voice(&self, draft: &DraftId) -> BoxFuture<()> {
        let checks = self.device_checks();
        let Some(devices) = checks.devices().cloned() else {
            tracing::warn!("no microphone to record a voice message with");
            return Box::pin(std::future::ready(()));
        };
        Box::pin(
            record(
                Arc::clone(&self.media.recorder),
                devices,
                checks.microphone(),
                draft.clone(),
            )
            .instrument(tracing::info_span!("voice_recording.record")),
        )
    }

    fn stop_voice(&self) {
        self.media.recorder.stop();
    }

    fn discard_voice(&self) {
        self.media.recorder.discard();
    }

    fn send_voice(&self, _session: &Session<SignedIn>) -> BoxFuture<()> {
        let taken = Arc::clone(&self.media.recorder);
        let replies = Arc::clone(&self.replies);
        let port = self.port.clone();
        Box::pin(
            async move {
                let Some((turn, draft, recorded)) = taken.finish().await else {
                    return;
                };
                let (room, thread) = match &draft {
                    DraftId::Composer(room) => (room, None),
                    DraftId::Thread { room, root } => (room, Some(root.to_string())),
                    _ => {
                        tracing::error!("a voice message was recorded for no room");
                        taken.sent(turn, false);
                        return;
                    }
                };
                let reply = replies.get(&draft);
                let file = OutgoingFile {
                    filename: FILE_NAME.to_owned(),
                    bytes: recorded.file.clone(),
                    caption: None,
                    in_reply_to: reply.as_ref().map(|reply| reply.event.to_string()),
                    voice: Some(VoiceNote {
                        length: recorded.length,
                        loudness: recorded.loudness.clone(),
                    }),
                    details: MediaDetails::default(),
                };
                let sent = port.send_file(room.to_string(), thread, file).await;
                if let Err(error) = &sent {
                    tracing::warn!(%error, cause = ?std::error::Error::source(error), "voice message not sent");
                } else if let Some(reply) = reply {
                    replies.sent(&draft, &reply.event);
                }
                taken.sent(turn, sent.is_ok());
            }
            .instrument(tracing::info_span!("voice_recording.send")),
        )
    }
}
