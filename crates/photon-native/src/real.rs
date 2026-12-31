//! The call builder for the running app: the signed-in client's HTTP adapter, the real membership
//! and grant senders, `LiveKit` media and the platform's microphone and camera.
//!
//! Decided overnight, review: each call builds its own media backend, devices, grant providers
//! and participants feed, so nothing outlives the call. The account (homeserver, user, device and
//! the adapter) is read when the join starts, not when the app starts, so a join before sign-in
//! fails that call with a reason instead of the app at launch.
//!
//! Decided overnight, review: the homeserver advertises the `LiveKit` service
//! (`transports::discover`) and the first one is used. The delegated grant is tried first and the
//! legacy one is the fallback (`SelectingGrant`), as the contract's R15 says.
//!
//! Decided overnight, review: the call key exchange runs over the account's Olm to-device port and
//! its feed of decrypted key events. The feed starts when the call is assembled, before the
//! membership event goes out, so a key a peer sends in reply is not missed.
//!
//! Decided overnight, review: the participants feed is the account's member watch, so a joiner
//! is seen when sync delivers their membership, with no request to the homeserver.
//!
//! Decided overnight, review: the capture sinks feed a [`MediaPipeline`] that encodes (Opus,
//! VP8) and writes to the session's transport; see `media_pipeline`. A test build with
//! synthetic media also swaps the audio output for a null sink, so a call never opens a speaker.
//!
//! Decided overnight, review: the controls also get the pipeline's screen sinks, so a share
//! started with them is encoded and sent. They also get the screen backends of `screen` (the
//! platform's, or the synthetic ones of a test run), so `StartScreenShare` can run the share.
//!
//! Decided, spec 012: when the builder has a stream provider (OBS over WHIP), the controls get it,
//! so `StartStreamShare` can listen for OBS; its pump runs on the call's tokio runtime.
//!
//! The media spans every homeserver in the call (spec 021): `MultiSfu` publishes on ours and
//! receives from the others'.
//!
//! Not wired yet: remote audio is decoded and played by the room, not
//! by the call layer, so it has no counters on the app's diagnostics line.

use std::sync::Arc;

use photon_client::CallAccount;
use photon_matrixrtc::keys::{
    CallKeyRing, DEFAULT_KEY_SWITCH_DELAY_MS, KeySource, OsKeySource,
};
use photon_matrixrtc::membership::server_name_of;
use photon_matrixrtc::sfu_grant::GrantRequest;
use photon_matrixrtc::sfu_grant::delegated::DelegatedGrant;
use photon_matrixrtc::sfu_grant::legacy::LegacyGrant;
use photon_matrixrtc::sfu_grant::remote::RemoteGrants;
use photon_matrixrtc::sfu_grant::select::SelectingGrant;
use photon_matrixrtc::transports;
use photon_platform::call_media::{FrameSlot, ParticipantId, TrackKind};
use photon_platform::capture::AudioFrameSink;
use photon_platform::{BoxFuture, Traced};
use photon_types::CorrelationId;
use photon_webrtc::LiveKitCallMedia;
use photon_webrtc::livekit::SfuTrust;
use futures_channel::mpsc::UnboundedReceiver;

use photon_core::authorities::AuthoritySettings;
use photon_core::call::controls::CallControlRequest;
use photon_core::call::keys::KeyExchange;
use photon_core::call::media_pipeline::{CallChoices, MediaPipeline};
use photon_core::call::multi_sfu::{HttpRemoteSfus, MultiSfu};
use photon_core::proxy::ProxySettings;
use photon_core::call::owner::{CallBuilder, CallParts, fail_until_left, run_call};
use photon_core::call::participants::SyncParticipants;
use photon_core::call::delayed_leave::HeldLeave;
use photon_core::call::session::{CallSession, CallSessionConfig, HttpMembership, SentJoin};
use photon_core::call::state::{CallError, ReconnectPolicy};
use photon_core::client_port::ClientPort;
use photon_core::device_check::CallStart;
use photon_core::CallShared;

use crate::devices::{CallAudio, CallCamera, synthetic_requested};
use crate::native_encoders::NativeCallEncoders;
use crate::screen;
use crate::share::control::{AppShare, CallControls, ShareControlsExt};
use crate::stream_share::{SpawnPump, StreamShares};
use crate::voice::NativeVoiceBackends;
use photon_decoder::SandboxedDecoders;
use photon_platform::SourceChooser;
use photon_platform::VideoDecoderFactory;
use photon_platform::encoded_share::EncodedShareProvider;
use photon_platform::loudness::EvenLoudness;
use photon_platform::voice_places::VoicePlaces;

/// Lifetime of the membership event we send; the contract's captured value (4 h).
const MEMBERSHIP_EXPIRES_MS: u64 = 14_400_000;

/// Runs each call over the signed-in client of `port`.
#[derive(Clone)]
pub struct RealCallBuilder {
    port: Arc<dyn ClientPort + Send + Sync>,
    streams: Option<Arc<dyn EncodedShareProvider>>,
    even_loudness: EvenLoudness,
    voice_places: VoicePlaces,
    source_chooser: SourceChooser,
    authorities: AuthoritySettings,
}

impl std::fmt::Debug for RealCallBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RealCallBuilder").finish_non_exhaustive()
    }
}

impl RealCallBuilder {
    #[must_use]
    pub fn new(port: Arc<dyn ClientPort + Send + Sync>) -> Self {
        Self {
            port,
            streams: None,
            even_loudness: EvenLoudness::default(),
            voice_places: VoicePlaces::default(),
            source_chooser: SourceChooser::default(),
            authorities: AuthoritySettings::beside(ProxySettings::system()),
        }
    }

    /// Let calls connect to a media server whose certificate comes from one of `authorities`,
    /// read as each call starts.
    #[must_use]
    pub fn trusting(mut self, authorities: AuthoritySettings) -> Self {
        self.authorities = authorities;
        self
    }

    /// Let calls share the stream `provider` opens (OBS over WHIP).
    #[must_use]
    pub fn with_stream_provider(mut self, provider: Arc<dyn EncodedShareProvider>) -> Self {
        self.streams = Some(provider);
        self
    }

    /// Play each person in a call from where `places` says.
    #[must_use]
    pub fn with_voice_places(mut self, places: VoicePlaces) -> Self {
        self.voice_places = places;
        self
    }

    /// Ask what to share with `chooser`, on a platform that has no picker of its own.
    #[must_use]
    pub fn with_source_chooser(mut self, chooser: SourceChooser) -> Self {
        self.source_chooser = chooser;
        self
    }

    /// Bring everyone in a call to one loudness while `switch` is on.
    #[must_use]
    pub fn with_even_loudness(mut self, switch: EvenLoudness) -> Self {
        self.even_loudness = switch;
        self
    }
}

impl CallBuilder for RealCallBuilder {
    fn run(
        &self,
        room_id: String,
        requests: UnboundedReceiver<CallControlRequest>,
        status: Arc<CallShared>,
    ) -> BoxFuture<'static, ()> {
        let builder = self.clone();
        Box::pin(async move {
            let account = match builder.port.call_account() {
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
            let voice = Arc::clone(status.voice());
            voice.set_backends(Arc::new(NativeVoiceBackends));
            crate::upstream::probe_upstream(Arc::clone(&voice));
            status
                .camera_effects()
                .set_backends(crate::camera_effects::NativeCameraEffects::shared());
            let start = status.call_start();
            let parts = assemble(
                account,
                &room_id,
                &service_url.livekit_service_url,
                builder,
                CallChoices {
                    voice,
                    camera_effects: Arc::clone(status.camera_effects()),
                    quality: status.video_quality(),
                    topic: Arc::clone(status.topic()),
                    clips: Arc::clone(status.clips()),
                },
                start,
            );
            let Some(parts) = parts else {
                return fail_until_left(
                    room_id,
                    CallError::MembershipNotSent {
                        reason: "the media encoder threads could not start".to_owned(),
                    },
                    requests,
                    status,
                )
                .await;
            };
            let played = Arc::clone(status.voice());
            photon_media::playback_tap::set(Some(Arc::new(move |samples, rate, channels| {
                played.played().offer(samples, rate, channels);
                played.tape().offer_heard(samples, rate, channels);
            })));
            let voice = Arc::clone(status.voice());
            #[cfg(any(target_os = "linux", windows))]
            crate::computer_sound::follow(&voice);
            run_call(parts, room_id, requests, status).await;
            voice.played().follow_all(None);
            photon_media::playback_tap::set(None);
        })
    }
}

type Grants = SelectingGrant<
    DelegatedGrant<photon_client::ClientHttp>,
    LegacyGrant<photon_client::ClientHttp>,
>;

type Parts = CallParts<
    MultiSfu,
    Grants,
    HttpMembership<photon_client::ClientHttp>,
    Traced<CallAudio>,
    Traced<CallCamera>,
    AppShare,
    SyncParticipants<photon_client::CallMemberWatch>,
    photon_client::ClientToDevice,
>;

/// The tracks a call sends from the start.
fn publish(camera: bool, microphone: bool) -> Vec<TrackKind> {
    let camera = camera.then_some(TrackKind::Camera);
    let microphone = microphone.then_some(TrackKind::Microphone);
    camera.into_iter().chain(microphone).collect()
}

/// The authorities the person added, for this call. Without them a media server they signed is not
/// reached, and the call says so; one with a public certificate still is.
fn sfu_trust(added: &AuthoritySettings) -> SfuTrust {
    let trust = added
        .read()
        .map_err(|error| error.to_string())
        .and_then(|added| SfuTrust::with(added.der()).map_err(|error| error.to_string()));
    trust.unwrap_or_else(|reason| {
        tracing::warn!(%reason, "the added certificate authorities are not used for this call");
        SfuTrust::default()
    })
}

/// Everything one call runs on. Opens no device and no socket: the session and controls do that
/// when the call starts.
// One list of the call's parts; splitting it would only move lines between helpers.
#[allow(clippy::too_many_lines)]
fn assemble(
    account: CallAccount,
    room_id: &str,
    livekit_service_url: &str,
    builder: RealCallBuilder,
    choices: CallChoices,
    start: CallStart,
) -> Option<Parts> {
    let (incoming, feed_guard) = account.key_feed(room_id).into_parts();
    let members = account.member_watch(room_id).with_lock();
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
        own,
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
    let grant_request = GrantRequest {
        room_id: room_id.to_owned(),
        device_id: device_id.clone(),
    };
    let remotes = RemoteGrants::new(
        http.clone(),
        homeserver.clone(),
        user_id.clone(),
        // Only a test stack on this machine has a plain-text service of its own.
        livekit_service_url.starts_with("http://"),
    );
    let media = LiveKitCallMedia::new(Arc::new(SandboxedDecoders::for_this_system()))
        .trusting(sfu_trust(&builder.authorities))
        .with_even_loudness(builder.even_loudness)
        .with_voice_places(builder.voice_places);
    let media = MultiSfu::new(
        Arc::new(Traced::new(media, id.clone())),
        Arc::new(HttpRemoteSfus::new(remotes, grant_request.clone())),
        livekit_service_url,
        server_name_of(&user_id),
    );
    let membership = HttpMembership {
        port: http,
        homeserver,
        room_id: room_id.to_owned(),
        user_id: user_id.clone(),
        device_id: device_id.clone(),
        livekit_service_url: livekit_service_url.to_owned(),
        livekit_alias: room_id.to_owned(),
        intent: start.intent().to_owned(),
        expires_ms: MEMBERSHIP_EXPIRES_MS,
        sent: SentJoin::default(),
        held: HeldLeave::default(),
        voice: Arc::clone(&choices.voice),
        topic: Arc::clone(&choices.topic),
    };
    let keep_alive = membership.keep_alive(photon_core::runtime::call_clock());
    let participants = SyncParticipants {
        source: members,
        own: ParticipantId {
            user_id,
            device_id,
        },
    };
    if synthetic_requested() {
        // First in the process wins; this runs before the room opens its output.
        if !photon_media::audio_playback::install_null_shared_sink() {
            tracing::debug!("the shared audio output was already chosen by an earlier call");
        }
    }
    // The self-view slots are filled by the encode workers, which hand each picture over
    // once converted rather than copying it on the way in.
    let camera_preview = FrameSlot::default();
    let screen_preview = FrameSlot::default();
    let quality = Arc::clone(&choices.quality);
    let clips = Arc::clone(&choices.clips);
    let pipeline = match MediaPipeline::start_following(
        Arc::new(NativeCallEncoders),
        Some(camera_preview.clone()),
        Some(screen_preview.clone()),
        choices,
    ) {
        Ok(pipeline) => Arc::new(pipeline),
        Err(error) => {
            tracing::error!(%error, "cannot start the call's media pipeline");
            return None;
        }
    };
    let audio_sink: AudioFrameSink = pipeline.audio_sink();
    let video_sink = pipeline.video_sink();
    let screen_sink = pipeline.screen_sink();
    let screen_audio_sink: AudioFrameSink = pipeline.screen_audio_sink();
    let screen_backends = screen::backends(&id, quality, &builder.source_chooser);
    let mut controls = CallControls::new(
        Traced::new(CallAudio::from_env(), id.clone()),
        Traced::new(CallCamera::from_env(), id.clone()),
        audio_sink,
        video_sink,
    )
    .with_devices(start.microphone, start.camera)
    .with_screen_sinks(screen_sink, screen_audio_sink)
    .with_screen_backends(screen_backends)
    .with_media_tap(pipeline);
    if let Some(provider) = builder.streams {
        let spawn: SpawnPump = Arc::new(|pump| {
            tokio::spawn(pump);
        });
        // The fallback for a call that refuses H.264 decodes in the sandbox and re-encodes with
        // the screen encoder. Its children are its own, so a stream from outside the call
        // cannot disturb the people in it.
        let decoders: Arc<dyn VideoDecoderFactory> = Arc::new(Traced::new(
            SandboxedDecoders::for_this_system(),
            id,
        ));
        controls = controls.with_stream_shares(
            StreamShares::new(provider, spawn)
                .with_transcoder(decoders)
                .with_self_view(screen_preview.clone()),
        );
    }
    Some(CallParts {
        session: CallSession::new(
            media,
            grants,
            membership,
            CallSessionConfig {
                grant_request,
                publish: publish(start.camera_on, start.microphone_on),
                reconnect: ReconnectPolicy::default(),
            },
        )
        .with_local_preview(TrackKind::Camera, camera_preview)
        .with_local_preview(TrackKind::Screen, screen_preview)
        .with_clips(clips)
        .with_volumes(start.volumes),
        controls,
        participants,
        keys,
        keep_alive,
    })
}
