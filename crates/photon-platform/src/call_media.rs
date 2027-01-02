//! The seam between call logic (`MatrixRTC`, keys, participants) and the media transport.

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use photon_types::dmabuf::DmaBufLease;
pub use photon_types::LinkQuality;
use photon_types::{PlaintextMedia, VideoPicture};

use crate::codec::{CodecImpl, VideoCodec};
use crate::decoder_stats::DecoderStats;
use crate::share_audio::AudioScope;
use crate::{BoxError, BoxFuture, MaybeSend, MaybeSync};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CallMediaCaps {
    /// Frames are end-to-end encrypted with keys from the key ring.
    pub frame_e2ee: bool,
    pub screen_share: bool,
}

/// Where and how to join an SFU. The token is a credential: `Debug` hides it, and `url` must
/// not carry one.
#[derive(Clone, PartialEq, Eq)]
pub struct SfuGrant {
    pub url: String,
    pub token: String,
}

impl fmt::Debug for SfuGrant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SfuGrant")
            .field("url", &self.url)
            .field("token", &"<redacted>")
            .finish()
    }
}

/// User id and device id. Neither is secret.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ParticipantId {
    pub user_id: String,
    pub device_id: String,
}

/// Where a call member publishes their media, as their membership announces it. A homeserver
/// runs its own media server, so members of different homeservers name different ones.
///
/// Everything here is text another person wrote: check it before connecting anywhere.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SfuAddress {
    /// The service that trades a Matrix `OpenID` token for the SFU's (`livekit_service_url`).
    pub service_url: Option<String>,
    /// The SFU itself (`url`), whose token our own homeserver asks for (MSC4195).
    pub url: Option<String>,
    /// The homeserver that runs the SFU.
    pub server_name: String,
}

/// Another homeserver's SFU the call is not on, and who is not seen or heard for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingSfu {
    /// The homeserver that runs it.
    pub server_name: String,
    pub reason: MissingSfuReason,
    /// Who publishes there, sorted.
    pub participants: Vec<ParticipantId>,
}

/// Why the call is not on an SFU.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MissingSfuReason {
    /// It does not answer, or refuses us. It is tried again until it does.
    Unreachable,
    /// Its address is not a secure one, so it is never dialled.
    Insecure,
    /// The call is on as many others as it joins at once.
    TooMany,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrackKind {
    Camera,
    Screen,
    Microphone,
    ScreenAudio,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TrackId(pub String);

/// A frame-encryption key. `Debug` hides the bytes and the bytes are wiped when the key drops.
#[derive(Clone, PartialEq, Eq)]
pub struct FrameKey(Vec<u8>);

impl Drop for FrameKey {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.0);
    }
}

impl FrameKey {
    #[must_use]
    pub const fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub fn expose(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for FrameKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FrameKey(<{} bytes>)", self.0.len())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("the SFU rejected the grant")]
    Unauthorized,
    #[error("could not reach the SFU at {url}")]
    Unreachable {
        url: String,
        #[source]
        source: BoxError,
    },
    /// The SFU works, but nobody who may open the call's room there has joined it yet.
    #[error("the call has no room on the SFU at {url} yet")]
    NoRoom { url: String },
    #[error("timed out connecting to the SFU at {url}")]
    TimedOut { url: String },
    #[error("the SFU signalling failed")]
    Signalling {
        #[source]
        source: BoxError,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error("the session is closed")]
    Closed,
    #[error("no track {track_id:?} in this session")]
    TrackNotFound { track_id: TrackId },
    #[error("no participant {participant:?} in this session")]
    ParticipantNotFound { participant: ParticipantId },
    #[error("this transport cannot carry {track:?}")]
    Unsupported { track: TrackKind },
    #[error("the transport rejected frame key {index}")]
    KeyRejected { index: u8 },
    /// The caller dictated a video codec the SFU does not let this client publish.
    #[error("the call does not allow publishing {codec:?}")]
    CodecNotAllowed { codec: crate::codec::VideoCodec },
    #[error("the transport failed")]
    Transport {
        #[source]
        source: BoxError,
    },
}

/// Which outbound video track the counters describe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoTrackSource {
    Camera,
    Screen,
}

/// Where outbound audio comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioTrackSource {
    Microphone,
    ScreenAudio,
}

/// Counters per outbound video track (contracts/call-diagnostics.md, field for field).
#[derive(Debug, Clone, PartialEq)]
pub struct OutboundVideoStats {
    pub track: VideoTrackSource,
    pub frames_captured: u64,
    pub frames_encoded: u64,
    pub frames_dropped_pacer: u64,
    pub keyframes_encoded: u64,
    pub keyframe_requests_received: u64,
    /// Requests that produced a keyframe within one second.
    pub keyframe_requests_answered: u64,
    pub bitrate_target_kbps: u32,
    pub bitrate_actual_kbps: u32,
    pub encrypt_failures: u64,
    pub write_failures: u64,
    pub encoder_kind: CodecImpl,
    pub fps_sent: f32,
    /// Pictures per second the capture handed over, over the same window. Below `fps_sent`
    /// when a still source's last picture is being repeated.
    pub fps_captured: f32,
    /// `None` until the SFU has sent a receiver report.
    pub packet_loss_pct: Option<f32>,
    /// `None` until the SFU has sent a receiver report.
    pub rtt_ms: Option<f32>,
}

/// Counters per outbound audio track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundAudioStats {
    pub frames_captured: u64,
    pub frames_encoded: u64,
    pub encrypt_failures: u64,
    pub write_failures: u64,
    pub source: AudioTrackSource,
    /// Set for screen audio only.
    pub audio_scope: Option<AudioScope>,
    /// Capture buffer was full and samples were lost.
    pub capture_overruns: u64,
}

/// How one of our own tracks reaches the SFU, by the reports the SFU sends back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutboundLink {
    pub kind: TrackKind,
    /// Media bytes sent since the track began.
    pub bytes_sent: u64,
    pub jitter_ms: Option<f32>,
    pub packet_loss_pct: Option<f32>,
    pub rtt_ms: Option<f32>,
}

/// Counters per inbound track. The three frame counts let a reader see which stage lost a
/// frame; missing and wrong keys are separate faults.
#[derive(Debug, Clone, PartialEq)]
pub struct InboundTrackStats {
    pub participant: ParticipantId,
    /// `None` when the transport does not know yet what the track carries.
    pub kind: Option<TrackKind>,
    /// Media bytes that arrived since the track began. `None` when nobody counts them.
    pub bytes_received: Option<u64>,
    pub frames_received: u64,
    pub frames_decrypted: u64,
    pub frames_decoded: u64,
    pub decrypt_failures_no_key: u64,
    pub decrypt_failures_bad_key: u64,
    pub keyframe_requests_sent: u64,
    /// Video only.
    pub fps_shown: Option<f32>,
    pub jitter_ms: Option<f32>,
    pub packet_loss_pct: Option<f32>,
    /// The round trip to the SFU that sends the track.
    pub rtt_ms: Option<f32>,
    /// Audio only: holes in the sound that was played. Pauses of the sender are not counted
    /// by a desktop call.
    pub playout_underruns: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CallState {
    #[default]
    Connecting,
    Connected,
    Reconnecting,
    Ended,
}

/// Counters per call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CallStats {
    pub state: CallState,
    pub participants: u32,
    pub own_key_index: u8,
    pub key_rotations: u64,
    pub keys_sent: u64,
    pub keys_received: u64,
    pub reconnects: u64,
    /// Remote cameras the SFU was asked not to send now, because nobody can see them.
    pub cameras_paused: u32,
    /// For how long the SFU has not been heard.
    pub silence: SfuSilence,
    /// How taking the connection up again goes.
    pub resuming: Resuming,
}

/// How [`MediaSession::resume`] goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Resuming {
    pub state: ResumeState,
    /// How many times it worked since the session began.
    pub done: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResumeState {
    /// The transport cannot resume: a lost connection is replaced by a new session.
    #[default]
    Unsupported,
    /// Nothing is under way. The last try, if there was one, worked or did not reach the SFU.
    Ready,
    Running,
    /// The SFU does not know this session any more, or it cannot be taken up as it was. Only a
    /// new session helps.
    Refused,
}

/// For how long nothing has come from the SFU that should have. Zero on a transport that does
/// not measure it, such as a browser's, which reports a dead connection as [`CallState::Ended`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SfuSilence {
    /// On the connections that carry sound and pictures, on which something comes every few
    /// seconds even when nobody speaks.
    pub media: Duration,
    /// To questions asked on the signalling connection.
    pub signalling: Duration,
}

/// Everything one structured diagnostics line reports for a call.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TransportStats {
    pub outbound_video: Vec<OutboundVideoStats>,
    pub outbound_audio: Vec<OutboundAudioStats>,
    /// Empty when the transport does not report it.
    pub outbound_links: Vec<OutboundLink>,
    pub inbound: Vec<InboundTrackStats>,
    pub call: CallStats,
    /// The confined decoders, one entry for each kind of media; empty where there are none.
    pub decoders: Vec<DecoderStats>,
}

/// A decoded frame waiting in a [`FrameSlot`].
#[derive(Debug)]
pub enum SlotFrame {
    /// Pixels in memory.
    Picture(VideoPicture),
    /// A picture still on the GPU, lent by its decoder. Dropping it hands the surface back.
    Gpu(DmaBufLease),
}

impl SlotFrame {
    /// The pixels, or `None` for a GPU frame, whose lease is then handed back.
    #[must_use]
    pub fn into_picture(self) -> Option<VideoPicture> {
        match self {
            Self::Picture(picture) => Some(picture),
            Self::Gpu(_) => None,
        }
    }
}

/// The newest decoded frame of one video track.
///
/// The decoder overwrites the slot, so a reader that falls behind loses the stale frames
/// instead of queueing them, and neither side waits on the other for longer than a swap.
/// Clones share the slot.
///
/// The reader also says whether anyone is looking at the pictures ([`FrameSlot::set_watched`]),
/// so a decoder whose only job is this slot can rest while nobody is. A new slot is watched.
/// It says too whether it can take GPU frames ([`FrameSlot::refuse_gpu_frames`]), so the
/// decoder sends pixels instead once the reader has refused one.
#[derive(Debug, Clone, Default)]
pub struct FrameSlot(Arc<SlotInner>);

/// How a slot's frames reached the reader.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameCounts {
    /// GPU frames the reader imported without a copy.
    pub imported_gpu: u64,
    /// Pictures the reader copied from CPU memory.
    pub cpu_copied: u64,
}

#[derive(Debug)]
struct SlotInner {
    frame: Mutex<Option<SlotFrame>>,
    /// Cleared while the pictures cannot be seen: no tile shows them, or the window is hidden.
    watched: AtomicBool,
    /// Set for a camera: its pictures share the UI's frames with the other cameras'.
    shares_frames: AtomicBool,
    /// Cleared, for good, once the reader refuses a GPU frame.
    takes_gpu: AtomicBool,
    imported_gpu: AtomicU64,
    cpu_copied: AtomicU64,
}

impl Default for SlotInner {
    fn default() -> Self {
        Self {
            frame: Mutex::new(None),
            watched: AtomicBool::new(true),
            shares_frames: AtomicBool::new(false),
            takes_gpu: AtomicBool::new(true),
            imported_gpu: AtomicU64::new(0),
            cpu_copied: AtomicU64::new(0),
        }
    }
}

impl FrameSlot {
    /// Replace whatever frame is waiting.
    pub fn put(&self, frame: impl Into<VideoPicture>) {
        self.replace(SlotFrame::Picture(frame.into()));
    }

    /// Replace whatever frame is waiting with one still on the GPU.
    pub fn put_gpu(&self, lease: DmaBufLease) {
        self.replace(SlotFrame::Gpu(lease));
    }

    fn replace(&self, frame: SlotFrame) {
        let stale = self
            .0
            .frame
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(frame);
        // Dropped outside the lock: a stale lease goes back to its decoder from here.
        drop(stale);
        // The UI draws only when something changed; a new picture is a change.
        if self.shares_frames() {
            crate::ui_wake::request_soon();
        } else {
            crate::ui_wake::request_picture();
        }
    }

    /// Whether both handles are the same slot.
    #[must_use]
    pub fn is_same_slot(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Take the waiting frame, if a new one arrived since the last take.
    #[must_use]
    pub fn take(&self) -> Option<SlotFrame> {
        self.0
            .frame
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Take the waiting frame as pixels, for a reader that cannot import GPU frames. A GPU
    /// frame waiting is taken and dropped, so its surface goes back to the decoder.
    #[must_use]
    pub fn take_picture(&self) -> Option<VideoPicture> {
        self.take().and_then(SlotFrame::into_picture)
    }

    /// Say that another picture always follows soon, as a camera's does, so one need not have
    /// a frame of the UI to itself: see [`request_soon`](crate::ui_wake::request_soon). Not
    /// for a shared screen, which may send one picture and then nothing.
    pub fn share_frames(&self) {
        self.0.shares_frames.store(true, Ordering::Relaxed);
    }

    /// Whether [`Self::share_frames`] was called.
    #[must_use]
    pub fn shares_frames(&self) -> bool {
        self.0.shares_frames.load(Ordering::Relaxed)
    }

    /// Say whether the pictures can be seen now.
    pub fn set_watched(&self, watched: bool) {
        self.0.watched.store(watched, Ordering::Relaxed);
    }

    /// Whether the pictures can be seen now, as the reader last said.
    #[must_use]
    pub fn is_watched(&self) -> bool {
        self.0.watched.load(Ordering::Relaxed)
    }

    /// The reader cannot import GPU frames for this track: send pixels from now on.
    pub fn refuse_gpu_frames(&self) {
        self.0.takes_gpu.store(false, Ordering::Relaxed);
    }

    /// Whether a decoder may put GPU frames here.
    #[must_use]
    pub fn takes_gpu_frames(&self) -> bool {
        self.0.takes_gpu.load(Ordering::Relaxed)
    }

    pub fn count_gpu_import(&self) {
        self.0.imported_gpu.fetch_add(1, Ordering::Relaxed);
    }

    pub fn count_cpu_copy(&self) {
        self.0.cpu_copied.fetch_add(1, Ordering::Relaxed);
    }

    #[must_use]
    pub fn frame_counts(&self) -> FrameCounts {
        FrameCounts {
            imported_gpu: self.0.imported_gpu.load(Ordering::Relaxed),
            cpu_copied: self.0.cpu_copied.load(Ordering::Relaxed),
        }
    }
}

/// How much of a remote camera this client needs, from how its tile stands on screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CameraView {
    /// As the sender sends it.
    #[default]
    Full,
    /// No larger than this many pixels, where the sender offers a smaller version.
    Within { width: u32, height: u32 },
    /// Nobody can see it: nothing need be received.
    Hidden,
}

/// Why a participant's media cannot be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnsupportedReason {
    /// They send a codec this client cannot decode. `codec` is the name they announced.
    Codec { codec: String },
    /// They use an encryption setting this client does not implement. `setting` names it.
    Encryption { setting: String },
}

/// One participant's track that arrived in a form this client cannot show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsupportedMedia {
    pub participant: ParticipantId,
    pub track: TrackKind,
    pub reason: UnsupportedReason,
}

/// One participant's track of which nothing is received for a while, because it kept crashing
/// the decoder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PausedMedia {
    pub participant: ParticipantId,
    pub track: TrackKind,
    /// Whether it is tried again, by itself or by [`MediaSession::retry_paused`].
    pub can_retry: bool,
}

/// Why one encoded frame did not reach the transport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum WriteError {
    /// The transport's write queue is full; the frame is lost, the caller may carry on.
    #[error("the transport's write queue is full")]
    Full,
    #[error("the session is closed")]
    Closed,
    #[error("this transport cannot write {track:?}")]
    Unsupported { track: TrackKind },
}

/// One of the sizes the camera is sent in at the same time. The SFU hands each receiver the
/// one that suits its tile, so nobody in a call of many takes in full pictures to draw them
/// small.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum SentSize {
    /// The size the quality picked allows.
    #[default]
    Full,
    /// Half as wide and half as high.
    Half,
    /// A quarter as wide and a quarter as high.
    Quarter,
}

impl SentSize {
    /// Every size, from the largest.
    pub const ALL: [Self; 3] = [Self::Full, Self::Half, Self::Quarter];
    /// The sizes sent beside the full one, from the largest.
    pub const SMALLER: [Self; 2] = [Self::Half, Self::Quarter];

    /// How long a side of this size is when the full one is `full`.
    #[must_use]
    pub const fn side(self, full: u32) -> u32 {
        match self {
            Self::Full => full,
            Self::Half => full / 2,
            Self::Quarter => full / 4,
        }
    }

    /// The bitrate a picture of this size gets when the full one gets `full_kbps`. A small
    /// picture needs more for each of its pixels, so this falls more slowly than their number.
    #[must_use]
    pub const fn bitrate_kbps(self, full_kbps: u32) -> u32 {
        match self {
            Self::Full => full_kbps,
            Self::Half => full_kbps / 3,
            Self::Quarter => full_kbps / 9,
        }
    }
}

/// Where encoded frames of our published tracks go. Cheap to call from any thread and never
/// blocks: a capture thread must not wait on the network.
pub trait MediaWriter: MaybeSend + MaybeSync {
    /// Send one encoded frame of the published `track`. Video is written in the codec the
    /// track was published with.
    ///
    /// # Errors
    ///
    /// [`WriteError::Full`] when the transport is behind, [`WriteError::Closed`] once the
    /// session is gone.
    fn write(&self, track: TrackKind, media: PlaintextMedia) -> Result<(), WriteError>;

    /// Whether a receiver asked for a keyframe of `track` since the last call, clearing the
    /// ask. Requests that arrive close together coalesce into one `true`.
    ///
    /// Transports that never hear a request keep the default, which is always `false`.
    fn take_keyframe_request(&self, _track: TrackKind) -> bool {
        false
    }

    /// Whether somebody receives `track` in `size`, or may. What nobody receives need not be
    /// encoded. The smaller sizes are wanted only of a track published in them.
    ///
    /// Transports that send one size keep the default.
    fn wants(&self, _track: TrackKind, size: SentSize) -> bool {
        size == SentSize::Full
    }

    /// Send one encoded frame of the published `track` in one of its smaller sizes.
    ///
    /// # Errors
    ///
    /// As [`Self::write`], which sends the full size, and [`WriteError::Unsupported`] from a
    /// transport that sends one size.
    fn write_smaller(
        &self,
        track: TrackKind,
        _size: SentSize,
        _media: PlaintextMedia,
    ) -> Result<(), WriteError> {
        Err(WriteError::Unsupported { track })
    }

    /// As [`Self::take_keyframe_request`], for one of the smaller sizes of `track`.
    fn take_smaller_keyframe_request(&self, _track: TrackKind, _size: SentSize) -> bool {
        false
    }

    /// Whether a video frame written to `track` now would be sent. Publishing returns once
    /// the track is offered; until the far end answers there is nowhere to send it, and a
    /// frame written in between is accepted by [`Self::write`] and lost. A source that
    /// cannot make a keyframe on demand (OBS) asks, and holds its frames until this is
    /// `true`. Never blocks for longer than a lock.
    ///
    /// Transports that can send as soon as they publish keep the default.
    fn video_ready(&self, _track: TrackKind) -> bool {
        true
    }

    /// Whether the user paused `track`: no new picture may go out on it. The last one may be
    /// sent again. Never blocks.
    fn paused(&self, _track: TrackKind) -> bool {
        false
    }

    /// Tell the transport the size `track`'s encoder now produces, so what it announces to
    /// the far end matches what it sends. Called from the encoder's thread before frames of
    /// that size are written, repeatedly and with the same value: implementations must
    /// treat a repeat as free and a change as a resize. Never blocks.
    ///
    /// Transports with nothing to announce keep the default, which does nothing.
    fn announce_video_size(&self, _track: TrackKind, _width: u32, _height: u32) {}

    /// The next frame of `track`, an audio track, comes after `frames` 20 ms frames of silence
    /// that were not written. Its time in the stream must count them, or the far end hears the
    /// pause cut out and its clock for the track falls behind. Never blocks.
    ///
    /// Transports without a clock of their own keep the default, which does nothing.
    fn left_out(&self, _track: TrackKind, _frames: u32) {}

    /// What the connection carries of everything this session sends, in kbit/s, as the transport
    /// estimates it now. Whoever encodes video keeps below it, as what is sent beyond it makes
    /// voice wait. `None` while nothing is known.
    ///
    /// Transports that do not estimate it keep the default.
    fn upload_kbps(&self) -> Option<u32> {
        None
    }

    /// The video that would be sent if the connection carried it, in kbit/s and of every track
    /// together. The transport looks for that much room, and no more. Said again with every
    /// picture: it is forgotten soon after the last one. Never blocks.
    ///
    /// Transports that do not estimate the connection keep the default, which does nothing.
    fn wish_upload(&self, _video_kbps: u32) {}

    /// The codec `track` was published with, which every frame written to it must be in.
    /// The encoder asks before it starts, so it can only produce what the far end expects.
    ///
    /// Transports that publish only VP8 keep the default.
    fn video_codec(&self, _track: TrackKind) -> VideoCodec {
        VideoCodec::Vp8
    }
}

/// Keyframe asks from receivers (RTCP PLI/FIR), one latch per published video track and size.
///
/// The transport thread sets a latch; the capture thread that encodes the track takes it.
/// Neither waits on the other, so a burst of asks costs one atomic store each.
#[derive(Debug, Default)]
pub struct KeyframeRequests {
    camera: AtomicBool,
    camera_half: AtomicBool,
    camera_quarter: AtomicBool,
    screen: AtomicBool,
}

impl KeyframeRequests {
    const fn latch(&self, track: TrackKind, size: SentSize) -> Option<&AtomicBool> {
        match (track, size) {
            (TrackKind::Camera, SentSize::Full) => Some(&self.camera),
            (TrackKind::Camera, SentSize::Half) => Some(&self.camera_half),
            (TrackKind::Camera, SentSize::Quarter) => Some(&self.camera_quarter),
            (TrackKind::Screen, SentSize::Full) => Some(&self.screen),
            (TrackKind::Screen, SentSize::Half | SentSize::Quarter)
            | (TrackKind::Microphone | TrackKind::ScreenAudio, _) => None,
        }
    }

    /// Record that a receiver wants a keyframe of `track`. Returns `false`, recording
    /// nothing, for an audio track: it has no keyframes.
    pub fn request(&self, track: TrackKind) -> bool {
        self.request_size(track, SentSize::Full)
    }

    /// As [`Self::request`], for one size of `track`. `false` also for a size it is never
    /// sent in.
    pub fn request_size(&self, track: TrackKind, size: SentSize) -> bool {
        self.latch(track, size).is_some_and(|latch| {
            latch.store(true, Ordering::Release);
            true
        })
    }

    /// Whether a request is waiting for `track`; clears it.
    pub fn take(&self, track: TrackKind) -> bool {
        self.take_size(track, SentSize::Full)
    }

    /// As [`Self::take`], for one size of `track`.
    pub fn take_size(&self, track: TrackKind, size: SentSize) -> bool {
        self.latch(track, size)
            .is_some_and(|latch| latch.swap(false, Ordering::AcqRel))
    }
}

/// How a video track is published, when the caller rather than the transport decides.
///
/// The default leaves both to the transport, which is what every captured source wants: it
/// encodes, so the transport picks what it can encode. A source that arrives already encoded
/// (OBS over WHIP) cannot be re-encoded for free, so it names its codec and coded size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PublishSpec {
    pub codec: Option<crate::codec::VideoCodec>,
    pub size: Option<(u32, u32)>,
}

impl PublishSpec {
    /// Whether the transport is left to choose everything.
    #[must_use]
    pub const fn is_transport_choice(&self) -> bool {
        self.codec.is_none() && self.size.is_none()
    }
}

/// Takes in what [`MediaSession::hear_words`] hears.
pub type WordsHeard = Arc<dyn Fn(Vec<u8>) + Send + Sync>;

/// A joined call's media transport.
pub trait MediaSession: MaybeSend + MaybeSync {
    /// Start sending `track`.
    ///
    /// # Errors
    ///
    /// [`SessionError::Unsupported`] when the transport cannot carry it.
    fn publish(&self, track: TrackKind) -> BoxFuture<'_, Result<TrackId, SessionError>>;

    /// Start sending `track` with the codec and size `spec` dictates.
    ///
    /// Transports that cannot honour a dictated codec keep the default, which publishes as
    /// [`Self::publish`] does when nothing is dictated and refuses otherwise: announcing a
    /// codec the frames are not in would leave every receiver with undecodable video.
    ///
    /// # Errors
    ///
    /// [`SessionError::CodecNotAllowed`] when the codec cannot be published here, and the
    /// errors of [`Self::publish`].
    fn publish_with(
        &self,
        track: TrackKind,
        spec: PublishSpec,
    ) -> BoxFuture<'_, Result<TrackId, SessionError>> {
        match spec.codec {
            Some(codec) => Box::pin(async move { Err(SessionError::CodecNotAllowed { codec }) }),
            None => self.publish(track),
        }
    }

    /// Stop sending a published track.
    ///
    /// # Errors
    ///
    /// [`SessionError::TrackNotFound`] when `track_id` is not published.
    fn unpublish(&self, track_id: TrackId) -> BoxFuture<'_, Result<(), SessionError>>;

    /// Start receiving `track` from `participant`.
    ///
    /// # Errors
    ///
    /// [`SessionError::ParticipantNotFound`] when they are not in the session.
    fn subscribe(
        &self,
        participant: ParticipantId,
        track: TrackKind,
    ) -> BoxFuture<'_, Result<TrackId, SessionError>>;

    /// Install the frame key `participant` uses at `index`, from the key ring.
    ///
    /// # Errors
    ///
    /// [`SessionError::KeyRejected`] when the transport refuses the key.
    fn set_frame_key(
        &self,
        participant: ParticipantId,
        index: u8,
        key: FrameKey,
    ) -> Result<(), SessionError>;

    /// Drop every frame key of `participant`, who is not in the call any more: nothing sent
    /// under them is heard or shown from then on.
    fn forget_frame_keys(&self, participant: &ParticipantId);

    /// A snapshot of the counters.
    fn stats(&self) -> TransportStats;

    /// Where the decoded frames of the video track `track_id` arrive; `None` when the
    /// transport shows no frames for it.
    fn frame_slot(&self, _track_id: &TrackId) -> Option<FrameSlot> {
        None
    }

    /// Tracks that arrived in a form this client cannot show, since the last call. Each is
    /// returned once.
    fn take_unsupported_media(&self) -> Vec<UnsupportedMedia> {
        Vec::new()
    }

    /// The tracks that are paused now, in a set order.
    fn paused_media(&self) -> Vec<PausedMedia> {
        Vec::new()
    }

    /// Receive a paused track again now, rather than when its wait is over. Nothing happens to
    /// one that is not paused or that cannot be retried.
    fn retry_paused(&self, _participant: &ParticipantId, _track: TrackKind) {}

    /// Where encoded frames of published tracks are written. The same writer is returned for
    /// the life of the session; `None` when the transport takes no frames from this client.
    fn media_writer(&self) -> Option<Arc<dyn MediaWriter>> {
        None
    }

    /// The devices the SFU says are speaking now, this one included, in no set order. Empty
    /// when the transport does not report speakers.
    fn active_speakers(&self) -> Vec<ParticipantId> {
        Vec::new()
    }

    /// The other devices' tracks that arrive and cannot be decrypted now, in no set order. A
    /// key that is only a moment late, as every join has, is not reported. Empty when the
    /// transport cannot tell.
    fn locked_media(&self) -> Vec<(ParticipantId, TrackKind)> {
        Vec::new()
    }

    /// The devices whose connection the SFU rates as poor or lost, this one included, in no
    /// set order. Empty when the transport does not report it.
    fn weak_links(&self) -> Vec<(ParticipantId, LinkQuality)> {
        Vec::new()
    }

    /// The other devices publishing a screen share now, in no set order. Empty when the
    /// transport does not report shares.
    fn screen_sharers(&self) -> Vec<ParticipantId> {
        Vec::new()
    }

    /// The other devices publishing a share's audio now, with or without its picture, in no set
    /// order. Empty when the transport does not report shares.
    fn sound_sharers(&self) -> Vec<ParticipantId> {
        Vec::new()
    }

    /// The other devices sending camera video now, in no set order: a camera turned off,
    /// muted or unpublished, is left out. `None` when the transport cannot tell, so every
    /// camera track is taken as live.
    fn camera_senders(&self) -> Option<Vec<ParticipantId>>;

    /// The other devices sending microphone audio now, in no set order: a microphone muted,
    /// unpublished or never published is left out, so a device missing from the list is
    /// muted. `None` when the transport cannot tell, and then nobody is shown as muted.
    fn microphone_senders(&self) -> Option<Vec<ParticipantId>> {
        None
    }

    /// Play `user_id`'s audio, every device and track of theirs, at `gain` times its level:
    /// 0 is silent, 1 as sent. Until set, a user plays at 1.
    fn set_volume(&self, _user_id: &str, _gain: f32) {}

    /// Sends `words` to everybody else whose media comes from this server. The server can read
    /// them. `false` when they were not sent: the transport cannot, or not yet, as while nothing
    /// was published.
    fn send_words(&self, _words: &[u8]) -> bool {
        false
    }

    /// Calls `heard` with what others send with [`Self::send_words`], from now on. Nothing says
    /// who sent it. It must not block.
    fn hear_words(&self, _heard: WordsHeard) {}

    /// Whether `user_id`'s screen share is watched, and so its audio heard. Off until turned
    /// on, so a share is heard only once the user chooses to watch it. A transport may also
    /// stop receiving an unwatched share at all.
    fn set_share_audio_heard(&self, _user_id: &str, _heard: bool) {}

    /// Play `user_id`'s screen-share audio at `gain` times its level, apart from their voice:
    /// 0 is silent, 1 as sent. Until set, a share plays at 1 once heard.
    fn set_share_volume(&self, _user_id: &str, _gain: f32) {}

    /// Whether this user hears nobody, whatever the volumes say. Off until turned on. The
    /// volumes and the watched shares stay as set, and count again once it is off.
    fn set_deafened(&self, _deafened: bool) {}

    /// Send nothing new of this user's screen share, picture or sound, or go on sending it. The
    /// tracks stay up, and a share published while this is on is held back from its start. Only
    /// a transport that takes the source itself needs this: where frames are written to a
    /// [`MediaWriter`], whoever writes them holds them back.
    fn hold_share(&self, _held: bool) {}

    /// How much of each remote camera is needed, replacing any said before; a camera not named
    /// is needed in full. A transport that can asks the far end to send no more than that.
    /// Audio is never touched.
    fn set_camera_views(&self, _views: Vec<(ParticipantId, CameraView)>) {}

    /// Whether `participant` is in the SFU room now: `Some(false)` once the SFU reports them
    /// gone, `None` when the transport does not track who is present.
    fn on_sfu(&self, _participant: &ParticipantId) -> Option<bool> {
        None
    }

    /// The SFU identities each call member may join under, from their memberships, replacing
    /// any given before. A member whose client joins under a hashed identity (MSC4195) is
    /// found only through this; one joining as `user:device` needs no entry.
    fn set_participant_identities(&self, _identities: Vec<(String, ParticipantId)>) {}

    /// Where each call member publishes, from their memberships, replacing any given before. A
    /// transport on one SFU takes no notice; one that spans homeservers joins and leaves the
    /// others' by this. Someone left out is looked for on our own SFU.
    fn set_participant_sfus(&self, _sfus: Vec<(ParticipantId, SfuAddress)>) {}

    /// The members' SFUs this session should be on and is not, in a stable order. Empty for a
    /// transport on one SFU.
    fn missing_sfus(&self) -> Vec<MissingSfu> {
        Vec::new()
    }

    /// Starts to take the connection to the SFU up again, as the same participant with the same
    /// tracks, and over whatever network there is now. Returns at once; [`CallStats::resuming`]
    /// says how it goes. A try that is under way starts over. What still works of the old
    /// connection goes on until the new one takes its place.
    fn resume(&self) {}
}

impl<T: MediaSession + ?Sized> MediaSession for Box<T> {
    fn publish(&self, track: TrackKind) -> BoxFuture<'_, Result<TrackId, SessionError>> {
        (**self).publish(track)
    }

    fn publish_with(
        &self,
        track: TrackKind,
        spec: PublishSpec,
    ) -> BoxFuture<'_, Result<TrackId, SessionError>> {
        (**self).publish_with(track, spec)
    }

    fn unpublish(&self, track_id: TrackId) -> BoxFuture<'_, Result<(), SessionError>> {
        (**self).unpublish(track_id)
    }

    fn subscribe(
        &self,
        participant: ParticipantId,
        track: TrackKind,
    ) -> BoxFuture<'_, Result<TrackId, SessionError>> {
        (**self).subscribe(participant, track)
    }

    fn set_frame_key(
        &self,
        participant: ParticipantId,
        index: u8,
        key: FrameKey,
    ) -> Result<(), SessionError> {
        (**self).set_frame_key(participant, index, key)
    }

    fn forget_frame_keys(&self, participant: &ParticipantId) {
        (**self).forget_frame_keys(participant);
    }

    fn stats(&self) -> TransportStats {
        (**self).stats()
    }

    fn frame_slot(&self, track_id: &TrackId) -> Option<FrameSlot> {
        (**self).frame_slot(track_id)
    }

    fn take_unsupported_media(&self) -> Vec<UnsupportedMedia> {
        (**self).take_unsupported_media()
    }

    fn paused_media(&self) -> Vec<PausedMedia> {
        (**self).paused_media()
    }

    fn retry_paused(&self, participant: &ParticipantId, track: TrackKind) {
        (**self).retry_paused(participant, track);
    }

    fn media_writer(&self) -> Option<Arc<dyn MediaWriter>> {
        (**self).media_writer()
    }

    fn active_speakers(&self) -> Vec<ParticipantId> {
        (**self).active_speakers()
    }

    fn locked_media(&self) -> Vec<(ParticipantId, TrackKind)> {
        (**self).locked_media()
    }

    fn weak_links(&self) -> Vec<(ParticipantId, LinkQuality)> {
        (**self).weak_links()
    }

    fn screen_sharers(&self) -> Vec<ParticipantId> {
        (**self).screen_sharers()
    }

    fn sound_sharers(&self) -> Vec<ParticipantId> {
        (**self).sound_sharers()
    }

    fn camera_senders(&self) -> Option<Vec<ParticipantId>> {
        (**self).camera_senders()
    }

    fn microphone_senders(&self) -> Option<Vec<ParticipantId>> {
        (**self).microphone_senders()
    }

    fn send_words(&self, words: &[u8]) -> bool {
        (**self).send_words(words)
    }

    fn hear_words(&self, heard: WordsHeard) {
        (**self).hear_words(heard);
    }

    fn set_volume(&self, user_id: &str, gain: f32) {
        (**self).set_volume(user_id, gain);
    }

    fn set_share_audio_heard(&self, user_id: &str, heard: bool) {
        (**self).set_share_audio_heard(user_id, heard);
    }

    fn set_share_volume(&self, user_id: &str, gain: f32) {
        (**self).set_share_volume(user_id, gain);
    }

    fn set_deafened(&self, deafened: bool) {
        (**self).set_deafened(deafened);
    }

    fn hold_share(&self, held: bool) {
        (**self).hold_share(held);
    }

    fn set_camera_views(&self, views: Vec<(ParticipantId, CameraView)>) {
        (**self).set_camera_views(views);
    }

    fn on_sfu(&self, participant: &ParticipantId) -> Option<bool> {
        (**self).on_sfu(participant)
    }

    fn set_participant_identities(&self, identities: Vec<(String, ParticipantId)>) {
        (**self).set_participant_identities(identities);
    }

    fn set_participant_sfus(&self, sfus: Vec<(ParticipantId, SfuAddress)>) {
        (**self).set_participant_sfus(sfus);
    }

    fn missing_sfus(&self) -> Vec<MissingSfu> {
        (**self).missing_sfus()
    }

    fn resume(&self) {
        (**self).resume();
    }
}

pub trait CallMediaBackend: MaybeSend + MaybeSync {
    fn capabilities(&self) -> CallMediaCaps;

    /// Join the SFU described by `sfu`.
    ///
    /// # Errors
    ///
    /// [`ConnectError`]; `Unauthorized` when the SFU rejects the grant.
    fn connect(&self, sfu: SfuGrant) -> BoxFuture<'_, Result<Box<dyn MediaSession>, ConnectError>>;
}

#[cfg(test)]
mod keyframe_request_tests {
    use super::{KeyframeRequests, TrackKind};

    #[test]
    fn a_request_is_taken_once() {
        let requests = KeyframeRequests::default();
        assert!(requests.request(TrackKind::Camera));
        assert!(requests.take(TrackKind::Camera), "the ask is waiting");
        assert!(!requests.take(TrackKind::Camera), "taking cleared it");
    }

    #[test]
    fn requests_that_pile_up_coalesce_into_one() {
        let requests = KeyframeRequests::default();
        requests.request(TrackKind::Screen);
        requests.request(TrackKind::Screen);
        assert!(requests.take(TrackKind::Screen));
        assert!(!requests.take(TrackKind::Screen));
    }

    #[test]
    fn tracks_do_not_share_a_latch() {
        let requests = KeyframeRequests::default();
        requests.request(TrackKind::Camera);
        assert!(!requests.take(TrackKind::Screen));
        assert!(requests.take(TrackKind::Camera));
    }

    #[test]
    fn audio_has_no_keyframes() {
        let requests = KeyframeRequests::default();
        assert!(!requests.request(TrackKind::Microphone));
        assert!(!requests.take(TrackKind::Microphone));
    }
}

#[cfg(test)]
mod publish_spec_tests {
    use super::{
        BoxFuture, FrameKey, MediaSession, ParticipantId, PublishSpec, SessionError, TrackId,
        TrackKind, TransportStats,
    };
    use crate::codec::VideoCodec;

    /// A transport that knows only `publish`, as every transport did before `publish_with`.
    struct PlainTransport;

    impl MediaSession for PlainTransport {
        fn publish(&self, track: TrackKind) -> BoxFuture<'_, Result<TrackId, SessionError>> {
            Box::pin(async move { Ok(TrackId(format!("{track:?}"))) })
        }
        fn unpublish(&self, _: TrackId) -> BoxFuture<'_, Result<(), SessionError>> {
            Box::pin(async { Ok(()) })
        }
        fn subscribe(
            &self,
            participant: ParticipantId,
            _: TrackKind,
        ) -> BoxFuture<'_, Result<TrackId, SessionError>> {
            Box::pin(async move { Err(SessionError::ParticipantNotFound { participant }) })
        }
        fn set_frame_key(&self, _: ParticipantId, _: u8, _: FrameKey) -> Result<(), SessionError> {
            Ok(())
        }
        fn forget_frame_keys(&self, _: &ParticipantId) {}
        fn stats(&self) -> TransportStats {
            TransportStats::default()
        }
        fn camera_senders(&self) -> Option<Vec<ParticipantId>> {
            None
        }
    }

    /// Nothing dictated: the old path, unchanged.
    #[test]
    fn a_transport_choice_publishes_as_before() {
        let published = futures_executor::block_on(
            PlainTransport.publish_with(TrackKind::Screen, PublishSpec::default()),
        );
        assert_eq!(published.ok(), Some(TrackId("Screen".to_owned())));
    }

    /// A transport that cannot honour a dictated codec must say so rather than publish in a
    /// codec of its own choosing, or receivers get frames they cannot decode.
    #[test]
    fn a_dictated_codec_is_refused_by_a_transport_that_cannot_honour_it() {
        let spec = PublishSpec {
            codec: Some(VideoCodec::H264),
            size: Some((1920, 1080)),
        };
        let published =
            futures_executor::block_on(PlainTransport.publish_with(TrackKind::Screen, spec));
        assert!(matches!(
            published,
            Err(SessionError::CodecNotAllowed {
                codec: VideoCodec::H264
            })
        ));
    }
}

#[cfg(all(test, unix))]
mod frame_slot_tests {
    #![allow(clippy::expect_used, clippy::panic)]

    use std::fs::File;
    use std::os::fd::OwnedFd;

    use photon_types::dmabuf::{
        DmaBufLayout, DmaBufLease, DmaBufPlane, LeaseKey, LeaseReturns,
    };
    use photon_types::{VideoFrame, VideoPicture};

    use super::{FrameSlot, SlotFrame};

    fn lease(returns: &LeaseReturns, surface: u32) -> DmaBufLease {
        let fd = OwnedFd::from(File::open("/dev/null").expect("open /dev/null"));
        returns
            .lend(
                LeaseKey {
                    generation: 1,
                    surface,
                },
                DmaBufLayout {
                    fourcc: 0,
                    modifier: 0,
                    width: 2,
                    height: 2,
                },
                vec![fd],
                &[DmaBufPlane {
                    object: 0,
                    offset: 0,
                    pitch: 2,
                }],
            )
            .expect("lend")
    }

    fn picture() -> VideoFrame {
        VideoFrame {
            width: 1,
            height: 1,
            data: vec![0; 4],
            timestamp_us: 0,
        }
    }

    #[test]
    fn a_gpu_frame_is_taken_as_one() {
        let returns = LeaseReturns::default();
        let slot = FrameSlot::default();
        slot.put_gpu(lease(&returns, 3));
        let Some(SlotFrame::Gpu(taken)) = slot.take() else {
            panic!("the lease should come out as a GPU frame");
        };
        assert_eq!(taken.key().surface, 3);
        assert_eq!(
            returns.returned().count(),
            0,
            "the reader holds the lease now"
        );
    }

    #[test]
    fn a_newer_frame_hands_the_waiting_lease_back() {
        let returns = LeaseReturns::default();
        let slot = FrameSlot::default();
        slot.put_gpu(lease(&returns, 3));
        slot.put(picture());
        assert_eq!(
            returns.returned().map(|k| k.surface).collect::<Vec<_>>(),
            vec![3],
            "a frame nobody will draw must not keep its surface"
        );
        assert!(matches!(slot.take_picture(), Some(VideoPicture::Rgba(_))));
    }

    #[test]
    fn a_reader_of_pictures_only_drops_a_lease_rather_than_keeping_it() {
        let returns = LeaseReturns::default();
        let slot = FrameSlot::default();
        slot.put_gpu(lease(&returns, 5));
        assert!(slot.take_picture().is_none());
        assert_eq!(returns.returned().count(), 1);
        assert!(slot.take().is_none(), "the frame was taken once");
    }

    #[test]
    fn a_new_slot_takes_gpu_frames_until_the_reader_refuses_one() {
        let (slot, reader) = (FrameSlot::default(), FrameSlot::default());
        assert!(slot.takes_gpu_frames());
        let decoder = slot.clone();
        slot.refuse_gpu_frames();
        assert!(!decoder.takes_gpu_frames(), "clones share the refusal");
        assert!(reader.takes_gpu_frames(), "another track still takes them");
    }

    #[test]
    fn the_slot_counts_frames_by_the_path_they_took() {
        let slot = FrameSlot::default();
        slot.count_gpu_import();
        slot.count_cpu_copy();
        slot.count_cpu_copy();
        assert_eq!(
            slot.frame_counts(),
            super::FrameCounts {
                imported_gpu: 1,
                cpu_copied: 2,
            }
        );
    }
}
