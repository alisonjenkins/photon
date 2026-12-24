//! The call builder for the browser build: the signed-in client on the page's thread, the
//! browser's `LiveKit` media and the page's microphone and camera.
//!
//! Decided overnight, review: the SDK client is not `Send` in the browser, so a whole call runs
//! as one job on the client's [`LocalActor`]. Only the control requests and the status snapshot
//! cross into the job; the call ends when the requests' sender drops, as on the desktop.
//!
//! Decided overnight, review: the parts are the desktop's (`real.rs`) where the browser allows:
//! the same grant selection, membership sender, sync participants feed and key exchange. Media
//! is `WebCallMedia`, which sends the tracks of [`CallCapture`] itself, so there is no encoder.
//! The microphone and camera are opened before the join with one permission prompt, so the
//! join can publish them; the controls' capture then takes those same tracks.
//!
//! This user's own camera tile is read from the camera track (the capture's video sink); the
//! others' tiles come from the media backend's frame slots, as on the desktop.
//!
//! A screen share goes through the browser's picker; the media backend sends the picked
//! stream's video and, where the browser gave one, its audio (a tab's sound, say). Its frames
//! feed only this user's own share tile.

use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use photon_client::CallAccount;
use photon_matrixrtc::keys::{
    CallKeyRing, DEFAULT_KEY_SWITCH_DELAY_MS, KeySource, OsKeySource,
};
use photon_matrixrtc::sfu_grant::GrantRequest;
use photon_matrixrtc::sfu_grant::delegated::DelegatedGrant;
use photon_matrixrtc::sfu_grant::legacy::LegacyGrant;
use photon_matrixrtc::sfu_grant::select::SelectingGrant;
use photon_matrixrtc::transports;
use photon_platform::call_media::{FrameSlot, ParticipantId, TrackKind};
use photon_platform::capture::{AudioFrameSink, VideoFrameSink};
use photon_platform::local_actor::LocalActor;
use photon_platform::{BoxFuture, Traced};
use photon_types::{CorrelationId, VideoPicture};
use photon_browser::call_capture::CallCapture;
use photon_browser::call_media::WebCallMedia;
use photon_browser::e2ee::E2eeOptions;
use photon_browser::screen::web_screen_backends;
use futures_channel::mpsc::UnboundedReceiver;

use photon_native::share::control::{AppShare, ScreenBackends, ShareControlsExt};

use photon_core::call::controls::{CallControlRequest, CallControls};
use photon_core::call::keys::KeyExchange;
use photon_core::CallShared;
use photon_core::device_check::CallStart;
use photon_core::voice::VoiceControl;
use photon_core::call::owner::{CallBuilder, CallParts, fail_until_left, run_call};
use photon_core::call::participants::SyncParticipants;
use photon_core::call::delayed_leave::HeldLeave;
use photon_core::call::session::{CallSession, CallSessionConfig, HttpMembership, SentJoin};
use photon_core::call::state::{CallError, ReconnectPolicy};
use photon_core::client_port::{CallsPort, RealPort};

use crate::voice::mic_processing;

/// Lifetime of the membership event we send; the contract's captured value (4 h).
const MEMBERSHIP_EXPIRES_MS: u64 = 14_400_000;

/// What the call job takes when it starts; left behind when the job never ran.
type Handed = Arc<Mutex<Option<(UnboundedReceiver<CallControlRequest>, Arc<CallShared>)>>>;

/// Runs each call as a job on the client's thread.
#[derive(Clone)]
pub struct WebCallBuilder {
    actor: LocalActor<RealPort>,
}

impl std::fmt::Debug for WebCallBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebCallBuilder").finish_non_exhaustive()
    }
}

impl WebCallBuilder {
    #[must_use]
    pub const fn new(actor: LocalActor<RealPort>) -> Self {
        Self { actor }
    }
}

impl CallBuilder for WebCallBuilder {
    fn run(
        &self,
        room_id: String,
        requests: UnboundedReceiver<CallControlRequest>,
        status: Arc<CallShared>,
    ) -> BoxFuture<'static, ()> {
        let handed: Handed = Arc::new(Mutex::new(Some((requests, status))));
        let call = self.actor.call({
            let handed = Arc::clone(&handed);
            let room_id = room_id.clone();
            move |port: RealPort| async move {
                let taken = handed.lock().unwrap_or_else(PoisonError::into_inner).take();
                if let Some((requests, status)) = taken {
                    run_on_client(&port, room_id, requests, status).await;
                }
            }
        });
        Box::pin(async move {
            if call.await.is_ok() {
                return;
            }
            let left = handed.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some((requests, status)) = left {
                let reason = "the signed-in client has stopped".to_owned();
                fail_until_left(
                    room_id,
                    CallError::MembershipNotSent { reason },
                    requests,
                    status,
                )
                .await;
            }
        })
    }
}

/// The call in `room_id` over `port`, until it is left.
async fn run_on_client(
    port: &RealPort,
    room_id: String,
    requests: UnboundedReceiver<CallControlRequest>,
    status: Arc<CallShared>,
) {
    let account = match port.call_account() {
        Ok(account) => account,
        Err(error) => {
            let reason = error.to_string();
            return fail_until_left(
                room_id,
                CallError::MembershipNotSent { reason },
                requests,
                status,
            )
            .await;
        }
    };
    let service_url = match transports::discover(&account.http, &account.homeserver).await {
        Ok(found) => found.transports.into_iter().next(),
        Err(error) => {
            let reason = error.to_string();
            return fail_until_left(
                room_id,
                CallError::SfuUnreachable { reason },
                requests,
                status,
            )
            .await;
        }
    };
    let Some(service_url) = service_url else {
        // `discover` never returns an empty list; fail the call if it ever does.
        let reason = "the homeserver advertised no LiveKit service".to_owned();
        return fail_until_left(
            room_id,
            CallError::SfuUnreachable { reason },
            requests,
            status,
        )
        .await;
    };
    let capture = CallCapture::default();
    capture.set_microphone_processing(mic_processing(status.voice().voice()));
    let mut parts = assemble(
        account,
        &room_id,
        &service_url.livekit_service_url,
        &capture,
        Arc::clone(status.voice()),
        &status.call_start(),
    );
    parts.session = parts.session.with_volumes(status.call_start().volumes);
    capture.prepare().await;
    run_call(parts, room_id, requests, status).await;
}

type Grants = SelectingGrant<
    DelegatedGrant<photon_client::ClientHttp>,
    LegacyGrant<photon_client::ClientHttp>,
>;

type Parts = CallParts<
    Traced<WebCallMedia>,
    Grants,
    HttpMembership<photon_client::ClientHttp>,
    Traced<CallCapture>,
    Traced<CallCapture>,
    AppShare,
    SyncParticipants<photon_client::CallMemberWatch>,
    photon_client::ClientToDevice,
>;

/// Everything one call runs on, sending the tracks of `capture`. Opens no device and no
/// socket: the session and controls do that when the call starts.
#[allow(clippy::too_many_lines)]
fn assemble(
    account: CallAccount,
    room_id: &str,
    livekit_service_url: &str,
    capture: &CallCapture,
    voice: Arc<VoiceControl>,
    start: &CallStart,
) -> Parts {
    let (incoming, feed_guard) = account.key_feed(room_id).into_parts();
    let members = account.member_watch(room_id);
    let CallAccount {
        homeserver,
        user_id,
        device_id,
        http,
        to_device,
        ..
    } = account;
    let id = CorrelationId::default();
    let own = ParticipantId {
        user_id: user_id.clone(),
        device_id: device_id.clone(),
    };
    let source: Box<dyn KeySource> = Box::new(OsKeySource);
    let keys = KeyExchange {
        port: Arc::new(to_device),
        incoming,
        ring: CallKeyRing::new(
            room_id,
            &user_id,
            &device_id,
            source,
            DEFAULT_KEY_SWITCH_DELAY_MS,
        ),
        own: own.clone(),
        clock: photon_core::runtime::call_clock(),
        hold: Some(Box::new(feed_guard)),
    };
    let grants = SelectingGrant::new(
        DelegatedGrant::new(http.clone(), homeserver.clone()),
        LegacyGrant::new(
            http.clone(),
            homeserver.clone(),
            user_id.clone(),
            livekit_service_url,
        ),
    );
    let membership = HttpMembership {
        port: http,
        homeserver,
        room_id: room_id.to_owned(),
        user_id,
        device_id: device_id.clone(),
        livekit_service_url: livekit_service_url.to_owned(),
        livekit_alias: room_id.to_owned(),
        intent: start.intent().to_owned(),
        expires_ms: MEMBERSHIP_EXPIRES_MS,
        sent: SentJoin::default(),
        held: HeldLeave::default(),
        voice,
    };
    let keep_alive = membership.keep_alive(photon_core::runtime::call_clock());
    let participants = SyncParticipants {
        source: members,
        own,
    };
    // The browser sends the tracks itself: the microphone's frames go nowhere, the camera's
    // only to this user's own tile.
    let audio_sink: AudioFrameSink = Rc::new(|_| {});
    let camera_preview = FrameSlot::default();
    let video_sink: VideoFrameSink = {
        let preview = camera_preview.clone();
        Rc::new(move |frame: VideoPicture| preview.put(frame))
    };
    let screen_preview = FrameSlot::default();
    let screen_sink: VideoFrameSink = {
        let preview = screen_preview.clone();
        Rc::new(move |frame: VideoPicture| preview.put(frame))
    };
    let screen_audio_sink: AudioFrameSink = Rc::new(|_| {});
    let (screen, share_audio) = web_screen_backends();
    let provider = screen.track_provider(capture.track_provider());
    let screen_backends = ScreenBackends {
        capture: Arc::new(Traced::new(screen, id.clone())),
        audio: Arc::new(Traced::new(share_audio, id.clone())),
    };
    let media = WebCallMedia::new(provider, E2eeOptions::default());
    CallParts {
        session: CallSession::new(
            Traced::new(media, id.clone()),
            grants,
            membership,
            CallSessionConfig {
                grant_request: GrantRequest {
                    room_id: room_id.to_owned(),
                    device_id,
                },
                publish: start
                    .camera_on
                    .then_some(TrackKind::Camera)
                    .into_iter()
                    .chain(start.microphone_on.then_some(TrackKind::Microphone))
                    .collect(),
                reconnect: ReconnectPolicy::default(),
            },
        )
        .with_local_preview(TrackKind::Camera, camera_preview)
        .with_local_preview(TrackKind::Screen, screen_preview),
        controls: CallControls::<_, _, AppShare>::new(
            Traced::new(capture.clone(), id.clone()),
            Traced::new(capture.clone(), id),
            audio_sink,
            video_sink,
        )
        .with_screen_sinks(screen_sink, screen_audio_sink)
        .with_screen_backends(screen_backends),
        participants,
        keys,
        keep_alive,
    }
}
