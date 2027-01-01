//! One Photon client in the call: the app's call, from its state machine down to its sockets,
//! with a made-up microphone and camera and nobody's account.
//!
//! What is not the app's: the homeserver. Who is in the call is known from the start, and the
//! keys of the media go from one client to the other without a network.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use photon_api::frames::{CpuPicture, FrameSink, FrameTarget, GpuFrame, GpuImport, GpuRefusal};
use photon_core::CallShared;
use photon_core::call::controls::{CallControlRequest, CallControls};
use photon_core::call::door::Door;
use photon_core::call::keys::KeyExchange;
use photon_core::call::media_pipeline::{CallChoices, MediaPipeline};
use photon_core::call::owner::fake::NoShare;
use photon_core::call::owner::{CallBuilder, CallParts, run_call};
use photon_core::call::participants::{JoinEpoch, Joined, ParticipantsPort};
use photon_core::call::session::{CallSession, CallSessionConfig, MembershipPort};
use photon_core::call::state::ReconnectPolicy;
use photon_core::network::SETTLE;
use photon_decoder::SandboxedDecoders;
use photon_matrixrtc::keys::{CallKeyRing, DEFAULT_KEY_SWITCH_DELAY_MS, KeySource, OsKeySource};
use photon_matrixrtc::membership_send::SendError;
use photon_matrixrtc::sfu_grant::GrantRequest;
use photon_matrixrtc::to_device::{ReceivedToDevice, ToDeviceError, ToDeviceMessage, ToDevicePort};
use photon_native::native_encoders::NativeCallEncoders;
use photon_network::OsNetworkWatch;
use photon_platform::call_media::{
    CallMediaBackend, CallMediaCaps, ConnectError, MediaSession, ParticipantId, SfuGrant, TrackKind,
};
use photon_platform::capture::{AudioFrameSink, CaptureHandle, VideoFrameSink};
use photon_platform::devices::{
    AudioDeviceError, AudioDevices, AudioDevicesCaps, AudioPlayback, CameraBackend, CameraCaps,
    CameraError,
};
use photon_platform::{BoxFuture, NetworkWatch as _};
use photon_types::{AudioFrame, MediaDevice, VideoPicture};
use photon_webrtc::LiveKitCallMedia;

use crate::picture::{Painter, Shown, taken_at};
use crate::sfu::Grants;
use crate::voice::{RATE, Speaker};
use crate::wire::Clock;

const ROOM: &str = "!weak-network:example.test";

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Carries the media keys between the clients.
#[derive(Debug, Clone, Default)]
pub struct Post(Arc<Mutex<HashMap<String, UnboundedSender<ReceivedToDevice>>>>);

struct Mailbox {
    post: Post,
    own: ParticipantId,
}

impl ToDevicePort for Mailbox {
    async fn send(&self, message: ToDeviceMessage) -> Result<(), ToDeviceError> {
        let received = ReceivedToDevice {
            event_type: message.event_type,
            user_id: self.own.user_id.clone(),
            device_id: self.own.device_id.clone(),
            content: message.content,
        };
        let there = lock(&self.post.0)
            .get(&message.user_id)
            .is_some_and(|feed| feed.unbounded_send(received).is_ok());
        if there {
            return Ok(());
        }
        Err(ToDeviceError {
            reason: "the other client has not started".to_owned(),
        })
    }
}

/// Who a client is.
#[derive(Debug, Clone)]
pub struct Identity {
    pub own: ParticipantId,
    pub peer: ParticipantId,
    pub speaker: Speaker,
}

impl Identity {
    pub fn new(name: &str, peer: &str, speaker: Speaker) -> Self {
        let of = |name: &str| ParticipantId {
            user_id: format!("@{name}:example.test"),
            device_id: name.to_uppercase(),
        };
        Self {
            own: of(name),
            peer: of(peer),
            speaker,
        }
    }
}

/// What a client did and saw, each with when.
#[derive(Debug, Default)]
pub struct Diary {
    /// The state of the call, whenever it changed.
    pub states: Mutex<Vec<(Duration, String)>>,
    /// Each time the way into the media server was asked for, which every try to connect begins
    /// with.
    pub asks: Mutex<Vec<Duration>>,
    /// Each time the media connection was built anew.
    pub connects: Mutex<Vec<Duration>>,
    /// The other's camera.
    pub shown: Mutex<Vec<Shown>>,
}

impl Diary {
    pub fn pictures(&self) -> Vec<Shown> {
        lock(&self.shown).clone()
    }

    pub fn states(&self) -> Vec<(Duration, String)> {
        lock(&self.states).clone()
    }

    pub fn asks(&self) -> Vec<Duration> {
        lock(&self.asks).clone()
    }

    pub fn connects(&self) -> Vec<Duration> {
        lock(&self.connects).clone()
    }
}

/// A client in the call, for as long as this is kept.
pub struct Client {
    pub diary: Arc<Diary>,
    _runtime: tokio::runtime::Runtime,
    _watch: Option<photon_platform::BoxAny>,
}

/// Starts a client in this thread's network and has it join the call.
pub fn start(identity: &Identity, clock: Clock, post: &Post) -> io::Result<Client> {
    let name: &'static str = if identity.own.device_id == "WEAK" {
        "weak"
    } else {
        "strong"
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name(name)
        .enable_all()
        .build()?;
    // Threads started from here on, by whatever library, are in this network too.
    let _inside = runtime.enter();
    let diary = Arc::new(Diary::default());
    let shared = Arc::new(CallShared::new());
    let span = tracing::info_span!("client", name);
    let handle = runtime.handle().clone();
    shared.wire(
        Arc::new(Builder {
            identity: identity.clone(),
            clock,
            post: post.clone(),
            diary: Arc::clone(&diary),
        }),
        Arc::new(move |task| {
            use tracing::Instrument as _;
            handle.spawn(task.instrument(span.clone()));
        }),
    );
    shared
        .start(ROOM)
        .map_err(|error| io::Error::other(format!("the call did not start: {error}")))?;
    let watch = follow_network(&shared);
    look(&shared, &identity.peer, clock, &diary)?;
    Ok(Client {
        diary,
        _runtime: runtime,
        _watch: watch,
    })
}

/// Tells the call when the network changed, as the app does: once it has settled.
fn follow_network(shared: &Arc<CallShared>) -> Option<photon_platform::BoxAny> {
    let (changed, mut signs) = tokio::sync::mpsc::unbounded_channel();
    let shared = Arc::clone(shared);
    tokio::spawn(async move {
        while signs.recv().await.is_some() {
            while tokio::time::timeout(SETTLE, signs.recv()).await == Ok(Some(())) {}
            shared.send(CallControlRequest::NetworkChanged);
        }
    });
    let watching = OsNetworkWatch.watch(Arc::new(move || {
        // The run is over when nobody takes it.
        let _ = changed.send(());
    }));
    watching
        .inspect_err(|error| tracing::error!(%error, "cannot watch the network"))
        .ok()
}

/// Notes what the call shows, as a window would show it.
fn look(
    shared: &Arc<CallShared>,
    peer: &ParticipantId,
    clock: Clock,
    diary: &Arc<Diary>,
) -> io::Result<()> {
    let shared = Arc::clone(shared);
    let mut eyes = Eyes {
        peer: peer.user_id.clone(),
        clock,
        diary: Arc::clone(diary),
    };
    std::thread::Builder::new()
        .name("look".to_owned())
        .spawn(move || {
            let mut last = None;
            loop {
                shared.show_frames(&mut eyes);
                let state = shared.detail().1.call.state.name();
                if last != Some(state) {
                    last = Some(state);
                    tracing::info!(user = eyes.peer, state, "the call of this user's peer");
                    lock(&eyes.diary.states).push((clock.now(), state.to_owned()));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        })?;
    Ok(())
}

struct Eyes {
    peer: String,
    clock: Clock,
    diary: Arc<Diary>,
}

impl FrameSink for Eyes {
    type Gpu = ();

    fn show_picture(&mut self, target: &FrameTarget, picture: CpuPicture) {
        if target.user.as_str() != self.peer {
            return;
        }
        let planes = picture.planes();
        let Some(luma) = planes.first() else {
            return;
        };
        lock(&self.diary.shown).push(Shown {
            at: self.clock.now(),
            taken: taken_at(luma.data, picture.width() as usize, luma.stride),
            width: picture.width(),
        });
    }

    fn show_gpu_frame(&mut self, _target: &FrameTarget, _frame: GpuFrame) -> GpuImport {
        GpuImport::Refused(GpuRefusal::NoExternalMemory)
    }

    fn clear(&mut self, _target: &FrameTarget) {}
}

struct Builder {
    identity: Identity,
    clock: Clock,
    post: Post,
    diary: Arc<Diary>,
}

impl CallBuilder for Builder {
    /// The call of `photon_native::real`, without what needs an account.
    fn run(
        &self,
        room_id: String,
        requests: UnboundedReceiver<CallControlRequest>,
        status: Arc<CallShared>,
    ) -> BoxFuture<'static, ()> {
        let Identity { own, peer, speaker } = self.identity.clone();
        let (feed, incoming) = unbounded();
        lock(&self.post.0).insert(own.user_id.clone(), feed);
        let source: Box<dyn KeySource> = Box::new(OsKeySource);
        let keys = KeyExchange {
            port: Arc::new(Mailbox {
                post: self.post.clone(),
                own: own.clone(),
            }),
            incoming,
            ring: CallKeyRing::new(
                &room_id,
                &own.user_id,
                &own.device_id,
                source,
                DEFAULT_KEY_SWITCH_DELAY_MS,
            ),
            own: own.clone(),
            clock: photon_core::runtime::call_clock(),
            hold: None,
        };
        let choices = CallChoices {
            voice: Arc::clone(status.voice()),
            camera_effects: Arc::clone(status.camera_effects()),
            quality: status.video_quality(),
            topic: Arc::clone(status.topic()),
            clips: Arc::clone(status.clips()),
        };
        let pipeline =
            match MediaPipeline::start_following(Arc::new(NativeCallEncoders), None, None, choices)
            {
                Ok(pipeline) => Arc::new(pipeline),
                Err(error) => {
                    tracing::error!(%error, "cannot start the call's media pipeline");
                    return Box::pin(std::future::ready(()));
                }
            };
        let controls = CallControls::<_, _, NoShare>::new(
            Microphone {
                speaker,
                clock: self.clock,
            },
            Camera { clock: self.clock },
            pipeline.audio_sink(),
            pipeline.video_sink(),
        )
        .with_media_tap(pipeline);
        let session = CallSession::new(
            Media {
                inner: LiveKitCallMedia::new(Arc::new(SandboxedDecoders::for_this_system())),
                clock: self.clock,
                diary: Arc::clone(&self.diary),
            },
            Grants {
                own: own.clone(),
                clock: self.clock,
                diary: Arc::clone(&self.diary),
            },
            Membership,
            CallSessionConfig {
                grant_request: GrantRequest {
                    room_id: room_id.clone(),
                    device_id: own.device_id,
                },
                publish: vec![TrackKind::Camera, TrackKind::Microphone],
                reconnect: ReconnectPolicy::default(),
            },
        );
        let parts = CallParts {
            session,
            controls,
            participants: Others(vec![Joined {
                participant: peer,
                epoch: JoinEpoch::default(),
                topic: None,
                door: Door::between(None, "", ""),
                identities: Vec::new(),
                music: false,
                sfu: None,
            }]),
            keys,
            keep_alive: Box::pin(std::future::pending()),
        };
        Box::pin(run_call(parts, room_id, requests, status))
    }
}

/// The app's media, noting when it connects.
struct Media {
    inner: LiveKitCallMedia,
    clock: Clock,
    diary: Arc<Diary>,
}

impl CallMediaBackend for Media {
    fn capabilities(&self) -> CallMediaCaps {
        self.inner.capabilities()
    }

    fn connect(&self, sfu: SfuGrant) -> BoxFuture<'_, Result<Box<dyn MediaSession>, ConnectError>> {
        let connecting = self.inner.connect(sfu);
        Box::pin(async move {
            let session = connecting.await?;
            lock(&self.diary.connects).push(self.clock.now());
            Ok(session)
        })
    }
}

/// A membership no homeserver is told of.
struct Membership;

impl MembershipPort for Membership {
    async fn send_join(&self) -> Result<(), SendError> {
        Ok(())
    }

    async fn send_leave(&self) -> Result<(), SendError> {
        Ok(())
    }
}

/// The others, who are in the call from the start to the end.
struct Others(Vec<Joined>);

impl ParticipantsPort for Others {
    fn changed<'a>(&'a self, known: &'a [Joined]) -> BoxFuture<'a, Vec<Joined>> {
        Box::pin(async move {
            if known == self.0 {
                return std::future::pending().await;
            }
            self.0.clone()
        })
    }
}

/// Runs `each` every `period` on a thread of its own until the capture is stopped. Each run is
/// told when it was due.
fn every(
    name: &str,
    clock: Clock,
    period: Duration,
    mut each: impl FnMut(Duration) + Send + 'static,
) -> io::Result<CaptureHandle> {
    let stopped = Arc::new(AtomicBool::new(false));
    let stop = Arc::clone(&stopped);
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            let mut due = clock.now();
            while !stopped.load(Ordering::Relaxed) {
                each(due);
                due += period;
                clock.sleep_until(due);
            }
        })?;
    Ok(CaptureHandle::new(move || {
        stop.store(true, Ordering::Relaxed);
        Ok(())
    }))
}

struct Microphone {
    speaker: Speaker,
    clock: Clock,
}

impl AudioDevices for Microphone {
    fn capabilities(&self) -> AudioDevicesCaps {
        AudioDevicesCaps {
            input: true,
            output: false,
            select_output: false,
        }
    }

    fn list_inputs(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, AudioDeviceError>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }

    fn list_outputs(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, AudioDeviceError>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }

    fn start_capture(
        &self,
        _device_id: Option<String>,
        sink: AudioFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, AudioDeviceError>> {
        const FRAME: Duration = Duration::from_millis(20);
        let speaker = self.speaker;
        let capture = every("microphone", self.clock, FRAME, move |due| {
            // A frame is handed over when its last sample was taken.
            let first = due.saturating_sub(FRAME).as_secs_f64();
            sink(AudioFrame {
                sample_rate: RATE,
                channels: 1,
                data: (0..RATE / 50)
                    .map(|n| speaker.sample(first + f64::from(n) / f64::from(RATE)))
                    .collect(),
                timestamp_us: due.as_micros() as u64,
            });
        });
        Box::pin(std::future::ready(capture.map_err(|error| {
            AudioDeviceError::Backend {
                source: error.into(),
            }
        })))
    }

    fn start_playback(
        &self,
        _device_id: Option<String>,
    ) -> BoxFuture<'_, Result<AudioPlayback, AudioDeviceError>> {
        Box::pin(std::future::ready(Err(AudioDeviceError::Unsupported {
            direction: "output",
        })))
    }
}

struct Camera {
    clock: Clock,
}

impl CameraBackend for Camera {
    fn capabilities(&self) -> CameraCaps {
        CameraCaps { available: true }
    }

    fn list(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, CameraError>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }

    fn start(
        &self,
        _device_id: Option<String>,
        sink: VideoFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, CameraError>> {
        let painter = Painter::new();
        let period = Duration::from_secs(1) / 30;
        let capture = every("camera", self.clock, period, move |due| {
            if let Some(picture) = painter.picture(due) {
                sink(VideoPicture::I420(picture));
            }
        });
        Box::pin(std::future::ready(capture.map_err(|error| {
            CameraError::Backend {
                source: error.into(),
            }
        })))
    }
}
