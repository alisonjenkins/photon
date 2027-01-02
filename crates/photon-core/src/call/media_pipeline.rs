//! Turns what the capture sinks deliver into what the transport sends, written to the
//! session's [`MediaWriter`].
//!
//! The microphone is Opus. Video is in the codec its track was published with
//! ([`MediaWriter::video_codec`]): H.264 where this machine encodes it in hardware, else VP8.
//! The encoders, scaling, resampling and JPEG decoding come through the [`CallEncoders`]
//! port, so this module links no codec: the app passes its native adapter.
//!
//! Decided overnight, review: one worker thread per track, fed by a bounded queue that drops
//! its oldest item when full. A capture callback must never wait on an encoder, and a stale
//! frame is worth less than a fresh one, so under overload the newest media wins and the loss
//! is counted (and logged on the first drop and every 100th).
//!
//! Decided overnight, review: the pipeline outlives the media session. The writer is bound
//! late and re-bound by the call loop, so frames captured before the join (or during a
//! reconnect) are skipped and counted instead of queued, and nothing here holds a transport.
//!
//! Decided overnight, review: the microphone is sent as mono 48 kHz in 20 ms Opus frames, the
//! camera as VP8 at its own size, shrunk to fit 1280x720 and with a keyframe every 3 s, or
//! sooner when a receiver asks for one.
//!
//! Decided overnight, review: a screen share is two more tracks with their own queues and
//! workers. The picture is VP8 at its native size up to 1920x1080 (larger is shrunk to fit),
//! at the capture's 30 fps. Every picture the capture delivers is encoded; only a full queue
//! (an encoder that cannot keep up) drops one, and counts it. Its audio is Opus, stereo when the capture is
//! stereo (the encoder is rebuilt if the channel count changes) and mono otherwise.
//!
//! Decided overnight, review: share audio in quad, 5.1 or 7.1 is folded to stereo, each
//! speaker kept on its side, assuming `PipeWire`'s default channel order. Any other channel
//! count is folded to mono, since a guessed order could swap the sides. The microphone stays
//! mono.
//!
//! Decided 2026-12-21 (spec 020 T013): the microphone follows the voice choices through
//! [`VoiceControl`]. Each 20 ms frame goes through the voice chain just before Opus, and
//! music is sent with Opus's audio tuning, in stereo when the microphone is and the choice
//! allows. A change of tuning or channels rebuilds the encoder on the next frame.
//!
//! Decided overnight, review: a screen capture delivers a frame only when the screen changes,
//! so a still window gives one picture and a receiver that missed it, or asks for a keyframe,
//! would see nothing. Once the screen has delivered nothing for [`STILL_AFTER`] frame
//! intervals after its last picture, the screen worker encodes that picture again, kept
//! already converted, and then again every [`STILL_EVERY`] intervals (5 a second) while
//! nothing new comes.
//!
//! Decided 2026-12-03: the repeat used to fire one frame interval after the last picture,
//! the same period a moving screen delivers at. Capture arrival jitters by a few ms, so the
//! repeat often fired just before the fresh picture: a duplicate was encoded at full cost
//! and the fresh picture waited behind it. A repeat now needs a silence clearly longer than
//! one interval. A keyframe request on a still screen does not wait for a repeat: the worker
//! still wakes every frame interval and answers one, as a stalled camera does.
//!
//! Decided 2026-11-28 (T173): a camera that stops delivering (a stalled feed) still answers
//! keyframe requests. Its worker wakes once per frame interval while it has a picture and,
//! only when a request is waiting and [`MIN_KEYFRAME_GAP`] allows, encodes the last picture
//! again as a keyframe. Unasked, a stalled camera sends nothing, as before.
//!
//! Decided overnight, review: a video track's announced size is the size its encoder sends.
//! Pictures are shrunk to fit the profile's cap with the aspect ratio kept, and every sent
//! size is even. The worker reports the sent size to the writer before the first packet of
//! that size, and again whenever it changes (a resized window, another monitor); the
//! transport turns that into the SFU's `UpdateVideoTrack`.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use photon_api::share_cut::ShareCut;
use photon_platform::call_media::{
    AudioTrackSource, FrameSlot, MediaWriter, OutboundAudioStats, OutboundVideoStats, SentSize,
    TrackKind, TransportStats, VideoTrackSource, WriteError,
};
use photon_platform::capture::{AudioFrameSink, VideoFrameSink};
use photon_platform::codec::{EncoderError, VideoCodec};
use photon_platform::{
    AudioTuning, CallAudioEncoder, CallEncoders, CallVideoConfig, CallVideoEncoder, CodecImpl,
};
use photon_types::audio_mix::{downmix_to_mono, downmix_to_stereo};
use photon_types::scaled_dimensions;
use photon_types::{AudioFrame, I420Frame, MjpegFrame, PlaintextMedia, VideoPicture};

use super::camera_sizes::SmallerFrame;
use super::camera_sizes::SmallerSizes;
use super::controls::{MediaTap, error_chain};
use super::quiet_mic::{MicFrame, QuietMic};
use super::share_cut::{Cutter, ShareCutControl};
use super::video_quality::{SendLimits, VideoQuality, VideoQualityControl};
use super::topic::TopicControl;
use super::upload_fit::Fitted;
use super::upload_fit::GONE_AFTER;
use super::upload_fit::UploadFit;
use crate::camera_effect::{CameraEffectControl, CameraEffectRunner};
use crate::voice::{VoiceControl, VoiceProcessor};

/// Opus is fed 48 kHz mono, whatever the device runs at.
const OPUS_RATE: u32 = 48_000;
/// 20 ms at [`OPUS_RATE`]: the frame size the SFU and browsers expect.
const OPUS_FRAME_SAMPLES: usize = 960;
/// One second of 20 ms frames. Enough to ride out a scheduling hiccup, short enough that a
/// stuck encoder never plays out stale speech.
const AUDIO_QUEUE: usize = 50;
/// Raw frames are large (about 8 MB at 1080p), so only a few are kept.
const VIDEO_QUEUE: usize = 4;
/// A shared screen is 1080p and arrives faster than it is sent, so keep fewer.
const SCREEN_QUEUE: usize = 2;
/// How often a keyframe is forced with nobody asking: the backstop for a loss the receiver
/// never reports.
pub(super) const KEYFRAME_INTERVAL: Duration = Duration::from_secs(3);
/// As [`KEYFRAME_INTERVAL`], while the connection carries less than the picture was picked for.
/// A keyframe of a shared screen takes a second or more of a slow upload.
const STRAINED_KEYFRAME_INTERVAL: Duration = Duration::from_secs(15);

/// How long after a keyframe the next one goes out unasked.
pub(super) const fn keyframe_interval(strained: bool) -> Duration {
    if strained {
        STRAINED_KEYFRAME_INTERVAL
    } else {
        KEYFRAME_INTERVAL
    }
}

/// The least time between two keyframes when a receiver is the one asking.
///
/// A 720p camera keyframe at 1.5 Mbit/s is several times the size of a delta frame; a
/// receiver that loses packets re-asks every RTT (tens of ms) until a keyframe lands. One
/// answer per 500 ms is about the SFU's own retry pace, so a lost keyframe is retried
/// quickly but a PLI storm cannot turn the stream into all keyframes. An ask refused by
/// this gap is kept and answered when it ends.
pub(super) const MIN_KEYFRAME_GAP: Duration = Duration::from_millis(500);
/// A drop or failure is logged the first time and then once per this many.
const LOG_EVERY: u64 = 100;
/// How many frame intervals a repeating track must deliver nothing for, once its last picture
/// is encoded, before that picture is sent again. More than one, with room for arrival
/// jitter: a moving screen delivers every interval, give or take a few ms, and must never be
/// raced by a repeat.
const STILL_AFTER: u32 = 2;
/// How many frame intervals pass between repeats once a track is still: 5 a second at 30 fps.
/// Enough to refine the picture and keep a receiver's stream alive; a keyframe request does
/// not wait for it.
const STILL_EVERY: u32 = 6;

/// How one video track is encoded.
#[derive(Clone, Copy)]
struct VideoProfile {
    /// Names the track in logs.
    label: &'static str,
    track: TrackKind,
    /// Pictures larger than its size are scaled down to fit. What the user picked, once the
    /// worker has looked: see [`VideoStage::use_limits`].
    limits: SendLimits,
    max_framerate: u32,
    /// Encode the last picture again, at a low rate, while the source delivers nothing: see
    /// [`STILL_AFTER`] and [`STILL_EVERY`].
    repeat_when_still: bool,
}

impl VideoProfile {
    /// The time between two pictures at [`Self::max_framerate`].
    fn frame_interval(&self) -> Duration {
        Duration::from_secs(1)
            .checked_div(self.max_framerate)
            .unwrap_or(Duration::from_secs(1))
    }

    /// When a worker with no transport, looking at `looked`, looks again for one with no new
    /// picture; `None` for a track that waits for its source.
    fn next_look(&self, looked: Instant) -> Option<Instant> {
        if !self.repeat_when_still {
            return None;
        }
        looked.checked_add(self.frame_interval())
    }

    /// When the next picture may be sent after one at `sent`, for a user who picked fewer than
    /// the `captured` a second; `None` where every picture is sent.
    fn spaced_from(limits: SendLimits, captured: u32, sent: Instant) -> Option<Instant> {
        if limits.framerate >= captured {
            return None;
        }
        sent.checked_add(Duration::from_secs(1).checked_div(limits.framerate)?)
    }

    /// Whether nothing more comes after the picture sent at `sent_at`, as from a camera turned
    /// off, so the connection needs no room for one. A screen only stands still.
    fn is_over(&self, sent_at: Option<Instant>, now: Instant) -> bool {
        !self.repeat_when_still
            && sent_at.is_none_or(|at| now.saturating_duration_since(at) >= GONE_AFTER)
    }

    /// When the last picture is sent again if no new one comes, `intervals` frame intervals
    /// after `from`; `None` for a track that does not repeat.
    fn repeat_after(&self, from: Instant, intervals: u32) -> Option<Instant> {
        if !self.repeat_when_still {
            return None;
        }
        from.checked_add(self.frame_interval().saturating_mul(intervals))
    }

    /// When the worker next looks for a keyframe request with no new picture, so a source
    /// that has stopped still answers one. `None` while there is no picture to send.
    fn next_wake(&self, sent: Instant, has_picture: bool) -> Option<Instant> {
        if self.repeat_when_still || has_picture {
            sent.checked_add(self.frame_interval())
        } else {
            None
        }
    }
}

const CAMERA_VIDEO: VideoProfile = VideoProfile {
    label: "camera",
    track: TrackKind::Camera,
    limits: VideoQuality::Standard.camera(),
    max_framerate: 30,
    repeat_when_still: false,
};

const SCREEN_VIDEO: VideoProfile = VideoProfile {
    label: "screen",
    track: TrackKind::Screen,
    limits: VideoQuality::Standard.screen(),
    // The capture's own rate. Every picture it delivers is encoded; only a full queue drops.
    max_framerate: 30,
    // A screencast sends a frame only when something on screen changes, so a still window
    // gives one picture. Repeating it at a low rate gives a receiver that missed it a picture;
    // one that asks for a keyframe gets it within one frame interval.
    repeat_when_still: true,
};

/// How one audio track is encoded.
#[derive(Clone, Copy)]
struct AudioProfile {
    /// Names the track in logs.
    label: &'static str,
    track: TrackKind,
    /// Send stereo when the capture is stereo or a surround layout with a known channel order
    /// (quad, 5.1, 7.1), folded to two channels; otherwise fold to mono.
    stereo: bool,
    tuning: AudioTuning,
}

/// The microphone before the voice choices are known: speech, folded to mono. The worker
/// follows [`VoiceControl`] from its first frame.
const MICROPHONE_AUDIO: AudioProfile = AudioProfile {
    label: "microphone",
    track: TrackKind::Microphone,
    stereo: false,
    tuning: AudioTuning::Voice,
};

/// What a share plays: a film, a game or music, so nothing in it is taken for speech.
const SCREEN_AUDIO: AudioProfile = AudioProfile {
    label: "screen audio",
    track: TrackKind::ScreenAudio,
    stereo: true,
    tuning: AudioTuning::Music,
};

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn bump(counter: &AtomicU64) -> u64 {
    counter.fetch_add(1, Ordering::Relaxed).saturating_add(1)
}

const fn logs(count: u64) -> bool {
    count == 1 || count.is_multiple_of(LOG_EVERY)
}

struct Queue<T> {
    items: VecDeque<T>,
    closed: bool,
    flushed: bool,
}

/// What [`DropOldest::pop_within`] got.
#[derive(Debug, PartialEq, Eq)]
pub enum Popped<T> {
    Item(T),
    /// Nothing arrived in time.
    Idle,
    /// [`DropOldest::flush`] ran since the last pop: what came before is stale.
    Flushed,
    /// The queue was closed.
    Closed,
}

/// A bounded queue whose producer never waits: when it is full the oldest item is discarded.
pub struct DropOldest<T> {
    state: Mutex<Queue<T>>,
    ready: Condvar,
    capacity: usize,
    dropped: AtomicU64,
}

impl<T> DropOldest<T> {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            state: Mutex::new(Queue {
                items: VecDeque::new(),
                closed: false,
                flushed: false,
            }),
            ready: Condvar::new(),
            capacity: capacity.max(1),
            dropped: AtomicU64::new(0),
        }
    }

    /// Adds `item`. Returns the running total of dropped items when this displaced the oldest
    /// one, `None` otherwise (including after [`Self::close`]).
    pub fn push(&self, item: T) -> Option<u64> {
        let mut state = lock(&self.state);
        if state.closed {
            return None;
        }
        let displaced = state.items.len() >= self.capacity && state.items.pop_front().is_some();
        state.items.push_back(item);
        drop(state);
        self.ready.notify_one();
        displaced.then(|| bump(&self.dropped))
    }

    /// The oldest item, waiting for one. `None` once the queue is closed.
    pub fn pop(&self) -> Option<T> {
        let mut state = lock(&self.state);
        loop {
            if state.closed {
                return None;
            }
            if let Some(item) = state.items.pop_front() {
                return Some(item);
            }
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// The oldest item, waiting at most `timeout` for one.
    pub fn pop_within(&self, timeout: Duration) -> Popped<T> {
        let deadline = Instant::now().checked_add(timeout);
        let mut state = lock(&self.state);
        loop {
            if state.closed {
                return Popped::Closed;
            }
            if std::mem::take(&mut state.flushed) {
                return Popped::Flushed;
            }
            if let Some(item) = state.items.pop_front() {
                return Popped::Item(item);
            }
            let left = deadline.map_or(timeout, |at| at.saturating_duration_since(Instant::now()));
            if left.is_zero() {
                return Popped::Idle;
            }
            state = self
                .ready
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Discards what is queued and tells a timed pop, once, that the source ended.
    pub fn flush(&self) {
        let mut state = lock(&self.state);
        state.items.clear();
        state.flushed = true;
        drop(state);
        self.ready.notify_all();
    }

    /// Discards what is queued and wakes the consumer with `None`.
    pub fn close(&self) {
        let mut state = lock(&self.state);
        state.closed = true;
        state.items.clear();
        drop(state);
        self.ready.notify_all();
    }

    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

/// What one track's worker has done, read without stopping it.
#[derive(Default)]
struct TrackCounters {
    captured: AtomicU64,
    encoded: AtomicU64,
    keyframes: AtomicU64,
    bytes: AtomicU64,
    encode_failures: AtomicU64,
    write_failures: AtomicU64,
    /// Captured while no transport was bound, so never encoded.
    skipped_unbound: AtomicU64,
    /// Keyframe requests a receiver sent, and those a keyframe answered.
    keyframe_asks: AtomicU64,
    keyframe_answers: AtomicU64,
    first_encoded: OnceLock<Instant>,
    /// The bitrate the sizes sent are encoded at together, in kbit/s; 0 before the first.
    target_kbps: AtomicU32,
    /// What the video encoder is, once one has started.
    encoder_kind: Mutex<Option<CodecImpl>>,
    /// Pictures the capture handed over, and frames sent, over the last second.
    capture_rate: RateMeter,
    send_rate: RateMeter,
}

/// How long a rate is measured over before it is reported.
const RATE_WINDOW: Duration = Duration::from_secs(1);

/// Events per second over the last whole window. A source that stops reads 0 once a window
/// has passed without it, rather than keeping the rate it last had.
#[derive(Default)]
struct RateMeter(Mutex<RateWindow>);

#[derive(Default)]
struct RateWindow {
    start: Option<Instant>,
    count: u32,
    last: f32,
}

impl RateWindow {
    /// The rate of the open window, once it is a whole window long.
    fn closed_rate(&self, now: Instant) -> Option<f32> {
        let elapsed = now.saturating_duration_since(self.start?);
        (elapsed >= RATE_WINDOW).then(|| {
            f32::from(u16::try_from(self.count).unwrap_or(u16::MAX)) / elapsed.as_secs_f32()
        })
    }
}

impl RateMeter {
    fn tick(&self, now: Instant) {
        let mut window = lock(&self.0);
        if let Some(rate) = window.closed_rate(now) {
            *window = RateWindow {
                start: Some(now),
                count: 0,
                last: rate,
            };
        }
        window.start.get_or_insert(now);
        window.count = window.count.saturating_add(1);
    }

    fn rate(&self, now: Instant) -> f32 {
        let window = lock(&self.0);
        window.closed_rate(now).unwrap_or(window.last)
    }
}

impl TrackCounters {
    fn record_encoded(&self, bytes: usize, keyframe: bool) {
        self.first_encoded.get_or_init(Instant::now);
        self.send_rate.tick(Instant::now());
        bump(&self.encoded);
        self.record_bytes(bytes);
        if keyframe {
            bump(&self.keyframes);
        }
    }

    fn record_bytes(&self, bytes: usize) {
        self.bytes
            .fetch_add(u64::try_from(bytes).unwrap_or(u64::MAX), Ordering::Relaxed);
    }

    /// Counts a frame the transport did not take.
    fn lost(&self, track: TrackKind, error: WriteError) {
        let failures = bump(&self.write_failures);
        if logs(failures) {
            tracing::warn!(?track, %error, failures, "an encoded frame did not reach the transport");
        }
    }

    /// Average kbit/s since the first frame was encoded.
    fn kbps(&self) -> u32 {
        let Some(first) = self.first_encoded.get() else {
            return 0;
        };
        let elapsed = first.elapsed();
        let millis = u64::try_from(elapsed.as_millis())
            .unwrap_or(u64::MAX)
            .max(1);
        // bits per millisecond is kbit/s
        let kbps = self
            .bytes
            .load(Ordering::Relaxed)
            .saturating_mul(8)
            .checked_div(millis)
            .unwrap_or(0);
        u32::try_from(kbps).unwrap_or(u32::MAX)
    }
}

struct Shared {
    encoders: Arc<dyn CallEncoders>,
    /// The voice choices the microphone follows.
    voice: Arc<VoiceControl>,
    /// The backdrop the camera follows.
    camera_effects: Arc<CameraEffectControl>,
    /// The size and bitrate the camera and a shared screen follow.
    quality: Arc<VideoQualityControl>,
    /// Keeps the pictures within what the connection carries.
    fit: UploadFit,
    /// How much of the shared screen goes out.
    cut: Arc<ShareCutControl>,
    writer: Mutex<Option<Arc<dyn MediaWriter>>>,
    audio: TrackCounters,
    video: TrackCounters,
    screen: TrackCounters,
    screen_audio: TrackCounters,
}

impl Shared {
    fn writer(&self) -> Option<Arc<dyn MediaWriter>> {
        lock(&self.writer).clone()
    }

    /// What `track` is sent in from now on, and tells the transport how much room is looked for.
    fn fit_to_upload(
        &self,
        track: TrackKind,
        writer: &dyn MediaWriter,
        now: Instant,
        counters: &TrackCounters,
    ) -> Fitted {
        let received: Vec<SentSize> = SentSize::ALL
            .into_iter()
            .filter(|size| writer.wants(track, *size))
            .collect();
        let picked = self.quality.limits(track);
        let fitted = self
            .fit
            .fit(track, picked, &received, writer.upload_kbps(), now);
        writer.wish_upload(fitted.wished_kbps);
        counters
            .target_kbps
            .store(fitted.total(), Ordering::Relaxed);
        fitted
    }

    fn write(&self, counters: &TrackCounters, track: TrackKind, media: PlaintextMedia) {
        let Some(writer) = self.writer() else {
            bump(&counters.skipped_unbound);
            return;
        };
        if let Err(error) = writer.write(track, media) {
            counters.lost(track, error);
        }
    }
}

/// Encodes captured audio to Opus: 48 kHz, 20 ms frames, mono or (when the profile allows and
/// the capture is stereo or known surround) stereo.
struct AudioStage {
    profile: AudioProfile,
    encoders: Arc<dyn CallEncoders>,
    encoder: Option<Box<dyn CallAudioEncoder>>,
    /// Channels of `encoder` and of `pending`.
    channels: u16,
    /// What `encoder` is tuned for.
    tuning: AudioTuning,
    pending: Vec<f32>,
    /// The microphone's voice chain; `None` for share audio, which is sent as it is.
    voice: Option<VoiceProcessor>,
    /// Leaves out the silence of a microphone tuned for speech.
    quiet: QuietMic,
    /// Frames left out since the last packet.
    left_out: u32,
}

/// One Opus packet to send.
struct SentAudio {
    /// 20 ms frames of silence left out just before it.
    after: u32,
    packet: PlaintextMedia,
}

struct Encoded<T> {
    packets: Vec<T>,
    failed: u64,
}

impl AudioStage {
    fn new(profile: AudioProfile, encoders: Arc<dyn CallEncoders>) -> Self {
        Self {
            profile,
            encoders,
            encoder: None,
            channels: 1,
            tuning: profile.tuning,
            pending: Vec::new(),
            voice: None,
            quiet: QuietMic::default(),
            left_out: 0,
        }
    }

    /// The microphone: follows `control` for its stages, stereo and tuning.
    fn microphone(control: Arc<VoiceControl>, encoders: Arc<dyn CallEncoders>) -> Self {
        Self {
            voice: Some(VoiceProcessor::new(control)),
            ..Self::new(MICROPHONE_AUDIO, encoders)
        }
    }

    fn push(&mut self, frame: &AudioFrame) -> Encoded<SentAudio> {
        let mut out = Encoded {
            packets: Vec::new(),
            failed: 0,
        };
        if let Some(voice) = self.voice.as_mut() {
            let mic = voice.refresh();
            self.profile.stereo = mic.stereo();
            self.profile.tuning = mic.tuning();
            let encoders = &self.encoders;
            voice.hear_played(|mono, rate| encoders.resample(mono, 1, rate, OPUS_RATE));
        }
        let stereo = self
            .profile
            .stereo
            .then(|| downmix_to_stereo(&frame.data, frame.channels))
            .flatten();
        let channels = if stereo.is_some() { 2 } else { 1 };
        if self.encoder.is_none() || self.channels != channels || self.tuning != self.profile.tuning
        {
            self.pending.clear();
            match self
                .encoders
                .opus_encoder(OPUS_RATE, channels, self.profile.tuning)
            {
                Ok(encoder) => {
                    self.encoder = Some(encoder);
                    self.channels = channels;
                    self.tuning = self.profile.tuning;
                    self.quiet = QuietMic::default();
                }
                Err(error) => {
                    self.encoder = None;
                    tracing::error!(
                        error = %error_chain(&error),
                        track = self.profile.label,
                        "cannot create the Opus encoder"
                    );
                    out.failed = 1;
                    return out;
                }
            }
        }
        let Some(encoder) = self.encoder.as_mut() else {
            return out;
        };
        let samples = stereo.unwrap_or_else(|| downmix_to_mono(&frame.data, frame.channels));
        if frame.sample_rate == OPUS_RATE {
            self.pending.extend_from_slice(&samples);
        } else {
            self.pending.extend(self.encoders.resample(
                &samples,
                channels,
                frame.sample_rate,
                OPUS_RATE,
            ));
        }
        let per_frame = OPUS_FRAME_SAMPLES.saturating_mul(usize::from(channels));
        while self.pending.len() >= per_frame {
            let mut data: Vec<f32> = self.pending.drain(..per_frame).collect();
            if let Some(voice) = self.voice.as_mut() {
                voice.process(&mut data, channels);
                // Music keeps every frame, its silences included.
                if self.tuning == AudioTuning::Voice {
                    match self.quiet.next(&data) {
                        MicFrame::Encode => {}
                        MicFrame::Silence(packet) => {
                            let after = std::mem::take(&mut self.left_out);
                            out.packets.push(SentAudio { after, packet });
                            continue;
                        }
                        MicFrame::Nothing => {
                            self.left_out = self.left_out.saturating_add(1);
                            continue;
                        }
                    }
                }
            }
            let chunk = AudioFrame {
                sample_rate: OPUS_RATE,
                channels,
                data,
                timestamp_us: frame.timestamp_us,
            };
            match encoder.encode(&chunk) {
                Ok(packet) => {
                    self.quiet.encoded(&packet);
                    let after = std::mem::take(&mut self.left_out);
                    out.packets.push(SentAudio { after, packet });
                }
                Err(error) => {
                    out.failed = out.failed.saturating_add(1);
                    tracing::warn!(error = %error_chain(&error), "an Opus frame failed to encode");
                }
            }
        }
        out
    }
}

/// Puts `picture` in the self-view slot, unless nobody can see it there: each one put wakes
/// the window. `false` when it was left out for that.
fn show_if_seen(preview: Option<&FrameSlot>, picture: impl FnOnce() -> VideoPicture) -> bool {
    let Some(preview) = preview else {
        return true;
    };
    let seen = preview.is_watched();
    if seen {
        preview.put(picture());
    }
    seen
}

/// Encodes captured pictures in the track's codec.
struct VideoStage {
    profile: VideoProfile,
    /// What the encoder must produce: the codec the track was published with.
    codec: VideoCodec,
    encoders: Arc<dyn CallEncoders>,
    encoder: Option<Box<dyn CallVideoEncoder>>,
    size: (u32, u32),
    /// The last picture, ready for the encoder, kept so a repeat skips the conversion.
    picture: Option<Staged>,
    /// GPU JPEG encodes that failed, for logging the first and every [`LOG_EVERY`]th.
    jpeg_failures: u64,
    last_keyframe: Option<Instant>,
    /// How long after a keyframe the next one goes out unasked: see [`keyframe_interval`].
    keyframe_every: Duration,
    /// A receiver asked for a keyframe and none has gone out since.
    keyframe_pending: bool,
    keyframe_asks: u64,
    keyframe_answers: u64,
    /// The camera's background effect; `None` for the screen, which is sent as it is.
    effect: Option<CameraEffectRunner>,
    /// The last picture was not copied for the self-view, which nobody could see.
    preview_owed: bool,
    /// Somebody receives the full size. While nobody does, pictures are still made ready for
    /// the self-view and the smaller sizes.
    full_wanted: bool,
    /// The sizes sent beside the full one.
    smaller: SmallerSizes,
}

/// A picture as the encoder takes it.
enum Staged {
    /// Pixels, at the size the track sends.
    Planar(I420Frame),
    /// A camera's JPEG, which the encoder decodes, converts and scales on the GPU. Only
    /// kept while it does; the first JPEG it cannot take is decoded here and kept as
    /// [`Staged::Planar`].
    Jpeg(MjpegFrame),
}

/// Counts a JPEG the GPU path took and failed on (a corrupt JPEG, a driver hiccup), and logs
/// the first and every [`LOG_EVERY`]th. That picture goes through the CPU; the next is tried
/// on the GPU again.
fn note_jpeg_failure(failures: &mut u64, error: &EncoderError) {
    if failures.is_multiple_of(LOG_EVERY) {
        tracing::warn!(
            error = %error_chain(error),
            failures = failures.saturating_add(1),
            "a camera JPEG failed on the GPU; decoding it on the CPU"
        );
    }
    *failures = failures.saturating_add(1);
}

/// A camera JPEG as pixels at `size`: decoded on the CPU, then scaled if the JPEG is larger.
/// `None` when the JPEG is corrupt.
fn decode_to_fit(
    encoders: &dyn CallEncoders,
    jpeg: &MjpegFrame,
    size: (u32, u32),
) -> Option<I420Frame> {
    let decoded = encoders.decode_mjpeg(jpeg)?;
    if (decoded.width(), decoded.height()) == size {
        Some(decoded)
    } else {
        encoders.scale_i420(&decoded, size.0, size.1)
    }
}

/// Puts a picture in the self-view slot. The tile draws pixels, never compressed bytes, so a
/// JPEG is decoded first, and only while someone can see the tile.
///
/// Every JPEG is shown. The self-view was once held to 15 a second to save decodes, and next
/// to a camera that sends pixels, whose self-view runs at the full rate, that looked broken.
fn show(encoders: &dyn CallEncoders, preview: &FrameSlot, picture: VideoPicture) {
    match picture {
        VideoPicture::Mjpeg(jpeg) => {
            if !preview.is_watched() {
                return;
            }
            if let Some(pixels) = encoders.decode_mjpeg(&jpeg) {
                preview.put(pixels);
            }
        }
        other => preview.put(other),
    }
}

/// The size `width`x`height` is sent at: itself, or shrunk to fit `max`.
///
/// It keeps the aspect ratio, and in both cases even (encoders subsample chroma by two, and a receiver sees the
/// size the encoder was given).
#[must_use]
pub fn fit(max: (u32, u32), width: u32, height: u32) -> (u32, u32) {
    let ratio = |size: u32, max: u32| {
        f32::from(u16::try_from(size).unwrap_or(u16::MAX))
            / f32::from(u16::try_from(max).unwrap_or(u16::MAX))
    };
    let (width, height) =
        scaled_dimensions(width, height, ratio(width, max.0).max(ratio(height, max.1)));
    (width.max(2) & !1, height.max(2) & !1)
}

/// Whether an encoder that keeps its bitrate is made anew for another, which takes a keyframe.
pub(super) const fn worth_a_restart(from_kbps: u32, to_kbps: u32) -> bool {
    let (more, less) = if from_kbps > to_kbps {
        (from_kbps, to_kbps)
    } else {
        (to_kbps, from_kbps)
    };
    more.saturating_mul(3) > less.saturating_mul(4)
}

impl VideoStage {
    /// Encode in `codec` from the next picture on. A change drops the encoder, so the next
    /// picture starts one in the new codec, with a keyframe.
    fn use_codec(&mut self, codec: VideoCodec) {
        if self.codec != codec {
            self.codec = codec;
            self.encoder = None;
        }
    }

    /// Send within `limits` from the next picture on. A change of bitrate alone goes to the
    /// running encoder. Any other drops it, as a change of codec does.
    fn use_limits(&mut self, limits: SendLimits) {
        let before = self.profile.limits;
        if before == limits {
            return;
        }
        let other = SendLimits {
            bitrate_kbps: limits.bitrate_kbps,
            ..before
        };
        if other != limits {
            tracing::info!(track = self.profile.label, ?limits, "video quality changed");
            self.encoder = None;
        } else if let Some(encoder) = self.encoder.as_mut()
            && !encoder.set_bitrate(limits.bitrate_kbps)
        {
            if !worth_a_restart(before.bitrate_kbps, limits.bitrate_kbps) {
                return;
            }
            self.encoder = None;
        }
        self.profile.limits = limits;
    }

    /// Follow what each size somebody receives is sent at, from the next picture on. The full
    /// size starts again with a keyframe.
    fn use_fitted(&mut self, writer: &dyn MediaWriter, fitted: &Fitted) {
        self.keyframe_every = keyframe_interval(fitted.strained);
        self.smaller.follow(writer, self.profile.track, fitted);
        let sent = fitted.limits.bitrate_kbps > 0;
        let mut limits = fitted.limits;
        if !sent {
            // Its size counts all the same: the smaller ones are made from it.
            limits.bitrate_kbps = self.profile.limits.bitrate_kbps;
        }
        self.use_limits(limits);
        let full = sent || self.smaller.lacking();
        if full && !self.full_wanted {
            self.last_keyframe = None;
        }
        self.full_wanted = full;
    }

    /// The last picture in the smaller sizes somebody receives, if it is `fresh`, or in those
    /// where a receiver waits for a keyframe.
    fn encode_smaller(&mut self, now: Instant, fresh: bool) -> (Vec<SmallerFrame>, u64) {
        if !(fresh && self.smaller.wanted() || self.smaller.answers(now)) {
            return (Vec::new(), 0);
        }
        let decoded;
        let pixels = match &self.picture {
            None => return (Vec::new(), 0),
            Some(Staged::Planar(pixels)) => pixels,
            // The encoder of the full size decoded it, unless it only came to be the last.
            Some(Staged::Jpeg(jpeg)) => {
                let read = self.encoder.as_mut().and_then(|e| e.mjpeg_picture());
                let Some(read) = read
                    .and_then(Result::ok)
                    .or_else(|| decode_to_fit(&*self.encoders, jpeg, self.size))
                else {
                    return (Vec::new(), 1);
                };
                decoded = read;
                &decoded
            }
        };
        self.smaller
            .encode(pixels, fresh, self.codec, self.profile.limits.framerate, now)
    }

    fn encoder_kind(&self) -> Option<CodecImpl> {
        self.encoder
            .as_ref()
            .map(|encoder| encoder.implementation())
    }

    fn new(profile: VideoProfile, encoders: Arc<dyn CallEncoders>) -> Self {
        Self {
            profile,
            codec: VideoCodec::Vp8,
            smaller: SmallerSizes::new(Arc::clone(&encoders)),
            full_wanted: true,
            encoders,
            encoder: None,
            size: (0, 0),
            picture: None,
            jpeg_failures: 0,
            last_keyframe: None,
            keyframe_every: KEYFRAME_INTERVAL,
            keyframe_pending: false,
            keyframe_asks: 0,
            keyframe_answers: 0,
            effect: None,
            preview_owed: false,
        }
    }

    fn note_ask(&mut self, asked: bool) {
        if asked {
            self.keyframe_pending = true;
            self.keyframe_asks = self.keyframe_asks.saturating_add(1);
            tracing::debug!(
                track = self.profile.label,
                asks = self.keyframe_asks,
                "a receiver asked for a keyframe"
            );
        }
    }

    /// Whether the picture at `now` must be a keyframe: the timer is due, or a receiver asked
    /// and [`MIN_KEYFRAME_GAP`] has passed. Records the answer.
    fn keyframe_wanted(&mut self, now: Instant) -> bool {
        let due = self.keyframe_gap_passed(now, self.keyframe_every);
        let forced = self.keyframe_answerable(now);
        if !(due || forced) {
            return false;
        }
        self.last_keyframe = Some(now);
        if self.keyframe_pending {
            self.keyframe_pending = false;
            self.keyframe_answers = self.keyframe_answers.saturating_add(1);
            tracing::info!(
                track = self.profile.label,
                forced,
                asks = self.keyframe_asks,
                answered = self.keyframe_answers,
                "a receiver's keyframe request was honoured"
            );
        }
        true
    }

    fn keyframe_gap_passed(&self, now: Instant, gap: Duration) -> bool {
        self.last_keyframe
            .is_none_or(|at| now.saturating_duration_since(at) >= gap)
    }

    /// A receiver is waiting and [`MIN_KEYFRAME_GAP`] allows answering it now.
    fn keyframe_answerable(&self, now: Instant) -> bool {
        self.keyframe_pending && self.keyframe_gap_passed(now, MIN_KEYFRAME_GAP)
    }

    /// `asked`: a receiver wants a keyframe since the last picture. Recorded even when this
    /// picture fails, so the ask is answered by the next one.
    ///
    /// An I420 picture is encoded as captured, scaled first only when it is larger than the
    /// track sends; an RGBA one is converted once. The captured picture goes on to `preview`
    /// as soon as the encoder no longer needs it, before the encode: the self-view gets the
    /// captured buffer itself rather than a copy, and does not wait for the encoder. Only an
    /// I420 picture sent at its own size is both kept for repeats and shown, so that one is
    /// copied (planes only, no colour conversion). While nobody can see the self-view it gets
    /// none; [`Self::catch_up_preview`] makes up for the last one.
    fn push(
        &mut self,
        frame: VideoPicture,
        now: Instant,
        asked: bool,
        preview: Option<&FrameSlot>,
    ) -> Encoded<(PlaintextMedia, bool)> {
        self.preview_owed = false;
        let mut owed = false;
        let mut release = |frame: VideoPicture| owed = !show_if_seen(preview, || frame);
        self.note_ask(asked);
        let mut out = Encoded {
            packets: Vec::new(),
            failed: 0,
        };
        let captured = (frame.width(), frame.height());
        if captured.0 == 0 || captured.1 == 0 {
            out.failed = 1;
            release(frame);
            return out;
        }
        let size = fit(self.profile.limits.max_size, captured.0, captured.1);
        self.picture = None;
        let effect = self
            .effect
            .as_mut()
            .is_some_and(CameraEffectRunner::refresh);
        // With nobody to receive the full size its encoder is not run, so a camera's JPEG is
        // needed as pixels here too.
        if effect || !self.full_wanted {
            return self.push_as_pixels(frame, effect, captured, size, now, preview, out);
        }
        let picture = match frame {
            VideoPicture::Mjpeg(jpeg) => return self.push_jpeg(jpeg, size, now, preview, out),
            VideoPicture::Rgba(frame) => {
                let wanted = usize::try_from(frame.width)
                    .unwrap_or(usize::MAX)
                    .saturating_mul(usize::try_from(frame.height).unwrap_or(usize::MAX))
                    .saturating_mul(4);
                if frame.data.len() < wanted {
                    out.failed = 1;
                    release(VideoPicture::Rgba(frame));
                    return out;
                }
                let converted = self
                    .encoders
                    .rgba_to_i420(frame.width, frame.height, &frame.data);
                release(VideoPicture::Rgba(frame));
                if size == captured {
                    Some(converted)
                } else {
                    self.encoders.scale_i420(&converted, size.0, size.1)
                }
            }
            VideoPicture::I420(frame) if size == captured => {
                owed = !show_if_seen(preview, || VideoPicture::I420(frame.clone()));
                Some(frame)
            }
            VideoPicture::I420(frame) => {
                let scaled = self.encoders.scale_i420(&frame, size.0, size.1);
                release(VideoPicture::I420(frame));
                scaled
            }
        };
        self.preview_owed = owed;
        let Some(picture) = picture else {
            out.failed = 1;
            return out;
        };
        if !self.ensure_encoder(size) {
            out.failed = 1;
            return out;
        }
        self.picture = Some(Staged::Planar(picture));
        self.encode_last(now, out)
    }

    /// A camera picture with a background effect on (spec 020 T073): always made pixels at
    /// the size the track sends, whatever the camera gave, so the effect runs once on what
    /// is sent; the self-view gets the same composited picture. The same without an effect
    /// while nobody receives the full size. A camera JPEG is decoded and
    /// shrunk by the GPU where the encoder has one that can, and here where it has not.
    #[allow(clippy::too_many_arguments)]
    fn push_as_pixels(
        &mut self,
        frame: VideoPicture,
        effect: bool,
        captured: (u32, u32),
        size: (u32, u32),
        now: Instant,
        preview: Option<&FrameSlot>,
        mut out: Encoded<(PlaintextMedia, bool)>,
    ) -> Encoded<(PlaintextMedia, bool)> {
        let picture = match frame {
            VideoPicture::Mjpeg(jpeg) => self
                .decode_on_gpu(&jpeg, size)
                .or_else(|| decode_to_fit(&*self.encoders, &jpeg, size)),
            VideoPicture::Rgba(frame) => {
                let wanted = usize::try_from(frame.width)
                    .unwrap_or(usize::MAX)
                    .saturating_mul(usize::try_from(frame.height).unwrap_or(usize::MAX))
                    .saturating_mul(4);
                (frame.data.len() >= wanted)
                    .then(|| {
                        self.encoders
                            .rgba_to_i420(frame.width, frame.height, &frame.data)
                    })
                    .and_then(|converted| {
                        if size == captured {
                            Some(converted)
                        } else {
                            self.encoders.scale_i420(&converted, size.0, size.1)
                        }
                    })
            }
            VideoPicture::I420(frame) if size == captured => Some(frame),
            VideoPicture::I420(frame) => self.encoders.scale_i420(&frame, size.0, size.1),
        };
        let Some(mut picture) = picture else {
            out.failed = 1;
            return out;
        };
        if let Some(effect) = self.effect.as_mut().filter(|_| effect) {
            effect.apply(&mut picture, now);
        }
        self.preview_owed = !show_if_seen(preview, || picture.clone().into());
        if self.full_wanted && !self.ensure_encoder(size) {
            out.failed = 1;
            return out;
        }
        self.picture = Some(Staged::Planar(picture));
        self.encode_last(now, out)
    }

    /// A camera's JPEG: handed to the encoder compressed, so a GPU with a JPEG decoder
    /// decodes, converts, scales and encodes it without the picture ever being pixels in
    /// ordinary memory. Where the encoder cannot (VP8, software H.264, no JPEG block), it is
    /// decoded here once, scaled, and the self-view gets those pixels.
    ///
    /// On the GPU path the self-view is the only thing that needs pixels. It gets a copy of
    /// what the GPU decoded, at the size that is sent, and only while someone can see it.
    fn push_jpeg(
        &mut self,
        jpeg: MjpegFrame,
        size: (u32, u32),
        now: Instant,
        preview: Option<&FrameSlot>,
        mut out: Encoded<(PlaintextMedia, bool)>,
    ) -> Encoded<(PlaintextMedia, bool)> {
        if !self.ensure_encoder(size) {
            out.failed = 1;
            if let Some(preview) = preview {
                show(&*self.encoders, preview, VideoPicture::Mjpeg(jpeg));
            }
            return out;
        }
        self.picture = Some(Staged::Jpeg(jpeg));
        let out = self.encode_last(now, out);
        if let Some(preview) = preview {
            match &self.picture {
                // Decoded here because the encoder could not take it: show those pixels
                // rather than decode the JPEG a second time.
                Some(Staged::Planar(pixels)) => {
                    self.preview_owed = !show_if_seen(Some(preview), || pixels.clone().into());
                }
                Some(Staged::Jpeg(jpeg)) if preview.is_watched() => {
                    let jpeg = jpeg.clone();
                    match self.encoder.as_mut().and_then(|e| e.mjpeg_picture()) {
                        Some(Ok(pixels)) => preview.put(pixels),
                        other => {
                            if let Some(Err(error)) = other {
                                note_jpeg_failure(&mut self.jpeg_failures, &error);
                            }
                            show(&*self.encoders, preview, VideoPicture::Mjpeg(jpeg));
                        }
                    }
                }
                Some(Staged::Jpeg(_)) | None => {}
            }
        }
        out
    }

    /// Shows the last picture in a self-view that can be seen again, if it went without: a
    /// still screen may not give another.
    fn catch_up_preview(&mut self, preview: Option<&FrameSlot>) {
        if self.preview_owed
            && preview.is_some()
            && let Some(Staged::Planar(pixels)) = &self.picture
        {
            self.preview_owed = !show_if_seen(preview, || pixels.clone().into());
        }
    }

    /// The self-view of a picture that waits for a transport: a copy, as it is kept to send
    /// once one is bound. Shown as it `arrived`, or when it can be seen again.
    fn show_unsent(&mut self, preview: Option<&FrameSlot>, picture: &VideoPicture, arrived: bool) {
        let Some(preview) = preview.filter(|_| arrived || self.preview_owed) else {
            return;
        };
        self.preview_owed = !preview.is_watched();
        if !self.preview_owed {
            show(&*self.encoders, preview, picture.clone());
        }
    }

    /// A camera JPEG as pixels at `size`, decoded and shrunk by the GPU that encodes it.
    /// `None` when it has no JPEG decoder or failed on this one.
    fn decode_on_gpu(&mut self, jpeg: &MjpegFrame, size: (u32, u32)) -> Option<I420Frame> {
        if !self.ensure_encoder(size) {
            return None;
        }
        match self.encoder.as_mut()?.decode_mjpeg(jpeg.bytes())? {
            Ok(pixels) => Some(pixels),
            Err(error) => {
                note_jpeg_failure(&mut self.jpeg_failures, &error);
                None
            }
        }
    }

    /// Starts an encoder for `size` unless one already runs at that size. `false` when one
    /// cannot be made.
    fn ensure_encoder(&mut self, size: (u32, u32)) -> bool {
        if self.encoder.is_some() && self.size == size {
            return true;
        }
        let config = CallVideoConfig {
            codec: self.codec,
            width: size.0,
            height: size.1,
            bitrate_kbps: self.profile.limits.bitrate_kbps,
            max_framerate: self.profile.limits.framerate,
        };
        match self.encoders.video_encoder(config) {
            Ok(encoder) => {
                tracing::info!(
                    track = self.profile.label,
                    width = size.0,
                    height = size.1,
                    codec = ?self.codec,
                    encoder = %encoder.implementation(),
                    "video encoder started"
                );
                self.encoder = Some(encoder);
                self.size = size;
                self.last_keyframe = None;
                true
            }
            Err(error) => {
                tracing::error!(
                    error = %error_chain(&error),
                    track = self.profile.label,
                    codec = ?self.codec,
                    "cannot create the video encoder"
                );
                self.encoder = None;
                false
            }
        }
    }

    /// Encodes the last picture again, as the next frame. Nothing when there is none.
    fn repeat(&mut self, now: Instant, asked: bool) -> Encoded<(PlaintextMedia, bool)> {
        self.note_ask(asked);
        let out = Encoded {
            packets: Vec::new(),
            failed: 0,
        };
        // A new codec or quality dropped the encoder. The picture kept is of the old size, and
        // goes out at it until the source gives another.
        if self.picture.is_none() || !self.ensure_encoder(self.size) {
            return out;
        }
        self.encode_last(now, out)
    }

    /// Encodes the last picture again only if that answers a waiting keyframe request: what a
    /// stalled camera sends, so a receiver that lost its picture is not left frozen until the
    /// source resumes.
    fn answer(&mut self, now: Instant, asked: bool) -> Encoded<(PlaintextMedia, bool)> {
        self.note_ask(asked);
        if !self.keyframe_answerable(now) {
            return Encoded {
                packets: Vec::new(),
                failed: 0,
            };
        }
        self.repeat(now, false)
    }

    const fn has_picture(&self) -> bool {
        self.picture.is_some()
    }

    /// The last picture, as it was sent.
    fn take_pixels(&mut self) -> Option<I420Frame> {
        match self.picture.take()? {
            Staged::Planar(pixels) => Some(pixels),
            Staged::Jpeg(_) => None,
        }
    }

    /// Drops the last picture, so nothing is repeated until a new one arrives.
    fn forget(&mut self) {
        self.picture = None;
    }

    fn encode_last(
        &mut self,
        now: Instant,
        mut out: Encoded<(PlaintextMedia, bool)>,
    ) -> Encoded<(PlaintextMedia, bool)> {
        if !self.full_wanted {
            return out;
        }
        let keyframe = self.keyframe_wanted(now);
        let (Some(encoder), Some(picture)) = (self.encoder.as_mut(), self.picture.take()) else {
            return out;
        };
        if keyframe {
            encoder.request_keyframe();
        }
        let (result, kept) = match picture {
            Staged::Planar(pixels) => (encoder.encode(&pixels), Staged::Planar(pixels)),
            Staged::Jpeg(jpeg) => match encoder.encode_mjpeg(jpeg.bytes()) {
                Some(Ok(frames)) => (Ok(frames), Staged::Jpeg(jpeg)),
                fallback => {
                    if let Some(Err(error)) = fallback {
                        note_jpeg_failure(&mut self.jpeg_failures, &error);
                    }
                    let Some(pixels) = decode_to_fit(&*self.encoders, &jpeg, self.size) else {
                        out.failed = 1;
                        return out;
                    };
                    (encoder.encode(&pixels), Staged::Planar(pixels))
                }
            },
        };
        self.picture = Some(kept);
        match result {
            Ok(frames) => {
                out.packets
                    .extend(frames.into_iter().map(|p| (p.data, p.keyframe)));
            }
            Err(error) => {
                out.failed = 1;
                tracing::warn!(
                    error = %error_chain(&error),
                    codec = ?self.codec,
                    "a video frame failed to encode"
                );
            }
        }
        out
    }
}

/// Which of [`Shared`]'s counters a worker keeps.
type CountersOf = fn(&Shared) -> &TrackCounters;

fn run_audio(
    queue: &DropOldest<AudioFrame>,
    shared: &Shared,
    mut stage: AudioStage,
    counters: CountersOf,
) {
    let counters = counters(shared);
    while let Some(frame) = queue.pop() {
        // Sound tells as much as the picture, so it waits for the user's choice too.
        if stage.profile.track == TrackKind::ScreenAudio && shared.cut.holds() {
            continue;
        }
        if shared.writer().is_none() {
            bump(&counters.skipped_unbound);
            continue;
        }
        let out = stage.push(&frame);
        counters
            .encode_failures
            .fetch_add(out.failed, Ordering::Relaxed);
        for SentAudio { after, packet } in out.packets {
            if after > 0
                && let Some(writer) = shared.writer()
            {
                writer.left_out(stage.profile.track, after);
            }
            counters.record_encoded(packet.len(), false);
            shared.write(counters, stage.profile.track, packet);
        }
    }
}

/// The codec the app encodes for a track published as `codec`. The transports publish only
/// VP8 and H.264, which are the two the app's encoders make; anything else is VP8.
const fn encodable(codec: VideoCodec) -> VideoCodec {
    match codec {
        VideoCodec::H264 => VideoCodec::H264,
        VideoCodec::Vp8 | VideoCodec::Vp9 | VideoCodec::Av1 => VideoCodec::Vp8,
    }
}

fn run_video(
    queue: &DropOldest<VideoPicture>,
    shared: &Shared,
    profile: VideoProfile,
    counters: CountersOf,
    preview: Option<&FrameSlot>,
    effects: Option<&Arc<CameraEffectControl>>,
) {
    let counters = counters(shared);
    let mut stage = VideoStage::new(profile, Arc::clone(&shared.encoders));
    stage.effect = effects.map(|control| CameraEffectRunner::new(Arc::clone(control)));
    let mut cutter = if profile.track == TrackKind::Screen {
        Cutter::new(Arc::clone(&shared.cut))
    } else {
        Cutter::default()
    };
    // The newest picture not yet given to the encoder: one that came while no transport was
    // bound is sent once one is, rather than lost until the screen next changes.
    let mut unsent: Option<VideoPicture> = None;
    // When the worker next wakes with no new picture, to look for a keyframe request, a due
    // repeat or a transport. `None`: wait for a picture.
    let mut wake_at: Option<Instant> = None;
    // When the last picture is sent again if no new one has come. `None`: never.
    let mut repeat_at: Option<Instant> = None;
    // When the last new picture was sent.
    let mut sent_at: Option<Instant> = None;
    // What the connection had room for last.
    let mut fitted: Option<Fitted> = None;
    loop {
        let fresh = wake_at.map_or_else(
            || queue.pop().map_or(Popped::Closed, Popped::Item),
            |at| queue.pop_within(at.saturating_duration_since(Instant::now())),
        );
        let mut arrived = false;
        match fresh {
            Popped::Item(frame) => {
                unsent = Some(frame);
                arrived = true;
            }
            Popped::Idle => {}
            Popped::Flushed => {
                unsent = None;
                stage.forget();
                cutter.forget();
                wake_at = None;
                repeat_at = None;
                continue;
            }
            Popped::Closed => break,
        }
        let started = Instant::now();
        let Some(writer) = shared.writer() else {
            if let Some(frame) = unsent.as_ref() {
                bump(&counters.skipped_unbound);
                stage.show_unsent(preview, frame, arrived);
            }
            // Wake on the next picture, or on the next interval to look for a transport.
            wake_at = profile.next_look(started);
            continue;
        };
        let rests = unsent.is_none() && profile.is_over(sent_at, started);
        let now_fitted = fitted
            .filter(|_| rests)
            .unwrap_or_else(|| shared.fit_to_upload(profile.track, &*writer, started, counters));
        fitted = Some(now_fitted);
        let limits = now_fitted.limits;
        let captured = shared.quality.captured_rate(stage.profile.track);
        // Too soon for the rate picked: the newest picture waits here until it is time.
        if unsent.is_some()
            && let Some(due) =
                sent_at.and_then(|at| VideoProfile::spaced_from(limits, captured, at))
            && started < due
        {
            wake_at = Some(due);
            continue;
        }
        stage.use_codec(encodable(writer.video_codec(stage.profile.track)));
        stage.use_fitted(&*writer, &now_fitted);
        stage.catch_up_preview(cutter.preview(preview));
        let asked = writer.take_keyframe_request(stage.profile.track);
        // While the user pauses the share only the picture sent last is sent again; the newest
        // one, and a new choice of how much of it goes out, wait here for the end of the pause.
        let next = if writer.paused(stage.profile.track) {
            None
        } else {
            cutter.next(unsent.take(), || stage.take_pixels(), preview)
        };
        let fresh = next.is_some();
        let out = match next {
            Some(frame) => {
                sent_at = Some(started);
                let out = stage.push(frame, started, asked, cutter.preview(preview));
                // Counted from when the picture was done with, not from when it came: a
                // repeat follows a silence, never a slow encode.
                repeat_at = profile.repeat_after(Instant::now(), STILL_AFTER);
                out
            }
            // Only after a silence clearly longer than a frame interval, so a repeat never
            // races a source that is still delivering.
            None if repeat_at.is_some_and(|due| started >= due) => {
                repeat_at = profile.repeat_after(started, STILL_EVERY);
                stage.repeat(started, asked)
            }
            None => stage.answer(started, asked),
        };
        let (smaller, failed) = stage.encode_smaller(started, fresh);
        // From when this picture started, so encode time does not slow the rate; never in the
        // past, so a slow encode cannot queue a burst of catch-up wakes.
        wake_at = profile
            .next_wake(started, stage.has_picture())
            .map(|at| at.max(Instant::now()));
        counters
            .encode_failures
            .fetch_add(out.failed.saturating_add(failed), Ordering::Relaxed);
        counters
            .keyframe_asks
            .store(stage.keyframe_asks, Ordering::Relaxed);
        counters
            .keyframe_answers
            .store(stage.keyframe_answers, Ordering::Relaxed);
        if let Some(kind) = stage.encoder_kind() {
            lock(&counters.encoder_kind).replace(kind);
        }
        send_video(shared, counters, &*writer, &stage, out.packets, smaller);
    }
}

/// Hands the sizes one picture was encoded in to the transport.
fn send_video(
    shared: &Shared,
    counters: &TrackCounters,
    writer: &dyn MediaWriter,
    stage: &VideoStage,
    full: Vec<(PlaintextMedia, bool)>,
    smaller: Vec<SmallerFrame>,
) {
    let track = stage.profile.track;
    if !full.is_empty() {
        // Before the first packet of a size, so the far end is told what is coming.
        writer.announce_video_size(track, stage.size.0, stage.size.1);
    }
    // The largest size sent stands for the picture in the counts; the others add their bytes.
    let mut counted = !full.is_empty();
    for (packet, keyframe) in full {
        counters.record_encoded(packet.len(), keyframe);
        shared.write(counters, track, packet);
    }
    for SmallerFrame { size, media } in smaller {
        if std::mem::replace(&mut counted, true) {
            counters.record_bytes(media.len());
        } else {
            counters.record_encoded(media.len(), false);
        }
        if let Err(error) = writer.write_smaller(track, size, media) {
            counters.lost(track, error);
        }
    }
}

/// The user's choices a call follows while it runs. The core shares each between every call.
#[derive(Debug, Default)]
pub struct CallChoices {
    /// What the microphone follows; see [`crate::CallShared::voice`].
    pub voice: Arc<VoiceControl>,
    /// The backdrop the camera follows; see [`crate::CallShared::camera_effects`].
    pub camera_effects: Arc<CameraEffectControl>,
    /// How the camera and a shared screen are sent; see [`crate::CallShared::video_quality`].
    pub quality: Arc<VideoQualityControl>,
    /// What the call is about; see [`crate::CallShared::topic`].
    pub topic: Arc<TopicControl>,
    /// Keeps the last moments of a shared screen; see [`crate::CallShared::clips`].
    pub clips: Arc<crate::share_clip::Clips>,
}

/// One call's encode-and-send pipeline. Give its sinks to the capture controls and its [`MediaTap`]
/// to the same controls; dropping it stops the workers.
pub struct MediaPipeline {
    shared: Arc<Shared>,
    audio: Arc<DropOldest<AudioFrame>>,
    video: Arc<DropOldest<VideoPicture>>,
    screen: Arc<DropOldest<VideoPicture>>,
    screen_audio: Arc<DropOldest<AudioFrame>>,
    workers: Vec<JoinHandle<()>>,
}

impl MediaPipeline {
    /// Starts the workers, encoding with `encoders`. They idle until a writer is bound and
    /// frames arrive.
    ///
    /// # Errors
    /// The OS refused to start a worker thread.
    pub fn start(encoders: Arc<dyn CallEncoders>) -> std::io::Result<Self> {
        Self::start_with_previews(encoders, None, None)
    }

    /// [`Self::start`], with this user's own camera and screen pictures also left in
    /// `camera` and `screen` for the self-view tiles. Each picture is handed over once the
    /// encoder has converted it, not copied.
    ///
    /// # Errors
    /// As [`Self::start`].
    pub fn start_with_previews(
        encoders: Arc<dyn CallEncoders>,
        camera: Option<FrameSlot>,
        screen: Option<FrameSlot>,
    ) -> std::io::Result<Self> {
        Self::start_with_voice(encoders, camera, screen, Arc::default())
    }

    /// [`Self::start_with_previews`], with the microphone following `voice`, which the
    /// core shares between every call (see [`crate::CallShared::voice`]).
    ///
    /// # Errors
    /// As [`Self::start`].
    pub fn start_with_voice(
        encoders: Arc<dyn CallEncoders>,
        camera: Option<FrameSlot>,
        screen: Option<FrameSlot>,
        voice: Arc<VoiceControl>,
    ) -> std::io::Result<Self> {
        Self::start_with_effects(encoders, camera, screen, voice, Arc::default())
    }

    /// [`Self::start_with_voice`], with the camera following `camera_effects`, which the
    /// core shares between every call (see [`crate::CallShared::camera_effects`]).
    ///
    /// # Errors
    /// As [`Self::start`].
    pub fn start_with_effects(
        encoders: Arc<dyn CallEncoders>,
        camera: Option<FrameSlot>,
        screen: Option<FrameSlot>,
        voice: Arc<VoiceControl>,
        camera_effects: Arc<CameraEffectControl>,
    ) -> std::io::Result<Self> {
        let choices = CallChoices {
            voice,
            camera_effects,
            ..CallChoices::default()
        };
        Self::start_following(encoders, camera, screen, choices)
    }

    /// [`Self::start_with_previews`], with the call following every one of the user's
    /// `choices`.
    ///
    /// # Errors
    /// As [`Self::start`].
    pub fn start_following(
        encoders: Arc<dyn CallEncoders>,
        camera: Option<FrameSlot>,
        screen: Option<FrameSlot>,
        choices: CallChoices,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            encoders,
            voice: choices.voice,
            camera_effects: choices.camera_effects,
            quality: choices.quality,
            fit: UploadFit::default(),
            cut: Arc::default(),
            writer: Mutex::new(None),
            audio: TrackCounters::default(),
            video: TrackCounters::default(),
            screen: TrackCounters::default(),
            screen_audio: TrackCounters::default(),
        });
        let mut pipeline = Self {
            shared: Arc::clone(&shared),
            audio: Arc::new(DropOldest::new(AUDIO_QUEUE)),
            video: Arc::new(DropOldest::new(VIDEO_QUEUE)),
            screen: Arc::new(DropOldest::new(SCREEN_QUEUE)),
            screen_audio: Arc::new(DropOldest::new(AUDIO_QUEUE)),
            workers: Vec::new(),
        };
        let (audio, video) = (Arc::clone(&pipeline.audio), Arc::clone(&pipeline.video));
        let (screen_queue, screen_audio) = (
            Arc::clone(&pipeline.screen),
            Arc::clone(&pipeline.screen_audio),
        );
        let worker = |name: &str, run: Box<dyn FnOnce() + Send>| {
            std::thread::Builder::new().name(name.to_owned()).spawn(run)
        };
        let audio_shared = Arc::clone(&shared);
        pipeline.workers.push(worker(
            "call-audio-encode",
            Box::new(move || {
                let stage = AudioStage::microphone(
                    Arc::clone(&audio_shared.voice),
                    Arc::clone(&audio_shared.encoders),
                );
                run_audio(&audio, &audio_shared, stage, |s| &s.audio);
            }),
        )?);
        let video_shared = Arc::clone(&shared);
        pipeline.workers.push(worker(
            "call-video-encode",
            Box::new(move || {
                run_video(
                    &video,
                    &video_shared,
                    CAMERA_VIDEO,
                    |s| &s.video,
                    camera.as_ref(),
                    Some(&video_shared.camera_effects),
                );
            }),
        )?);
        let screen_shared = Arc::clone(&shared);
        pipeline.workers.push(worker(
            "call-screen-encode",
            Box::new(move || {
                let screen_preview = screen.as_ref();
                run_video(
                    &screen_queue,
                    &screen_shared,
                    SCREEN_VIDEO,
                    |s| &s.screen,
                    screen_preview,
                    None,
                );
            }),
        )?);
        pipeline.workers.push(worker(
            "call-screen-audio-encode",
            Box::new(move || {
                let stage = AudioStage::new(SCREEN_AUDIO, Arc::clone(&shared.encoders));
                run_audio(&screen_audio, &shared, stage, |s| &s.screen_audio);
            }),
        )?);
        Ok(pipeline)
    }

    /// The voice choices the microphone follows: set it whenever they change, and the
    /// microphone follows from its next frame.
    #[must_use]
    pub fn voice(&self) -> &Arc<VoiceControl> {
        &self.shared.voice
    }

    /// Where the microphone capture delivers frames. Never blocks.
    #[must_use]
    pub fn audio_sink(&self) -> AudioFrameSink {
        audio_sink(&self.audio, &self.shared, |s| &s.audio, "microphone")
    }

    /// Where the camera capture delivers frames. Never blocks.
    #[must_use]
    pub fn video_sink(&self) -> VideoFrameSink {
        video_sink(&self.video, &self.shared, |s| &s.video, "camera")
    }

    /// Where a screen share's picture is delivered. Never blocks.
    #[must_use]
    pub fn screen_sink(&self) -> VideoFrameSink {
        video_sink(&self.screen, &self.shared, |s| &s.screen, "screen")
    }

    /// Where a screen share's audio is delivered. Never blocks.
    #[must_use]
    pub fn screen_audio_sink(&self) -> AudioFrameSink {
        audio_sink(
            &self.screen_audio,
            &self.shared,
            |s| &s.screen_audio,
            "screen audio",
        )
    }
}

fn audio_sink(
    queue: &Arc<DropOldest<AudioFrame>>,
    shared: &Arc<Shared>,
    counters: CountersOf,
    label: &'static str,
) -> AudioFrameSink {
    let (queue, shared) = (Arc::clone(queue), Arc::clone(shared));
    Arc::new(move |frame| {
        let counted = counters(&shared);
        bump(&counted.captured);
        counted.capture_rate.tick(Instant::now());
        if let Some(dropped) = queue.push(frame)
            && logs(dropped)
        {
            tracing::warn!(
                dropped,
                track = label,
                "audio frames dropped: the encoder is behind"
            );
        }
    })
}

fn video_sink(
    queue: &Arc<DropOldest<VideoPicture>>,
    shared: &Arc<Shared>,
    counters: CountersOf,
    label: &'static str,
) -> VideoFrameSink {
    let (queue, shared) = (Arc::clone(queue), Arc::clone(shared));
    Arc::new(move |frame| {
        let counted = counters(&shared);
        bump(&counted.captured);
        counted.capture_rate.tick(Instant::now());
        if let Some(dropped) = queue.push(frame)
            && logs(dropped)
        {
            tracing::warn!(
                dropped,
                track = label,
                "video frames dropped: the encoder is behind"
            );
        }
    })
}

impl Drop for MediaPipeline {
    fn drop(&mut self) {
        self.audio.close();
        self.video.close();
        self.screen.close();
        self.screen_audio.close();
        for worker in self.workers.drain(..) {
            if worker.join().is_err() {
                tracing::error!("a media encode worker panicked");
            }
        }
    }
}

fn video_stats(
    source: VideoTrackSource,
    counters: &TrackCounters,
    queue: &DropOldest<VideoPicture>,
) -> Option<OutboundVideoStats> {
    if counters.captured.load(Ordering::Relaxed) == 0 {
        return None;
    }
    let now = Instant::now();
    let kind = lock(&counters.encoder_kind).clone();
    Some(OutboundVideoStats {
        track: source,
        frames_captured: counters.captured.load(Ordering::Relaxed),
        frames_encoded: counters.encoded.load(Ordering::Relaxed),
        frames_dropped_pacer: queue.dropped(),
        keyframes_encoded: counters.keyframes.load(Ordering::Relaxed),
        keyframe_requests_received: counters.keyframe_asks.load(Ordering::Relaxed),
        keyframe_requests_answered: counters.keyframe_answers.load(Ordering::Relaxed),
        bitrate_target_kbps: counters.target_kbps.load(Ordering::Relaxed),
        bitrate_actual_kbps: counters.kbps(),
        encrypt_failures: 0,
        write_failures: counters.write_failures.load(Ordering::Relaxed),
        encoder_kind: kind.unwrap_or_else(|| CodecImpl::Software {
            codec: "vp8".to_owned(),
        }),
        fps_sent: counters.send_rate.rate(now),
        fps_captured: counters.capture_rate.rate(now),
        packet_loss_pct: None,
        rtt_ms: None,
    })
}

fn audio_stats(
    source: AudioTrackSource,
    counters: &TrackCounters,
    queue: &DropOldest<AudioFrame>,
) -> Option<OutboundAudioStats> {
    if counters.captured.load(Ordering::Relaxed) == 0 {
        return None;
    }
    Some(OutboundAudioStats {
        frames_captured: counters.captured.load(Ordering::Relaxed),
        frames_encoded: counters.encoded.load(Ordering::Relaxed),
        encrypt_failures: 0,
        write_failures: counters.write_failures.load(Ordering::Relaxed),
        source,
        audio_scope: None,
        capture_overruns: queue.dropped(),
    })
}

impl MediaTap for MediaPipeline {
    fn bind(&self, writer: Option<Arc<dyn MediaWriter>>) {
        let mut slot = lock(&self.shared.writer);
        let same = match (slot.as_ref(), writer.as_ref()) {
            (Some(old), Some(new)) => std::ptr::addr_eq(Arc::as_ptr(old), Arc::as_ptr(new)),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        tracing::info!(bound = writer.is_some(), "media pipeline transport changed");
        *slot = writer;
    }

    fn share_ended(&self) {
        self.screen.flush();
        self.shared.cut.set(ShareCut::default());
    }

    fn cut_share(&self, cut: ShareCut) {
        self.shared.cut.set(cut);
    }

    fn add_stats(&self, stats: &mut TransportStats) {
        let shared = &self.shared;
        stats.outbound_video.extend(video_stats(
            VideoTrackSource::Camera,
            &shared.video,
            &self.video,
        ));
        stats.outbound_video.extend(video_stats(
            VideoTrackSource::Screen,
            &shared.screen,
            &self.screen,
        ));
        stats.outbound_audio.extend(audio_stats(
            AudioTrackSource::Microphone,
            &shared.audio,
            &self.audio,
        ));
        stats.outbound_audio.extend(audio_stats(
            AudioTrackSource::ScreenAudio,
            &shared.screen_audio,
            &self.screen_audio,
        ));
    }
}

#[cfg(test)]
// Panicking on a failed setup or a missing frame is how these tests fail.
#[allow(clippy::unwrap_used)]
mod tests {
    use photon_types::VideoFrame;

    use photon_platform::fake::{FakeCallEncoders, FakeVideoPacket};

    use super::*;

    /// Serialises every test that binds a writer. The transport-change log uses one
    /// process-wide tracing callsite; a parallel test that first hits it while the
    /// log test's subscriber is installed can leave the log muted.
    static BIND_GATE: Mutex<()> = Mutex::new(());

    fn bind_gate() -> std::sync::MutexGuard<'static, ()> {
        BIND_GATE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn fake() -> Arc<dyn CallEncoders> {
        Arc::new(FakeCallEncoders::new())
    }

    #[test]
    fn a_full_queue_drops_its_oldest_and_counts_it() {
        let queue = DropOldest::new(2);
        assert_eq!(queue.push(1), None);
        assert_eq!(queue.push(2), None);
        assert_eq!(queue.push(3), Some(1), "the first drop is reported as one");
        assert_eq!(queue.push(4), Some(2));
        assert_eq!(queue.dropped(), 2);
        assert_eq!(queue.pop(), Some(3));
        assert_eq!(queue.pop(), Some(4));
    }

    #[test]
    fn closing_wakes_a_waiting_consumer_with_none() {
        let queue = Arc::new(DropOldest::<u8>::new(2));
        let waiting = Arc::clone(&queue);
        let consumer = std::thread::spawn(move || waiting.pop());
        std::thread::sleep(Duration::from_millis(50));
        queue.close();
        assert_eq!(consumer.join().ok(), Some(None));
        assert_eq!(queue.push(1), None, "a closed queue takes nothing");
    }

    #[test]
    fn a_timed_pop_returns_an_item_idles_when_empty_and_ends_when_closed() {
        let queue = DropOldest::new(2);
        queue.push(7);
        assert_eq!(queue.pop_within(Duration::from_millis(10)), Popped::Item(7));
        let started = Instant::now();
        assert_eq!(queue.pop_within(Duration::from_millis(30)), Popped::Idle);
        assert!(started.elapsed() >= Duration::from_millis(30));
        queue.close();
        assert_eq!(queue.pop_within(Duration::from_secs(5)), Popped::Closed);
    }

    #[test]
    fn a_flush_drops_the_queue_and_is_reported_once() {
        let queue = DropOldest::new(2);
        queue.push(7);
        queue.flush();
        assert_eq!(queue.pop_within(Duration::from_millis(10)), Popped::Flushed);
        assert_eq!(queue.pop_within(Duration::from_millis(10)), Popped::Idle);
        queue.push(8);
        assert_eq!(queue.pop_within(Duration::from_millis(10)), Popped::Item(8));
    }

    #[test]
    fn a_picture_that_fits_is_left_alone_and_a_big_one_is_shrunk_evenly() {
        let max = CAMERA_VIDEO.limits.max_size;
        assert_eq!(fit(max, 320, 240), (320, 240));
        assert_eq!(fit(max, 1280, 720), (1280, 720));
        let (w, h) = fit(max, 1920, 1080);
        assert_eq!((w, h), (1280, 720));
        let (w, h) = fit(max, 3840, 2160);
        assert_eq!((w, h), (1280, 720));
        assert!(w.is_multiple_of(2) && h.is_multiple_of(2));
    }

    #[test]
    fn the_sent_size_is_even_and_keeps_the_aspect_ratio() {
        assert_eq!(
            fit(CAMERA_VIDEO.limits.max_size, 641, 361),
            (640, 360),
            "odd, within the cap"
        );
        assert_eq!(fit(SCREEN_VIDEO.limits.max_size, 1, 1), (2, 2));
        for (cap, width, height) in [
            (SCREEN_VIDEO.limits.max_size, 2560, 1440),
            (SCREEN_VIDEO.limits.max_size, 3440, 1440),
            (SCREEN_VIDEO.limits.max_size, 1440, 3440),
            (SCREEN_VIDEO.limits.max_size, 5120, 2880),
            (CAMERA_VIDEO.limits.max_size, 2000, 1500),
        ] {
            let (w, h) = fit(cap, width, height);
            assert!(
                w <= cap.0 && h <= cap.1,
                "{width}x{height} -> {w}x{h} exceeds {cap:?}"
            );
            assert!(w.is_multiple_of(2) && h.is_multiple_of(2), "{w}x{h} is odd");
            let before = f64::from(width) / f64::from(height);
            let after = f64::from(w) / f64::from(h);
            assert!(
                (before - after).abs() / before < 0.01,
                "{width}x{height} -> {w}x{h} changed the aspect ratio"
            );
        }
    }

    #[test]
    fn a_shared_screen_keeps_1080p_and_shrinks_only_beyond_it() {
        let max = SCREEN_VIDEO.limits.max_size;
        assert_eq!(fit(max, 1920, 1080), (1920, 1080));
        assert_eq!(fit(max, 1366, 768), (1366, 768));
        assert_eq!(fit(max, 3840, 2160), (1920, 1080));
    }

    fn picture(width: u32, height: u32) -> VideoFrame {
        VideoFrame {
            width,
            height,
            data: vec![
                0x80;
                usize::try_from(width.saturating_mul(height).saturating_mul(4)).unwrap_or(0)
            ],
            timestamp_us: 0,
        }
    }

    #[test]
    fn every_picture_a_60_fps_capture_delivers_is_sent() {
        for profile in [CAMERA_VIDEO, SCREEN_VIDEO] {
            let mut stage = VideoStage::new(profile, fake());
            let start = Instant::now();
            for frame in 0..10_u64 {
                let at = start + Duration::from_millis(16 * frame);
                let out = stage.push(picture(64, 48).into(), at, false, None);
                assert!(
                    !out.packets.is_empty(),
                    "{}: picture {frame} was not sent",
                    profile.label
                );
            }
        }
    }

    /// Whether the 64x48 picture pushed at `at`, with `asked`, came out a keyframe.
    fn sent_keyframe(stage: &mut VideoStage, at: Instant, asked: bool) -> bool {
        stage
            .push(picture(64, 48).into(), at, asked, None)
            .packets
            .iter()
            .any(|(_, keyframe)| *keyframe)
    }

    #[test]
    fn a_receiver_ask_forces_a_keyframe_before_the_timed_one() {
        for profile in [CAMERA_VIDEO, SCREEN_VIDEO] {
            let start = Instant::now();
            let mut stage = VideoStage::new(profile, fake());
            assert!(sent_keyframe(&mut stage, start, false), "the first picture");
            assert!(
                !sent_keyframe(&mut stage, start + Duration::from_secs(1), false),
                "{}: nothing asked, nothing forced",
                profile.label
            );
            assert!(
                sent_keyframe(&mut stage, start + Duration::from_secs(2), true),
                "{}: an ask is answered at once",
                profile.label
            );
        }
    }

    #[test]
    fn a_storm_of_asks_yields_one_keyframe_per_gap() {
        let start = Instant::now();
        let mut stage = VideoStage::new(CAMERA_VIDEO, fake());
        sent_keyframe(&mut stage, start, false);
        let at = |ms| start + Duration::from_millis(ms);
        assert!(sent_keyframe(&mut stage, at(1_000), true));
        for ms in [1_100, 1_200, 1_300, 1_499] {
            assert!(
                !sent_keyframe(&mut stage, at(ms), true),
                "an ask {ms} ms in is inside the gap"
            );
        }
        assert!(
            sent_keyframe(&mut stage, at(1_500), false),
            "the refused asks are answered once the gap ends"
        );
        assert!(
            !sent_keyframe(&mut stage, at(1_600), false),
            "and only once"
        );
    }

    fn buffer(channels: u16) -> AudioFrame {
        AudioFrame {
            sample_rate: OPUS_RATE,
            channels,
            data: vec![0.1; OPUS_FRAME_SAMPLES * usize::from(channels)],
            timestamp_us: 0,
        }
    }

    #[test]
    fn screen_audio_stays_stereo_and_the_microphone_stays_mono() {
        let mut screen = AudioStage::new(SCREEN_AUDIO, fake());
        assert_eq!(screen.push(&buffer(2)).packets.len(), 1);
        assert_eq!(screen.channels, 2);
        let mut microphone = AudioStage::microphone(Arc::default(), fake());
        assert_eq!(microphone.push(&buffer(2)).packets.len(), 1);
        assert_eq!(microphone.channels, 1);
    }

    /// Packets that `frames` frames of silence turn into on `stage`, each with the frames left
    /// out before it.
    fn silence(stage: &mut AudioStage, frames: usize) -> Vec<(u32, usize)> {
        let mut quiet = buffer(1);
        quiet.data.fill(0.0);
        (0..frames)
            .flat_map(|_| stage.push(&quiet).packets)
            .map(|sent| (sent.after, sent.packet.len()))
            .collect()
    }

    #[test]
    fn a_silent_microphone_sends_next_to_nothing_and_says_what_it_left_out() {
        let mut microphone = AudioStage::microphone(Arc::default(), fake());
        // The fake encoder's packets are two bytes; one that only names the silence is one.
        let mut expected = vec![(0, 2); 10];
        expected.extend([(0, 1), (19, 1)]);
        assert_eq!(silence(&mut microphone, 35), expected);

        let speech = microphone.push(&buffer(1)).packets;
        let sent: Vec<_> = speech.iter().map(|s| (s.after, s.packet.len())).collect();
        assert_eq!(sent, [(4, 2)], "the first word is sent at once");
    }

    #[test]
    fn silence_in_music_and_in_a_shares_sound_is_sent_whole() {
        use photon_api::voice::{InputProfile, VoiceStages};

        let control = Arc::new(VoiceControl::default());
        control.set(crate::voice::MicVoice {
            stages: VoiceStages::of(InputProfile::MusicAndTeaching).unwrap(),
            music_stereo: false,
            talk_release: None,
        });
        let mut music = AudioStage::microphone(control, fake());
        assert_eq!(silence(&mut music, 40), vec![(0, 3); 40]);
        let mut share = AudioStage::new(SCREEN_AUDIO, fake());
        assert_eq!(silence(&mut share, 40), vec![(0, 3); 40]);
    }

    #[test]
    fn the_transport_is_told_how_long_a_pause_was() {
        let _gate = bind_gate();
        let pipeline = MediaPipeline::start(fake()).unwrap();
        let recorder = Arc::new(Recorder::default());
        pipeline.bind(Some(Arc::<Recorder>::clone(&recorder)));
        let mut quiet = buffer(1);
        quiet.data.fill(0.0);
        let sink = pipeline.audio_sink();
        for _ in 0..31 {
            sink(quiet.clone());
        }
        assert!(wait_for_packets(&recorder, 12), "ten whole and two that name it");
        assert_eq!(
            *lock(&recorder.left_out),
            [(TrackKind::Microphone, 19)],
            "said once, before the second"
        );
    }

    #[test]
    fn music_is_sent_in_stereo_with_music_tuning_and_a_change_rebuilds_the_encoder() {
        use photon_api::voice::{InputProfile, VoiceStages};

        let control = Arc::new(VoiceControl::default());
        let mut microphone = AudioStage::microphone(Arc::clone(&control), fake());
        let packet = |stage: &mut AudioStage| {
            let out = stage.push(&buffer(2));
            assert_eq!(out.packets.len(), 1);
            out.packets.first().unwrap().packet.as_bytes().to_vec()
        };
        assert_eq!(packet(&mut microphone), [b'A', 1], "speech is mono");
        let music = crate::voice::MicVoice {
            stages: VoiceStages::of(InputProfile::MusicAndTeaching).unwrap(),
            music_stereo: true,
            talk_release: None,
        };
        control.set(music);
        assert_eq!(packet(&mut microphone), [b'A', 2, b'M'], "music is stereo");
        control.set(crate::voice::MicVoice {
            music_stereo: false,
            ..music
        });
        assert_eq!(
            packet(&mut microphone),
            [b'A', 1, b'M'],
            "mono music when asked"
        );
        control.set(crate::voice::MicVoice::default());
        assert_eq!(packet(&mut microphone), [b'A', 1], "back to speech");
    }

    #[test]
    fn surround_screen_audio_is_sent_as_stereo_and_surround_microphones_as_mono() {
        for channels in [4, 6, 8] {
            let mut screen = AudioStage::new(SCREEN_AUDIO, fake());
            assert_eq!(screen.push(&buffer(channels)).packets.len(), 1);
            assert_eq!(screen.channels, 2, "{channels}-channel share audio");
            let mut microphone = AudioStage::microphone(Arc::default(), fake());
            assert_eq!(microphone.push(&buffer(channels)).packets.len(), 1);
            assert_eq!(microphone.channels, 1, "{channels}-channel microphone");
        }
    }

    #[test]
    fn audio_at_another_rate_is_resampled_to_opus_and_48_khz_is_taken_as_it_is() {
        // 10 ms at 24 kHz is 20 ms at 48 kHz: one Opus frame once resampled.
        let quiet_24k = AudioFrame {
            sample_rate: 24_000,
            channels: 1,
            data: vec![0.1; 480],
            timestamp_us: 0,
        };
        let mut stage = AudioStage::microphone(Arc::default(), fake());
        assert_eq!(
            stage.push(&quiet_24k).packets.len(),
            1,
            "24 kHz audio is resampled, then encoded"
        );
    }

    #[test]
    fn a_video_stage_reports_its_encoder_and_holds_a_picture_only_while_it_has_one() {
        let mut stage = VideoStage::new(CAMERA_VIDEO, fake());
        assert_eq!(stage.encoder_kind(), None, "no encoder before a picture");
        assert!(!stage.has_picture(), "no picture before one arrives");
        stage.push(picture(64, 48).into(), Instant::now(), false, None);
        assert_eq!(
            stage.encoder_kind(),
            Some(CodecImpl::Software {
                codec: "fake".to_owned()
            }),
            "the encoder that made the picture is reported"
        );
        assert!(stage.has_picture(), "the picture is kept for a repeat");
        stage.forget();
        assert!(!stage.has_picture(), "a forgotten picture is gone");
    }

    #[test]
    fn a_camera_jpeg_with_a_zero_side_is_failed_and_no_encoder_is_started() {
        for (width, height) in [(0, 48), (64, 0)] {
            let mut stage = VideoStage::new(CAMERA_VIDEO, fake());
            let jpeg = VideoPicture::Mjpeg(FakeCallEncoders::jpeg(width, height));
            let out = stage.push(jpeg, Instant::now(), false, None);
            assert_eq!(out.failed, 1, "{width}x{height} is not a picture");
            assert!(out.packets.is_empty(), "{width}x{height} was encoded");
            assert_eq!(
                stage.encoder_kind(),
                None,
                "{width}x{height}: an encoder was started for it"
            );
        }
    }

    #[test]
    fn a_picture_of_a_new_size_starts_an_encoder_at_that_size() {
        let mut stage = VideoStage::new(CAMERA_VIDEO, fake());
        let now = Instant::now();
        assert!(
            !stage
                .push(picture(64, 48).into(), now, false, None)
                .packets
                .is_empty()
        );
        let out = stage.push(picture(96, 48).into(), now, false, None);
        assert_eq!(out.failed, 0, "the encoder kept its old size");
        assert!(
            !out.packets.is_empty(),
            "a picture of a new size was not sent"
        );
        assert_eq!(stage.size, (96, 48));
    }

    #[test]
    fn a_raw_picture_with_fewer_bytes_than_its_size_is_failed_and_not_encoded() {
        let mut stage = VideoStage::new(CAMERA_VIDEO, fake());
        let short = VideoFrame {
            width: 64,
            height: 48,
            data: vec![0x80; 10],
            timestamp_us: 0,
        };
        let out = stage.push(short.into(), Instant::now(), false, None);
        assert_eq!(out.failed, 1, "a short picture is not counted as sent");
        assert!(out.packets.is_empty(), "a short picture was encoded");
    }

    /// The fake encoders, with every scale refused: a picture sent at its own size must never
    /// reach the scaler, so a scale attempt shows up as a failed frame.
    struct NoScaling(FakeCallEncoders);

    impl CallEncoders for NoScaling {
        fn video_encoder(
            &self,
            config: CallVideoConfig,
        ) -> Result<Box<dyn CallVideoEncoder>, photon_platform::codec::EncoderError> {
            self.0.video_encoder(config)
        }

        fn opus_encoder(
            &self,
            sample_rate: u32,
            channels: u16,
            tuning: AudioTuning,
        ) -> Result<Box<dyn CallAudioEncoder>, photon_platform::codec::EncoderError> {
            self.0.opus_encoder(sample_rate, channels, tuning)
        }

        fn rgba_to_i420(&self, width: u32, height: u32, rgba: &[u8]) -> I420Frame {
            self.0.rgba_to_i420(width, height, rgba)
        }

        fn scale_i420(&self, _frame: &I420Frame, _width: u32, _height: u32) -> Option<I420Frame> {
            None
        }

        fn decode_mjpeg(&self, jpeg: &MjpegFrame) -> Option<I420Frame> {
            self.0.decode_mjpeg(jpeg)
        }

        fn resample(
            &self,
            samples: &[f32],
            channels: u16,
            from_rate: u32,
            to_rate: u32,
        ) -> Vec<f32> {
            self.0.resample(samples, channels, from_rate, to_rate)
        }
    }

    #[test]
    fn a_picture_already_at_the_track_size_is_encoded_without_a_scale() {
        let mut stage = VideoStage::new(CAMERA_VIDEO, Arc::new(NoScaling(FakeCallEncoders::new())));
        let out = stage.push(
            VideoPicture::I420(planes(64, 48)),
            Instant::now(),
            false,
            None,
        );
        assert_eq!(out.failed, 0, "a picture at the track's size was scaled");
        assert_eq!(out.packets.len(), 1);
    }

    /// The speech encoder would leave out much of a song or a film.
    #[test]
    fn screen_audio_is_sent_as_music() {
        let mut screen = AudioStage::new(SCREEN_AUDIO, fake());
        assert_eq!(screen.push(&buffer(2)).packets.len(), 1);
        assert_eq!(screen.tuning, AudioTuning::Music);
    }

    #[test]
    fn screen_audio_with_an_unknown_channel_order_is_sent_as_mono() {
        let mut screen = AudioStage::new(SCREEN_AUDIO, fake());
        assert_eq!(screen.push(&buffer(3)).packets.len(), 1);
        assert_eq!(screen.channels, 1);
    }

    #[test]
    fn the_screen_audio_encoder_follows_a_change_of_channel_count() {
        let mut stage = AudioStage::new(SCREEN_AUDIO, fake());
        assert_eq!(stage.push(&buffer(2)).packets.len(), 1);
        assert_eq!(stage.push(&buffer(1)).packets.len(), 1);
        assert_eq!(stage.channels, 1);
        assert_eq!(stage.push(&buffer(2)).packets.len(), 1);
        assert_eq!(stage.channels, 2);
    }

    /// Records what a transport would be given: each written frame and each announced size.
    #[derive(Default)]
    struct Recorder {
        written: Mutex<Vec<(TrackKind, Vec<u8>)>>,
        announced: Mutex<Vec<(TrackKind, (u32, u32))>>,
        keyframe_wanted: std::sync::atomic::AtomicBool,
        /// Set: every video track is published as H.264.
        h264: std::sync::atomic::AtomicBool,
        paused: std::sync::atomic::AtomicBool,
        left_out: Mutex<Vec<(TrackKind, u32)>>,
    }

    impl MediaWriter for Recorder {
        fn left_out(&self, track: TrackKind, frames: u32) {
            lock(&self.left_out).push((track, frames));
        }

        fn write(
            &self,
            track: TrackKind,
            media: PlaintextMedia,
        ) -> Result<(), photon_platform::call_media::WriteError> {
            lock(&self.written).push((track, media.as_bytes().to_vec()));
            Ok(())
        }

        fn announce_video_size(&self, track: TrackKind, width: u32, height: u32) {
            lock(&self.announced).push((track, (width, height)));
        }

        fn take_keyframe_request(&self, _track: TrackKind) -> bool {
            self.keyframe_wanted.swap(false, Ordering::Relaxed)
        }

        fn paused(&self, _track: TrackKind) -> bool {
            self.paused.load(Ordering::Relaxed)
        }

        fn video_codec(&self, _track: TrackKind) -> photon_platform::codec::VideoCodec {
            if self.h264.load(Ordering::Relaxed) {
                photon_platform::codec::VideoCodec::H264
            } else {
                photon_platform::codec::VideoCodec::Vp8
            }
        }
    }

    /// The size a fake video packet says it was encoded at.
    fn sent_size(packet: &[u8]) -> Option<(u32, u32)> {
        FakeVideoPacket::parse(packet).map(|sent| (sent.width, sent.height))
    }

    /// The size announced for `track` equals the size its first encoded picture declares.
    fn announced_equals_encoded(track: TrackKind, sent: (u32, u32), expected: (u32, u32)) {
        let pipeline = MediaPipeline::start(fake()).unwrap();
        let recorder = Arc::new(Recorder::default());
        let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
        pipeline.bind(Some(writer));
        let sink = match track {
            TrackKind::Screen => pipeline.screen_sink(),
            _ => pipeline.video_sink(),
        };
        sink(picture(sent.0, sent.1).into());
        let started = Instant::now();
        while lock(&recorder.written).is_empty() && started.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let written = lock(&recorder.written).clone();
        let (_, first) = written.first().unwrap();
        assert_eq!(
            sent_size(first),
            Some(expected),
            "what the encoder declares"
        );
        assert_eq!(
            lock(&recorder.announced).first(),
            Some(&(track, expected)),
            "what the transport was told, before the first frame"
        );
    }

    /// A pipeline started with a preview slot hands the captured picture itself to the
    /// self-view once the encoder has converted it: the same buffer, not a copy. A copy was a
    /// full RGBA frame per captured frame per local track.
    #[test]
    fn the_preview_gets_the_captured_buffer_itself_once_converted() {
        let _gate = bind_gate();
        let preview = FrameSlot::default();
        let pipeline =
            MediaPipeline::start_with_previews(fake(), Some(preview.clone()), None).unwrap();
        let recorder = Arc::new(Recorder::default());
        let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
        pipeline.bind(Some(writer));
        let frame = picture(320, 240);
        let sent = frame.data.as_ptr();
        pipeline.video_sink()(frame.into());
        assert!(wait_for_packets(&recorder, 1), "no first packet");
        let shown = preview
            .take_picture()
            .and_then(|shown| match shown {
                VideoPicture::Rgba(frame) => Some(frame),
                VideoPicture::I420(_) | VideoPicture::Mjpeg(_) => None,
            })
            .unwrap();
        assert_eq!((shown.width, shown.height), (320, 240));
        assert_eq!(shown.data.as_ptr(), sent, "the captured buffer, not a copy");
    }

    /// A still share whose self-view nobody can see: no copy is made for it, and once it can
    /// be seen again it gets the last picture, though no other comes.
    #[test]
    fn a_hidden_self_view_gets_no_picture_until_it_is_seen_again() {
        for (width, height) in [(320, 240), (3840, 2160)] {
            let _gate = bind_gate();
            let preview = FrameSlot::default();
            preview.set_watched(false);
            let pipeline =
                MediaPipeline::start_with_previews(fake(), None, Some(preview.clone())).unwrap();
            let recorder = Arc::new(Recorder::default());
            pipeline.bind(Some(Arc::<Recorder>::clone(&recorder)));
            let luma = vec![0; usize::try_from(width * height).unwrap()];
            let frame = I420Frame::from_planes(width, height, &luma, &luma, &luma, 0).unwrap();
            pipeline.screen_sink()(frame.into());
            assert!(wait_for_packets(&recorder, 2), "the share is sent all the same");
            assert!(preview.take_picture().is_none(), "nobody could see it");

            preview.set_watched(true);
            assert!(next_shown(&preview).is_some(), "seen again, and empty");
            let before = recorder.written.lock().unwrap().len();
            assert!(wait_for_packets(&recorder, before + 1), "no repeat");
            assert!(preview.take_picture().is_none(), "shown once is enough");
        }
    }

    /// The same before a transport is there.
    #[test]
    fn a_hidden_self_view_is_caught_up_before_the_call_is_connected() {
        let _gate = bind_gate();
        let preview = FrameSlot::default();
        preview.set_watched(false);
        let pipeline =
            MediaPipeline::start_with_previews(fake(), None, Some(preview.clone())).unwrap();
        pipeline.screen_sink()(picture(320, 240).into());
        std::thread::sleep(Duration::from_millis(100));
        assert!(preview.take_picture().is_none(), "nobody could see it");
        preview.set_watched(true);
        assert!(next_shown(&preview).is_some(), "seen again, and empty");
    }

    fn jpeg(width: u32, height: u32) -> MjpegFrame {
        FakeCallEncoders::jpeg(width, height)
    }

    /// Waits up to 5 s for the self-view's next picture.
    fn next_shown(preview: &FrameSlot) -> Option<VideoPicture> {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            if let Some(shown) = preview.take_picture() {
                return Some(shown);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    /// A camera's JPEG with an encoder that needs pixels (VP8 here) is decoded once, sent at
    /// its own size, and the self-view gets those decoded pixels, never compressed bytes.
    #[test]
    fn a_camera_jpeg_is_decoded_once_when_the_encoder_needs_pixels() {
        let _gate = bind_gate();
        let encoders = FakeCallEncoders::new();
        let preview = FrameSlot::default();
        let pipeline = MediaPipeline::start_with_previews(
            Arc::new(encoders.clone()),
            Some(preview.clone()),
            None,
        )
        .unwrap();
        let recorder = Arc::new(Recorder::default());
        let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
        pipeline.bind(Some(writer));
        pipeline.video_sink()(jpeg(640, 480).into());
        assert!(wait_for_packets(&recorder, 1), "no first packet");
        let first = lock(&recorder.written)
            .first()
            .map(|(_, p)| p.clone())
            .unwrap();
        assert_eq!(sent_size(&first), Some((640, 480)));
        let shown = next_shown(&preview);
        assert!(
            matches!(shown, Some(VideoPicture::I420(ref f)) if (f.width(), f.height()) == (640, 480)),
            "the self-view shows decoded pixels: {shown:?}"
        );
        assert_eq!(
            encoders.decodes(),
            1,
            "decoded once for the encoder and the self-view"
        );
    }

    /// A 1080p camera JPEG in a track capped at 720p is decoded and shrunk once; the
    /// receiver and the self-view both get 720p.
    #[test]
    fn a_big_camera_jpeg_is_sent_and_shown_at_the_track_size() {
        let _gate = bind_gate();
        let preview = FrameSlot::default();
        let pipeline =
            MediaPipeline::start_with_previews(fake(), Some(preview.clone()), None).unwrap();
        let recorder = Arc::new(Recorder::default());
        let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
        pipeline.bind(Some(writer));
        pipeline.video_sink()(jpeg(1920, 1080).into());
        assert!(wait_for_packets(&recorder, 1), "no first packet");
        assert_eq!(
            lock(&recorder.announced).first().map(|(_, size)| *size),
            Some((1280, 720))
        );
        let shown = next_shown(&preview);
        assert!(
            matches!(shown, Some(VideoPicture::I420(ref f)) if (f.width(), f.height()) == (1280, 720)),
            "{shown:?}"
        );
    }

    #[test]
    fn a_running_camera_follows_the_quality_picked() {
        let _gate = bind_gate();
        let quality = Arc::new(VideoQualityControl::default());
        let choices = CallChoices {
            quality: Arc::clone(&quality),
            ..CallChoices::default()
        };
        let pipeline = MediaPipeline::start_following(fake(), None, None, choices).unwrap();
        let recorder = Arc::new(Recorder::default());
        let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
        pipeline.bind(Some(writer));
        pipeline.video_sink()(jpeg(1280, 720).into());
        assert!(wait_for_packets(&recorder, 1), "no first packet");
        quality.set(VideoQuality::SaveData, VideoQuality::Standard);
        pipeline.video_sink()(jpeg(1280, 720).into());
        assert!(wait_for_packets(&recorder, 2), "no second packet");
        let sizes: Vec<_> = lock(&recorder.announced)
            .iter()
            .map(|(_, size)| *size)
            .collect();
        assert_eq!(
            (sizes.first(), sizes.last()),
            (Some(&(1280, 720)), Some(&(640, 360)))
        );
        let mut stats = TransportStats::default();
        pipeline.add_stats(&mut stats);
        assert_eq!(
            stats.outbound_video.first().map(|v| v.bitrate_target_kbps),
            Some(500)
        );
    }

    /// A share of text is sent large but not often, and the last change is never left out.
    #[test]
    fn a_share_of_text_leaves_out_pictures_that_come_too_soon() {
        let _gate = bind_gate();
        let quality = Arc::new(VideoQualityControl::default());
        quality.set(VideoQuality::Standard, VideoQuality::Text);
        let choices = CallChoices {
            quality,
            ..CallChoices::default()
        };
        let pipeline = MediaPipeline::start_following(fake(), None, None, choices).unwrap();
        let recorder = Arc::new(Recorder::default());
        let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
        pipeline.bind(Some(writer));
        let sink = pipeline.screen_sink();
        let started = Instant::now();
        for _ in 0..30 {
            sink(jpeg(2560, 1440).into());
            std::thread::sleep(Duration::from_millis(10));
        }
        sink(jpeg(1280, 720).into());
        let last = Some((TrackKind::Screen, (1280, 720)));
        while lock(&recorder.announced).last().copied() != last {
            assert!(started.elapsed() < Duration::from_secs(5), "the last was lost");
            std::thread::sleep(Duration::from_millis(5));
        }
        // One at the start and one for each 100 ms after it, a repeat or two at the most.
        let most = started.elapsed().as_millis() / 100 + 3;
        let sent = lock(&recorder.written).len();
        assert!(u128::try_from(sent).unwrap() <= most, "{sent} sent, not {most}");
        assert_eq!(
            lock(&recorder.announced).first().map(|(_, size)| *size),
            Some((2560, 1440))
        );
    }

    /// Pictures that came at 60 a second are thinned out once a quality of 30 is picked.
    #[test]
    fn a_smooth_share_is_sent_less_often_once_another_quality_is_picked() {
        let sent = Instant::now();
        let spaced = |quality: VideoQuality, captured| {
            VideoProfile::spaced_from(quality.screen(), captured, sent).map(|due| due - sent)
        };
        let third = Duration::from_secs(1) / 30;
        assert_eq!(spaced(VideoQuality::Smooth, 60), None);
        assert_eq!(spaced(VideoQuality::Standard, 60), Some(third));
        assert_eq!(spaced(VideoQuality::Standard, 30), None);
        assert_eq!(spaced(VideoQuality::Smooth, 30), None, "all there is");
    }

    /// A still screen gives no new picture, and must not go dark when the quality changes.
    #[test]
    fn a_still_screen_goes_on_being_sent_after_the_quality_changes() {
        let mut stage = VideoStage::new(SCREEN_VIDEO, fake());
        let now = Instant::now();
        let first = stage.push(jpeg(1920, 1080).into(), now, false, None);
        assert_eq!(first.packets.len(), 1);
        stage.use_limits(VideoQuality::SaveData.screen());
        let again = stage.repeat(now, false);
        assert_eq!((again.packets.len(), again.failed), (1, 0));
        assert!(stage.has_picture());
    }

    /// Paints the whole luma plane one value: a stand-in for a background effect.
    struct PaintLuma(u8);

    impl photon_platform::camera_effect::FrameEffect for PaintLuma {
        fn apply(
            &mut self,
            frame: &mut I420Frame,
        ) -> Result<(), photon_platform::camera_effect::EffectError> {
            frame.planes_mut().0.fill(self.0);
            Ok(())
        }
    }

    struct Painting;

    impl photon_platform::camera_effect::CameraEffectBackends for Painting {
        fn effect(
            &self,
            _backdrop: &photon_platform::camera_effect::Backdrop,
            _in_front: photon_platform::camera_effect::InFront,
        ) -> Result<
            Box<dyn photon_platform::camera_effect::FrameEffect>,
            photon_platform::camera_effect::EffectError,
        > {
            Ok(Box::new(PaintLuma(77)))
        }
    }

    /// With a background effect on, a camera JPEG is decoded here even where the encoder
    /// could take it compressed, the effect runs once, and the self-view shows the result.
    #[test]
    fn a_camera_effect_runs_before_the_encoder_and_the_self_view_shows_it() {
        let _gate = bind_gate();
        let effects = Arc::new(CameraEffectControl::default());
        effects.set_backends(Arc::new(Painting));
        effects.set(Some(photon_platform::camera_effect::Backdrop::Blur {
            strong: false,
        }));
        let preview = FrameSlot::default();
        let pipeline = MediaPipeline::start_with_effects(
            fake(),
            Some(preview.clone()),
            None,
            Arc::default(),
            effects,
        )
        .unwrap();
        let recorder = Arc::new(Recorder::default());
        let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
        pipeline.bind(Some(writer));
        pipeline.video_sink()(jpeg(64, 48).into());
        assert!(wait_for_packets(&recorder, 1), "no first packet");
        let shown = next_shown(&preview);
        assert!(
            matches!(shown, Some(VideoPicture::I420(ref f)) if f.y().iter().all(|&b| b == 77)),
            "the self-view shows the composited picture: {shown:?}"
        );
    }

    /// Pushes one watched 1080p camera JPEG through a stage; gives back what the self-view
    /// got and how many JPEGs were decoded on the CPU for it.
    fn self_view_of_a_jpeg(encoders: &FakeCallEncoders) -> (Option<VideoPicture>, u64) {
        let mut stage = VideoStage::new(CAMERA_VIDEO, Arc::new(encoders.clone()));
        let preview = FrameSlot::default();
        let out = stage.push(
            jpeg(1920, 1080).into(),
            Instant::now(),
            false,
            Some(&preview),
        );
        assert_eq!((out.packets.len(), out.failed), (1, 0));
        (preview.take_picture(), encoders.decodes())
    }

    /// The GPU has already decoded the picture it sent, so the self-view gets that one, at
    /// the size that is sent, and the CPU decodes nothing.
    #[test]
    fn the_self_view_gets_the_picture_the_gpu_decoded() {
        let (shown, decodes) = self_view_of_a_jpeg(&FakeCallEncoders::with_gpu_jpeg());
        let shown = shown.unwrap();
        assert_eq!((shown.width(), shown.height()), (1280, 720));
        assert_eq!(decodes, 0, "decoded again on the CPU");
    }

    #[test]
    fn a_self_view_the_gpu_cannot_give_is_decoded_on_the_cpu() {
        for encoders in [
            FakeCallEncoders::new(),
            FakeCallEncoders::with_unreadable_gpu_jpeg(),
        ] {
            let (shown, decodes) = self_view_of_a_jpeg(&encoders);
            assert!(shown.is_some(), "the self-view stayed empty");
            assert_eq!(decodes, 1);
        }
    }

    /// With a background effect on, the GPU decodes and shrinks the JPEG where it can, and
    /// the CPU does where it cannot: the effect runs on the picture either way.
    #[test]
    fn a_camera_effect_runs_on_the_picture_the_gpu_decoded() {
        for (encoders, decodes) in [
            (FakeCallEncoders::with_gpu_jpeg(), 0),
            (FakeCallEncoders::with_unreadable_gpu_jpeg(), 1),
            (FakeCallEncoders::new(), 1),
        ] {
            let effects = Arc::new(CameraEffectControl::default());
            effects.set_backends(Arc::new(Painting));
            effects.set(Some(photon_platform::camera_effect::Backdrop::Blur {
                strong: false,
            }));
            let mut stage = VideoStage::new(CAMERA_VIDEO, Arc::new(encoders.clone()));
            stage.effect = Some(CameraEffectRunner::new(effects));
            let preview = FrameSlot::default();
            let out = stage.push(
                jpeg(1920, 1080).into(),
                Instant::now(),
                false,
                Some(&preview),
            );
            assert_eq!((out.packets.len(), out.failed), (1, 0));
            let shown = preview.take_picture();
            assert!(
                matches!(&shown, Some(VideoPicture::I420(f))
                    if (f.width(), f.height()) == (1280, 720) && f.y().iter().all(|&b| b == 77)),
                "the self-view shows the composited picture"
            );
            assert_eq!(encoders.decodes(), decodes);
        }
    }

    /// The screen never gets the camera's effect.
    #[test]
    fn the_screen_is_sent_without_the_camera_effect() {
        let _gate = bind_gate();
        let effects = Arc::new(CameraEffectControl::default());
        effects.set_backends(Arc::new(Painting));
        effects.set(Some(photon_platform::camera_effect::Backdrop::Blur {
            strong: true,
        }));
        let preview = FrameSlot::default();
        let pipeline = MediaPipeline::start_with_effects(
            fake(),
            None,
            Some(preview.clone()),
            Arc::default(),
            effects,
        )
        .unwrap();
        let recorder = Arc::new(Recorder::default());
        let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
        pipeline.bind(Some(writer));
        pipeline.screen_sink()(picture(320, 240).into());
        assert!(wait_for_packets(&recorder, 1), "no first packet");
        let shown = next_shown(&preview);
        assert!(
            matches!(shown, Some(VideoPicture::Rgba(_))),
            "the screen's own picture: {shown:?}"
        );
    }

    /// A paused share sends no new picture, answers a newcomer with the last one it sent, and
    /// goes on with the newest.
    #[test]
    fn a_paused_share_keeps_to_the_last_picture_it_sent() {
        let _gate = bind_gate();
        let pipeline = MediaPipeline::start(fake()).unwrap();
        let recorder = Arc::new(Recorder::default());
        let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
        pipeline.bind(Some(writer));
        let sizes = || -> Vec<_> {
            let written = lock(&recorder.written).clone();
            written.iter().map(|(_, packet)| sent_size(packet)).collect()
        };
        pipeline.screen_sink()(picture(320, 240).into());
        assert!(wait_for_packets(&recorder, 1), "no first packet");

        recorder.paused.store(true, Ordering::Relaxed);
        let before = sizes().len();
        pipeline.screen_sink()(picture(640, 480).into());
        recorder.keyframe_wanted.store(true, Ordering::Relaxed);
        assert!(
            wait_for_packets(&recorder, before + 1),
            "the newcomer got no picture"
        );
        std::thread::sleep(Duration::from_millis(200));
        assert!(
            sizes().iter().all(|size| *size == Some((320, 240))),
            "a picture made after the pause went out"
        );

        recorder.paused.store(false, Ordering::Relaxed);
        let started = Instant::now();
        while sizes().last() != Some(&Some((640, 480))) {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "the newest picture did not go out after the pause"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// A part marked while the share is paused goes out when the pause ends, and nothing before.
    #[test]
    fn a_part_marked_during_a_pause_waits_for_its_end() {
        use photon_api::share_cut::{SharePart, ShareSends};
        let _gate = bind_gate();
        let pipeline = MediaPipeline::start(fake()).unwrap();
        let recorder = Arc::new(Recorder::default());
        let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
        pipeline.bind(Some(writer));
        let sizes = || -> Vec<_> {
            let written = lock(&recorder.written).clone();
            written.iter().map(|(_, packet)| sent_size(packet)).collect()
        };
        pipeline.screen_sink()(picture(640, 480).into());
        assert!(wait_for_packets(&recorder, 1), "no first packet");

        recorder.paused.store(true, Ordering::Relaxed);
        pipeline.cut_share(ShareCut {
            sends: ShareSends::Part(SharePart::LEFT_HALF),
            choosing: false,
        });
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            sizes().iter().all(|size| *size == Some((640, 480))),
            "the part went out during the pause"
        );

        recorder.paused.store(false, Ordering::Relaxed);
        let started = Instant::now();
        while sizes().last() != Some(&Some((320, 480))) {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "the part did not go out after the pause"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// A share of a part sends neither picture nor sound until the part is marked, then sends
    /// that part of a screen that has not changed since; the next share is whole again.
    #[test]
    fn a_share_of_a_part_sends_nothing_before_it_and_nothing_around_it() {
        use photon_api::share_cut::{SharePart, ShareSends};
        let _gate = bind_gate();
        let pipeline = MediaPipeline::start(fake()).unwrap();
        let recorder = Arc::new(Recorder::default());
        let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
        pipeline.bind(Some(writer));
        let cut = |sends, choosing| pipeline.cut_share(ShareCut { sends, choosing });
        let sound = || {
            pipeline.screen_audio_sink()(AudioFrame {
                sample_rate: 48_000,
                channels: 2,
                data: vec![0.25; 1920],
                timestamp_us: 0,
            });
        };
        let last_size = || {
            let written = lock(&recorder.written).clone();
            written
                .iter()
                .rev()
                .find_map(|(track, packet)| (*track == TrackKind::Screen).then(|| sent_size(packet)))
                .flatten()
        };

        cut(ShareSends::Nothing, true);
        pipeline.screen_sink()(picture(640, 480).into());
        sound();
        recorder.keyframe_wanted.store(true, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(lock(&recorder.written).len(), 0, "something went out");

        cut(ShareSends::Part(SharePart::LEFT_HALF), false);
        assert!(wait_for_packets(&recorder, 1), "the part did not go out");
        assert_eq!(last_size(), Some((320, 480)));
        sound();
        let started = Instant::now();
        while !lock(&recorder.written)
            .iter()
            .any(|(track, _)| *track == TrackKind::ScreenAudio)
        {
            assert!(started.elapsed() < Duration::from_secs(20), "no sound");
            std::thread::sleep(Duration::from_millis(10));
        }

        pipeline.share_ended();
        pipeline.screen_sink()(picture(640, 480).into());
        while last_size() != Some((640, 480)) {
            assert!(started.elapsed() < Duration::from_secs(20), "still cut");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// With no transport bound the self-view still shows the camera, decoded.
    #[test]
    fn a_camera_jpeg_is_shown_decoded_while_no_transport_is_bound() {
        let preview = FrameSlot::default();
        let pipeline =
            MediaPipeline::start_with_previews(fake(), Some(preview.clone()), None).unwrap();
        pipeline.video_sink()(jpeg(64, 48).into());
        let shown = next_shown(&preview);
        assert!(
            matches!(shown, Some(VideoPicture::I420(ref f)) if (f.width(), f.height()) == (64, 48)),
            "{shown:?}"
        );
    }

    /// A corrupt JPEG is a failed frame, not a crash, and the next good one is sent.
    #[test]
    fn a_corrupt_camera_jpeg_is_skipped() {
        let _gate = bind_gate();
        let pipeline = MediaPipeline::start(fake()).unwrap();
        let recorder = Arc::new(Recorder::default());
        let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
        pipeline.bind(Some(writer));
        pipeline.video_sink()(
            MjpegFrame::new(320, 240, vec![0xFF, 0xD8, 0xFF, 0x00, 1, 2], 0).into(),
        );
        pipeline.video_sink()(jpeg(320, 240).into());
        assert!(
            wait_for_packets(&recorder, 1),
            "the good JPEG after it was not sent"
        );
    }

    /// The self-view shows every JPEG a camera sends, as it does every raw picture, and
    /// decodes none while nobody can see it.
    #[test]
    fn every_camera_jpeg_reaches_a_watched_self_view_and_none_an_unwatched_one() {
        let encoders = FakeCallEncoders::new();
        let preview = FrameSlot::default();
        preview.set_watched(false);
        show(&encoders, &preview, jpeg(320, 240).into());
        assert!(preview.take_picture().is_none(), "nobody is looking");

        preview.set_watched(true);
        for picture in 1..=3 {
            show(&encoders, &preview, jpeg(320, 240).into());
            assert!(
                matches!(preview.take_picture(), Some(VideoPicture::I420(_))),
                "picture {picture} was not shown"
            );
        }
    }

    /// Decoding for an encoder that needs pixels fits the picture to the track's size, and a
    /// corrupt JPEG gives nothing rather than half a picture.
    #[test]
    fn a_jpeg_decodes_to_the_size_it_is_sent_at() {
        let pixels = decode_to_fit(&FakeCallEncoders::new(), &jpeg(640, 480), (320, 240)).unwrap();
        assert_eq!((pixels.width(), pixels.height()), (320, 240));
        let same = decode_to_fit(&FakeCallEncoders::new(), &jpeg(640, 480), (640, 480)).unwrap();
        assert_eq!((same.width(), same.height()), (640, 480));
        assert!(
            decode_to_fit(
                &FakeCallEncoders::new(),
                &MjpegFrame::new(8, 8, vec![0xFF, 0xD8], 0),
                (8, 8)
            )
            .is_none()
        );
    }

    fn planes(width: u32, height: u32) -> I420Frame {
        let (w, h) = (
            usize::try_from(width).unwrap(),
            usize::try_from(height).unwrap(),
        );
        let chroma = w.div_ceil(2).saturating_mul(h.div_ceil(2));
        let len = w.saturating_mul(h).saturating_add(chroma.saturating_mul(2));
        I420Frame::from_padded(width, height, vec![0x80; len], w, w.div_ceil(2), 0).unwrap()
    }

    /// A screen captured as I420 larger than the track sends is scaled from its planes, with
    /// no RGBA anywhere, and the self-view gets the captured buffer itself.
    #[test]
    fn a_big_i420_screen_is_scaled_from_its_planes_and_previewed_without_a_copy() {
        let _gate = bind_gate();
        let preview = FrameSlot::default();
        let pipeline =
            MediaPipeline::start_with_previews(fake(), None, Some(preview.clone())).unwrap();
        let recorder = Arc::new(Recorder::default());
        let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
        pipeline.bind(Some(writer));
        let frame = planes(3840, 2160);
        let sent = frame.y().as_ptr();
        pipeline.screen_sink()(frame.into());
        assert!(wait_for_packets(&recorder, 1), "no first packet");
        assert_eq!(
            lock(&recorder.announced).first().map(|(_, size)| *size),
            Some((1920, 1080)),
            "capped to 1080p"
        );
        let shown = preview
            .take_picture()
            .and_then(|shown| match shown {
                VideoPicture::I420(frame) => Some(frame),
                VideoPicture::Rgba(_) | VideoPicture::Mjpeg(_) => None,
            })
            .unwrap();
        assert_eq!((shown.width(), shown.height()), (3840, 2160));
        assert_eq!(shown.y().as_ptr(), sent, "the captured buffer, not a copy");
    }

    /// An I420 picture at the size the track sends is encoded as it is and shown.
    #[test]
    fn an_i420_camera_picture_is_encoded_and_shown() {
        let _gate = bind_gate();
        let preview = FrameSlot::default();
        let pipeline =
            MediaPipeline::start_with_previews(fake(), Some(preview.clone()), None).unwrap();
        let recorder = Arc::new(Recorder::default());
        let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
        pipeline.bind(Some(writer));
        pipeline.video_sink()(planes(320, 240).into());
        assert!(wait_for_packets(&recorder, 1), "no first packet");
        let shown = preview.take_picture();
        assert!(matches!(shown, Some(VideoPicture::I420(ref f)) if f.width() == 320));
    }

    /// A track published as H.264 gets an H.264 encoder, never a VP8 one.
    #[test]
    fn a_track_published_as_h264_is_sent_as_h264() {
        let _gate = bind_gate();
        let pipeline = MediaPipeline::start(fake()).unwrap();
        let recorder = Arc::new(Recorder::default());
        recorder.h264.store(true, Ordering::Relaxed);
        let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
        pipeline.bind(Some(writer));
        pipeline.video_sink()(planes(320, 240).into());
        assert!(wait_for_packets(&recorder, 1), "no first packet");
        let first = lock(&recorder.written)
            .first()
            .map(|(_, p)| p.clone())
            .unwrap();
        let sent = FakeVideoPacket::parse(&first).unwrap();
        assert_eq!(
            (sent.codec, sent.width, sent.height),
            (VideoCodec::H264, 320, 240)
        );
    }

    /// Before a transport is bound nothing is encoded, but the self-view still shows the
    /// camera.
    #[test]
    fn the_preview_shows_pictures_while_no_transport_is_bound() {
        let preview = FrameSlot::default();
        let pipeline =
            MediaPipeline::start_with_previews(fake(), None, Some(preview.clone())).unwrap();
        pipeline.screen_sink()(picture(64, 48).into());
        let started = Instant::now();
        let shown = loop {
            if let Some(frame) = preview.take_picture() {
                break Some(frame);
            }
            if started.elapsed() > Duration::from_secs(5) {
                break None;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(shown.map(|f| (f.width(), f.height())), Some((64, 48)));
    }

    /// Starts a bound pipeline, gives `track` one picture, and waits for its first packet.
    fn one_picture(track: TrackKind) -> (MediaPipeline, Arc<Recorder>) {
        let pipeline = MediaPipeline::start(fake()).unwrap();
        let recorder = Arc::new(Recorder::default());
        let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
        pipeline.bind(Some(writer));
        let sink = match track {
            TrackKind::Screen => pipeline.screen_sink(),
            _ => pipeline.video_sink(),
        };
        sink(picture(320, 240).into());
        assert!(wait_for_packets(&recorder, 1), "no first packet");
        (pipeline, recorder)
    }

    /// Whether at least `count` packets were written within 5 s.
    fn wait_for_packets(recorder: &Recorder, count: usize) -> bool {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            if lock(&recorder.written).len() >= count {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn a_still_screen_keeps_sending_at_a_low_rate() {
        let (_pipeline, recorder) = one_picture(TrackKind::Screen);
        let before = lock(&recorder.written).len();
        std::thread::sleep(Duration::from_secs(1));
        let sent = lock(&recorder.written).len().saturating_sub(before);
        // One after two frame intervals, then 5 a second, with room for a loaded test machine.
        assert!(
            (3..=7).contains(&sent),
            "{sent} pictures in a still second, not about 5"
        );
    }

    /// A moving screen arrives at the frame rate with a few ms of jitter. Each picture is
    /// encoded once: the still-screen repeat must not fire in the gap before a late one.
    #[test]
    fn a_moving_screen_with_jittered_arrival_is_sent_once_per_picture() {
        let (pipeline, recorder) = one_picture(TrackKind::Screen);
        let sink = pipeline.screen_sink();
        let start = Instant::now();
        let mut pushed = 1_usize;
        for frame in 1..=30_u64 {
            // 33 ms apart, alternately 3 ms early and 3 ms late, on an absolute schedule so
            // a slow sleep does not add up.
            let jitter = if frame.is_multiple_of(2) { 3 } else { 0 };
            let due = start + Duration::from_millis(frame * 33 - 3 + jitter * 2);
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            sink(picture(320, 240).into());
            pushed += 1;
        }
        assert!(
            wait_for_packets(&recorder, pushed),
            "not every picture was sent"
        );
        assert_eq!(
            lock(&recorder.written).len(),
            pushed,
            "pictures were sent twice: the repeat raced the capture"
        );
    }

    #[test]
    fn a_still_screen_answers_a_keyframe_request_within_a_few_frames() {
        let (_pipeline, recorder) = one_picture(TrackKind::Screen);
        // Past the gap after the first keyframe, so the ask can be answered at once.
        std::thread::sleep(MIN_KEYFRAME_GAP + Duration::from_millis(100));
        let before = lock(&recorder.written).len();
        recorder.keyframe_wanted.store(true, Ordering::Relaxed);
        let asked = Instant::now();
        let answered = loop {
            let written = lock(&recorder.written).clone();
            if written
                .iter()
                .skip(before)
                .any(|(_, packet)| sent_size(packet).is_some())
            {
                break asked.elapsed();
            }
            assert!(asked.elapsed() < Duration::from_secs(5), "never answered");
            std::thread::sleep(Duration::from_millis(2));
        };
        assert!(
            answered < Duration::from_millis(200),
            "answered after {answered:?}"
        );
    }

    #[test]
    fn a_stalled_camera_still_answers_a_keyframe_request() {
        let (_pipeline, recorder) = one_picture(TrackKind::Camera);
        std::thread::sleep(MIN_KEYFRAME_GAP + Duration::from_millis(100));
        let before = lock(&recorder.written).len();
        recorder.keyframe_wanted.store(true, Ordering::Relaxed);
        let asked = Instant::now();
        let answered = loop {
            let written = lock(&recorder.written).clone();
            if written
                .iter()
                .skip(before)
                .any(|(_, packet)| sent_size(packet).is_some())
            {
                break asked.elapsed();
            }
            assert!(asked.elapsed() < Duration::from_secs(2), "never answered");
            std::thread::sleep(Duration::from_millis(2));
        };
        assert!(
            answered < Duration::from_millis(200),
            "answered after {answered:?}"
        );
    }

    /// The screen line of what `pipeline` reports.
    fn screen_stats(pipeline: &MediaPipeline) -> OutboundVideoStats {
        let mut stats = TransportStats::default();
        pipeline.add_stats(&mut stats);
        stats
            .outbound_video
            .into_iter()
            .find(|line| line.track == VideoTrackSource::Screen)
            .unwrap()
    }

    #[test]
    fn the_stats_count_keyframe_requests_and_their_answers() {
        let (pipeline, recorder) = one_picture(TrackKind::Screen);
        std::thread::sleep(MIN_KEYFRAME_GAP + Duration::from_millis(100));
        recorder.keyframe_wanted.store(true, Ordering::Relaxed);
        let asked = Instant::now();
        while screen_stats(&pipeline).keyframe_requests_answered == 0 {
            assert!(asked.elapsed() < Duration::from_secs(5), "never answered");
            std::thread::sleep(Duration::from_millis(5));
        }
        let line = screen_stats(&pipeline);
        assert_eq!(
            (
                line.keyframe_requests_received,
                line.keyframe_requests_answered
            ),
            (1, 1)
        );
    }

    #[test]
    fn a_rate_meter_reads_the_last_second_and_falls_to_nothing_when_its_source_stops() {
        let meter = RateMeter::default();
        let start = Instant::now();
        assert!(meter.rate(start) == 0.0, "no ticks yet");
        for frame in 0..=30_u32 {
            meter.tick(start + Duration::from_millis(u64::from(frame) * 1000 / 30));
        }
        let steady = meter.rate(start + Duration::from_millis(1010));
        assert!((28.0..=32.0).contains(&steady), "rate {steady}");
        assert!(
            meter.rate(start + Duration::from_secs(3)) < 1.0,
            "a stopped source still reads as running"
        );
    }

    #[test]
    fn a_still_screen_reports_few_captures_but_a_low_steady_send_rate() {
        let (pipeline, _recorder) = one_picture(TrackKind::Screen);
        std::thread::sleep(Duration::from_millis(1300));
        let line = screen_stats(&pipeline);
        assert!(line.fps_captured < 2.0, "captured {}", line.fps_captured);
        assert!(
            (3.0..=7.0).contains(&line.fps_sent),
            "sent {}",
            line.fps_sent
        );
    }

    #[test]
    fn a_repeat_sends_the_last_picture_again_and_nothing_before_one() {
        let mut stage = VideoStage::new(SCREEN_VIDEO, fake());
        let start = Instant::now();
        assert!(stage.repeat(start, false).packets.is_empty());
        stage.push(picture(64, 48).into(), start, false, None);
        let again = stage.repeat(start + Duration::from_millis(33), false);
        assert!(
            !again.packets.is_empty(),
            "the last picture is not repeated"
        );
        stage.forget();
        assert!(
            stage
                .repeat(start + Duration::from_millis(66), false)
                .packets
                .is_empty(),
            "a forgotten picture is still repeated"
        );
    }

    #[test]
    fn an_ended_share_stops_repeating_its_last_picture() {
        let (pipeline, recorder) = one_picture(TrackKind::Screen);
        pipeline.share_ended();
        std::thread::sleep(Duration::from_millis(100));
        let settled = lock(&recorder.written).len();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(lock(&recorder.written).len(), settled, "still repeating");
    }

    #[test]
    fn a_still_camera_sends_its_picture_once() {
        let (_pipeline, recorder) = one_picture(TrackKind::Camera);
        std::thread::sleep(Duration::from_millis(1200));
        assert_eq!(lock(&recorder.written).len(), 1);
    }

    #[test]
    fn a_small_camera_announces_its_own_size() {
        announced_equals_encoded(TrackKind::Camera, (320, 240), (320, 240));
    }

    #[test]
    fn a_synthetic_screen_announces_its_own_size() {
        announced_equals_encoded(TrackKind::Screen, (640, 360), (640, 360));
    }

    #[test]
    fn an_oversized_screen_is_capped_and_announces_the_capped_size() {
        announced_equals_encoded(TrackKind::Screen, (2560, 1440), (1920, 1080));
    }

    #[test]
    fn a_wide_screen_keeps_its_aspect_ratio_when_capped() {
        announced_equals_encoded(TrackKind::Screen, (3440, 1440), (1920, 804));
    }

    #[test]
    fn a_repeating_track_looks_again_one_frame_interval_later_and_a_camera_waits() {
        let looked = Instant::now();
        assert_eq!(
            CAMERA_VIDEO.next_look(looked),
            None,
            "a camera waits for its source"
        );
        assert_eq!(
            SCREEN_VIDEO.next_look(looked),
            Some(looked + SCREEN_VIDEO.frame_interval()),
            "a screen looks again one frame interval later"
        );
    }

    #[test]
    fn a_drop_is_logged_on_the_first_and_then_every_hundredth_time() {
        for (count, expected) in [
            (1, true),
            (2, false),
            (99, false),
            (100, true),
            (101, false),
            (200, true),
        ] {
            assert_eq!(logs(count), expected, "logs({count})");
        }
    }

    #[test]
    fn the_bitrate_is_zero_until_a_frame_is_sent_and_then_reads_what_was_sent() {
        let counters = TrackCounters::default();
        assert_eq!(counters.kbps(), 0, "nothing encoded yet");
        counters.record_encoded(1_000_000, false);
        // 8 Mbit sent over at most a few seconds is far above 1 kbit/s.
        assert!(
            counters.kbps() > 1,
            "a megabyte sent reads {} kbit/s",
            counters.kbps()
        );
    }

    #[test]
    fn a_microphone_frame_is_encoded_and_written_as_microphone_audio() {
        let _gate = bind_gate();
        let pipeline = MediaPipeline::start(fake()).unwrap();
        let recorder = Arc::new(Recorder::default());
        let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
        pipeline.bind(Some(writer));
        let sink = pipeline.audio_sink();
        sink(buffer(1));
        assert!(wait_for_packets(&recorder, 1), "no microphone packet");
        let microphone = lock(&recorder.written)
            .iter()
            .any(|(track, _)| matches!(track, TrackKind::Microphone));
        assert!(microphone, "the packet was not written as microphone audio");
    }

    #[test]
    fn the_microphone_reports_no_stats_until_it_has_captured_a_frame() {
        let pipeline = MediaPipeline::start(fake()).unwrap();
        let mut before = TransportStats::default();
        pipeline.add_stats(&mut before);
        assert!(
            before.outbound_audio.is_empty(),
            "stats reported before any capture"
        );
        let sink = pipeline.audio_sink();
        sink(buffer(1));
        let mut after = TransportStats::default();
        pipeline.add_stats(&mut after);
        let captured = after
            .outbound_audio
            .iter()
            .find(|line| matches!(line.source, AudioTrackSource::Microphone))
            .map(|line| line.frames_captured);
        assert_eq!(captured, Some(1), "the microphone line after one frame");
    }

    #[test]
    fn dropping_the_pipeline_joins_its_workers_and_releases_the_writer() {
        let _gate = bind_gate();
        let pipeline = MediaPipeline::start(fake()).unwrap();
        let recorder = Arc::new(Recorder::default());
        let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
        pipeline.bind(Some(writer));
        assert_eq!(
            Arc::strong_count(&recorder),
            2,
            "the bound pipeline holds the writer"
        );
        drop(pipeline);
        assert_eq!(
            Arc::strong_count(&recorder),
            1,
            "the workers still hold the writer after the pipeline is dropped"
        );
    }

    /// Log text a test subscriber wrote, shared with the subscriber's writer.
    #[derive(Clone, Default)]
    struct Logged(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Logged {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            lock(&self.0).extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Logged {
        type Writer = Self;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    impl Logged {
        /// How many transport-change lines were logged.
        fn transport_changes(&self) -> usize {
            String::from_utf8_lossy(&lock(&self.0))
                .matches("media pipeline transport changed")
                .count()
        }
    }

    #[test]
    fn the_transport_change_is_logged_only_when_the_writer_really_changes() {
        let _gate = bind_gate();
        let logged = Logged::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(logged.clone())
            .with_ansi(false)
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            // Callsite interest is cached process-wide; recompute it for this
            // scoped subscriber so parallel tests cannot leave the log muted.
            tracing::callsite::rebuild_interest_cache();
            let pipeline = MediaPipeline::start(fake()).unwrap();
            pipeline.bind(None);
            assert_eq!(
                logged.transport_changes(),
                0,
                "nothing was bound, so nothing changed"
            );
            let recorder = Arc::new(Recorder::default());
            let writer: Arc<dyn MediaWriter> = Arc::<Recorder>::clone(&recorder);
            pipeline.bind(Some(Arc::clone(&writer)));
            assert_eq!(logged.transport_changes(), 1, "a writer was bound");
            pipeline.bind(Some(writer));
            assert_eq!(
                logged.transport_changes(),
                1,
                "the same writer again is not a change"
            );
            pipeline.bind(None);
            assert_eq!(logged.transport_changes(), 2, "unbinding is a change");
        });
    }
}
