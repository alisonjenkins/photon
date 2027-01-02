//! Decodes what the SFU sends and hands it to the speaker and the picture slots.
//!
//! One decoder per remote track (`mid`), never one for the connection: `LiveKit` puts every
//! remote participant's tracks on the one subscriber connection, and decoding is stateful, so
//! two people's packets through one decoder corrupt both (once a real "digital screeching"
//! bug).
//!
//! The decoders may be in another process, and may be slow or gone for a while. Audio is
//! decoded as it arrives; every video track has a thread of its own behind a bounded queue, so
//! a decoder stuck on a picture never holds up anyone's voice, nor anyone else's video.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::time::{Duration, Instant};

use photon_codec::opus_codec::DECODE_FAILURE_REPORT_EVERY;
use photon_codec::{Pause, RemoteAudioDecoder, RemoteDecoders, RemoteVideoDecoder, VideoCodec};
use photon_media::audio_events::EventCounter;
use photon_media::audio_playback::AudioSink;
use photon_media::even_loudness::Leveller;
use photon_media::panning::Panner;
use photon_platform::{FrameSlot, SlotFrame};
use photon_types::{AudioFrame, PlaintextMedia};

use crate::keyframe_needs::{DecodeWatch, KeyframeNeeds};
use crate::livekit::room::ShareSubscriptions;
use crate::livekit::video_router::{RemoteVideoRouter, Stream};
use crate::livekit::voice_seats::{Seated, VoiceSeats};
use crate::video_pipeline::is_keyframe;
use crate::voice_arrivals::Arrival;

/// Packets of one video track waiting for its decoder: a few seconds of video. Beyond that
/// the picture would only fall further behind.
const VIDEO_QUEUE: usize = 128;
/// Most video tracks decoded at once. Far more than anybody can look at.
const VIDEO_TRACKS: usize = 64;
/// A track that sent nothing for this long makes room for another.
const IDLE: Duration = Duration::from_secs(10);
/// Failures of one video track between two log lines about it.
const VIDEO_FAILURE_REPORT_EVERY: u64 = 100;

/// Scale `samples` by `gain`. A gain of 1 leaves them alone.
fn apply_gain(samples: &mut [f32], gain: f32) {
    if (gain - 1.0).abs() < f32::EPSILON {
        return;
    }
    for sample in samples {
        *sample *= gain;
    }
}

/// How one track is to be played here.
#[derive(Debug, Clone, Copy)]
pub struct Heard {
    /// Whether it is brought to the loudness of the others.
    even: bool,
    /// Its volume, 1 being as sent.
    gain: f32,
    /// Where between the speakers: -1 is the far left, 1 the far right.
    place: f32,
    /// Whether it is somebody's microphone, and the SFU says they speak.
    speaks: Option<bool>,
}

impl Heard {
    /// What `router` says of the track `mid`.
    pub fn of(mid: &str, router: &RemoteVideoRouter) -> Self {
        Self {
            even: router.evens_loudness(mid),
            gain: router.audio_gain(mid),
            place: router.voice_place(mid),
            speaks: router.speaks(mid),
        }
    }
}

/// The audio of everyone on one connection.
pub struct InboundAudio {
    /// Unlike any other connection's. Every connection plays into the one output, and each
    /// server numbers its mids itself.
    connection: u64,
    decoders: Arc<dyn RemoteDecoders>,
    subscriptions: ShareSubscriptions,
    tracks: HashMap<String, AudioTrack>,
    /// By mid, and kept when the mid goes to another sender: the mixer goes on counting into
    /// the one it was first given.
    dry: HashMap<String, RanDry>,
    seats: VoiceSeats,
}

/// How often the speaker had nothing of one track left to play.
#[derive(Default)]
struct RanDry {
    counter: EventCounter,
    /// How much of `counter` was there at the last packet.
    seen: u64,
}

struct AudioTrack {
    decoder: Box<dyn RemoteAudioDecoder>,
    /// Beside the decoder, as it too must not carry one person's level over to the next.
    leveller: Leveller,
    /// From where it was last heard, so that a move is gradual.
    panner: Panner,
    decoded: u64,
    failed: u64,
}

impl AudioTrack {
    /// Make `frame` sound as `heard` says. It is evened out first, so that a volume set by hand
    /// stays what it says.
    fn shape(&mut self, frame: &mut AudioFrame, heard: Heard) {
        if heard.even {
            self.leveller.apply(&mut frame.data);
        }
        apply_gain(&mut frame.data, heard.gain);
        if frame.channels == 2 {
            self.panner.apply(&mut frame.data, heard.place);
        }
    }
}

impl InboundAudio {
    pub fn new(decoders: Arc<dyn RemoteDecoders>, subscriptions: ShareSubscriptions) -> Self {
        static CONNECTIONS: AtomicU64 = AtomicU64::new(0);
        Self {
            connection: CONNECTIONS.fetch_add(1, Ordering::Relaxed),
            decoders,
            subscriptions,
            tracks: HashMap::new(),
            dry: HashMap::new(),
            seats: VoiceSeats::default(),
        }
    }

    /// Whether there was a hole in the sound of `mid` right before the packet that `arrival`
    /// is about. Ask once for each packet, before it is played.
    ///
    /// The speaker also runs dry at every pause, as a sender sends nothing then. So it is a
    /// hole only if the sender spoke on.
    pub fn had_hole(&mut self, mid: &str, arrival: Arrival) -> bool {
        let Some(dry) = self.dry.get_mut(mid) else {
            return false;
        };
        let total = dry.counter.total();
        let ran_dry = std::mem::replace(&mut dry.seen, total) < total;
        // Without a track this is the first packet of a sender, who was not heard before.
        ran_dry && !arrival.after_pause && self.tracks.contains_key(mid)
    }

    /// Drop what is held for `mid`, which has just been announced.
    ///
    /// The SFU reuses a mid for another sender: someone who rejoined, or somebody else
    /// altogether. A first announcement finds nothing to drop.
    pub fn forget(&mut self, mid: &str) {
        self.tracks.remove(mid);
        self.seats.forget(mid);
    }

    /// Whether what `mid` sent now is to be played: not a microphone past those that can be
    /// heard at once ([`VoiceSeats`]). The sound of a shared screen always is.
    pub fn makes_room(&mut self, mid: &str, heard: Heard, now: Instant) -> bool {
        let Some(speaks) = heard.speaks else {
            return true;
        };
        match self.seats.sent(mid, speaks && heard.gain > 0.0, now) {
            Seated::Yes => true,
            Seated::InPlaceOf(other) => {
                tracing::debug!(mid, other, "a voice is heard in place of a quiet one");
                self.tracks.remove(&other);
                true
            }
            Seated::No => false,
        }
    }

    /// Decode one Opus packet and play it as `heard` says. Returns whether it decoded.
    ///
    /// A packet at gain 0 is still decoded, so the track's decoder stays in step and it
    /// resumes cleanly when the gain comes back up.
    ///
    /// The decoder fills in for the packets `arrival` says are lost, so what comes back is
    /// then longer than one packet.
    pub fn play(
        &mut self,
        mid: &str,
        stream: impl Fn() -> Option<Stream>,
        (packet, arrival): (&PlaintextMedia, Arrival),
        player: Option<&AudioSink>,
        heard: Heard,
        speaker: impl FnOnce() -> Option<String>,
    ) -> bool {
        if !self.tracks.contains_key(mid) {
            let name = stream().map(|stream| stream.to_string());
            match self.decoders.audio(name.as_deref()) {
                Ok(decoder) => {
                    let track = AudioTrack {
                        decoder,
                        leveller: Leveller::default(),
                        panner: Panner::default(),
                        decoded: 0,
                        failed: 0,
                    };
                    self.tracks.insert(mid.to_owned(), track);
                }
                Err(error) => {
                    tracing::error!(mid, %error, "no decoder for a remote audio track");
                    return false;
                }
            }
        }
        let Some(track) = self.tracks.get_mut(mid) else {
            return false;
        };
        let mut frame = match track.decoder.decode_after_loss(packet, arrival.lost) {
            Ok(frame) => frame,
            Err(error) => {
                if let Some(pause) = track.decoder.paused() {
                    self.subscriptions.pause(stream(), pause);
                }
                track.failed = track.failed.saturating_add(1);
                // Throttled: a packet that fails is usually one of a stream of them.
                if track.failed == 1 || track.failed.is_multiple_of(DECODE_FAILURE_REPORT_EVERY) {
                    tracing::warn!(
                        mid,
                        opus_len = packet.len(),
                        decode_failures = track.failed,
                        %error,
                        "Failed to decode inbound Opus frame, dropping"
                    );
                }
                return false;
            }
        };
        track.decoded = track.decoded.saturating_add(1);
        self.seats
            .decoded(mid, &frame.data, heard.gain > 0.0, Instant::now());
        // Per frame, at TRACE so it costs nothing in production: the throttled line below
        // cannot show what fraction of a sender's frames arrived.
        tracing::trace!(
            mid,
            count = track.decoded,
            opus_len = packet.len(),
            decoded_samples = frame.data.len(),
            decoded_channels = frame.channels,
            peak = frame.data.iter().fold(0.0_f32, |a, s| a.max(s.abs())),
            "Inbound audio frame decoded"
        );
        if track.decoded.is_multiple_of(100) {
            tracing::debug!(
                mid,
                count = track.decoded,
                opus_len = packet.len(),
                decoded_samples = frame.data.len(),
                decoded_sample_rate = frame.sample_rate,
                decoded_channels = frame.channels,
                player_available = player.is_some(),
                "Decoded inbound Opus audio frame"
            );
        }
        photon_media::voice_tap::offer(speaker, &frame);
        if let Some(player) = player {
            track.shape(&mut frame, heard);
            // One id per track of any connection, so the mixer plays this track's frames one
            // after another while summing it with the others' -- see `AudioSink::play`.
            let id = format!("{}-{mid}", self.connection);
            let dry = self.dry.entry(mid.to_owned()).or_default();
            player.play_at_depth(&id, frame, arrival.depth, &dry.counter);
        }
        true
    }
}

/// A video packet on its way to the decode thread.
struct VideoPacket {
    mid: String,
    /// Which sender the mid belongs to: [`InboundVideo::senders`].
    sender: u64,
    codec: VideoCodec,
    data: PlaintextMedia,
    /// Whose it is, looked up when it arrived for the same reason as the slot.
    stream: Option<Stream>,
    /// Where the picture goes. Looked up when the packet arrived, so that a mid given to
    /// somebody else meanwhile does not show this sender's picture as theirs.
    slot: Option<FrameSlot>,
}

/// Everyone's video: the near ends of the queues to the decode threads, which end when this is
/// dropped. Each mid has a thread, so that nobody waits for a picture that is slow to decode.
pub struct InboundVideo {
    worker: VideoWorker,
    /// By mid, and at most [`VIDEO_TRACKS`].
    queues: HashMap<String, VideoQueue>,
    router: Arc<RemoteVideoRouter>,
    needs: Arc<KeyframeNeeds>,
    /// Which announcement of each mid this is, counted over all of them. The SFU reuses mids,
    /// and the next sender must not be decoded against the last one's pictures.
    senders: HashMap<String, u64>,
    announced: u64,
    /// The mid each stream is decoded from.
    newest: HashMap<Stream, String>,
    /// Mids that lost a packet to a full queue. What follows builds on it, so nothing more is
    /// queued until a keyframe.
    behind: HashSet<String>,
}

/// The near end of the queue to one decode thread.
struct VideoQueue {
    packets: SyncSender<VideoPacket>,
    used: Instant,
}

impl VideoQueue {
    fn is_idle(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.used) >= IDLE
    }
}

impl InboundVideo {
    pub fn new(
        decoders: Arc<dyn RemoteDecoders>,
        router: Arc<RemoteVideoRouter>,
        subscriptions: ShareSubscriptions,
        needs: Arc<KeyframeNeeds>,
    ) -> Self {
        Self {
            worker: VideoWorker {
                decoders,
                router: Arc::clone(&router),
                subscriptions,
                needs: Arc::clone(&needs),
                track: None,
                watch: DecodeWatch::default(),
            },
            queues: HashMap::new(),
            router,
            needs,
            senders: HashMap::new(),
            announced: 0,
            newest: HashMap::new(),
            behind: HashSet::new(),
        }
    }

    /// The queue to the decode thread of `mid`, started now if need be. `None` when no more
    /// can be decoded at once.
    fn queue(&mut self, mid: &str, now: Instant) -> std::io::Result<Option<&mut VideoQueue>> {
        if !self.queues.contains_key(mid) && self.queues.len() >= VIDEO_TRACKS {
            // Mids of people who left keep theirs until it is wanted, and so do cameras that
            // nobody can see.
            let idle = self
                .queues
                .iter()
                .filter(|(mid, queue)| queue.is_idle(now) || self.router.holds_back(mid))
                .min_by_key(|(_, queue)| queue.used)
                .map(|(mid, _)| mid.clone());
            let Some(idle) = idle else {
                return Ok(None);
            };
            self.queues.remove(&idle);
        }
        match self.queues.entry(mid.to_owned()) {
            Entry::Occupied(queue) => Ok(Some(queue.into_mut())),
            Entry::Vacant(place) => {
                let (sender, packets) = sync_channel(VIDEO_QUEUE);
                let worker = self.worker.another();
                let span = tracing::Span::current();
                std::thread::Builder::new()
                    .name("photon-video-in".to_owned())
                    .spawn(move || {
                        let _entered = span.enter();
                        worker.run(&packets);
                    })?;
                Ok(Some(place.insert(VideoQueue {
                    packets: sender,
                    used: now,
                })))
            }
        }
    }

    /// `mid` was announced, and what comes on it next is a new sender's.
    pub fn forget(&mut self, mid: &str) {
        self.announced = self.announced.saturating_add(1);
        self.senders.insert(mid.to_owned(), self.announced);
        self.behind.remove(mid);
    }

    /// Which sender `mid` belongs to now.
    fn sender(&mut self, mid: &str) -> u64 {
        if let Some(&sender) = self.senders.get(mid) {
            return sender;
        }
        self.forget(mid);
        self.announced
    }

    /// Whether `mid` is what `stream` is decoded from. A device shows one picture for each
    /// source, so of several tracks only the one announced last is, as long as it sends
    /// anything.
    fn is_newest(&mut self, stream: &Stream, mid: &str, sender: u64, now: Instant) -> bool {
        let Some(other) = self.newest.get(stream) else {
            self.newest.insert(stream.clone(), mid.to_owned());
            return true;
        };
        if other == mid {
            return true;
        }
        let sends = self
            .queues
            .get(other)
            .is_some_and(|queue| !queue.is_idle(now));
        if sends && self.senders.get(other).is_some_and(|&other| other > sender) {
            return false;
        }
        // Unless the other mid carries somebody else by now.
        if self.router.stream_of(other).as_ref() == Some(stream) {
            self.queues.remove(other);
        }
        self.newest.insert(stream.clone(), mid.to_owned());
        true
    }

    /// Queue one packet for decoding. Never waits.
    pub fn show(&mut self, mid: String, codec: VideoCodec, data: PlaintextMedia) {
        self.show_at(mid, codec, data, Instant::now());
    }

    fn show_at(&mut self, mid: String, codec: VideoCodec, data: PlaintextMedia, now: Instant) {
        if self.behind.contains(&mid) {
            if !is_keyframe(codec, data.as_bytes()) {
                self.router.count_inbound(&mid, true, false);
                return;
            }
            self.behind.remove(&mid);
        }
        let sender = self.sender(&mid);
        let stream = self.router.stream_of(&mid);
        if let Some(stream) = &stream
            && !self.is_newest(stream, &mid, sender, now)
        {
            self.router.count_inbound(&mid, true, false);
            return;
        }
        let packet = VideoPacket {
            sender,
            codec,
            data,
            stream,
            slot: self.router.slot_for_mid(&mid),
            mid,
        };
        let queue = match self.queue(&packet.mid, now) {
            Ok(Some(queue)) => queue,
            Ok(None) => {
                tracing::debug!(mid = packet.mid, "too many video tracks to decode this one");
                self.router.count_inbound(&packet.mid, true, false);
                return;
            }
            Err(error) => {
                // Tried again at the next packet.
                tracing::error!(mid = packet.mid, %error, "no thread to decode a video track on");
                self.router.count_inbound(&packet.mid, true, false);
                return;
            }
        };
        queue.used = now;
        if let Err(TrySendError::Full(packet) | TrySendError::Disconnected(packet)) =
            queue.packets.try_send(packet)
        {
            tracing::warn!(
                mid = packet.mid,
                "the video decoder is behind; dropping this track until its next keyframe"
            );
            self.router.count_inbound(&packet.mid, true, false);
            self.needs.decode_failed(&packet.mid);
            self.behind.insert(packet.mid);
        }
    }
}

struct VideoTrack {
    sender: u64,
    codec: VideoCodec,
    /// `None` when there is no decoder for the codec.
    decoder: Option<Box<dyn RemoteVideoDecoder>>,
    shown: u64,
    failed: u64,
}

/// What one packet came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Picture,
    /// Taken, but it completed no picture.
    Nothing,
    /// Refused, which a new keyframe from the sender can put right unless the track is
    /// paused.
    Refused {
        paused: Option<Pause>,
    },
    /// There is no decoder for the codec, and no keyframe helps.
    NoDecoder,
}

/// The decode thread of one mid.
struct VideoWorker {
    decoders: Arc<dyn RemoteDecoders>,
    router: Arc<RemoteVideoRouter>,
    subscriptions: ShareSubscriptions,
    needs: Arc<KeyframeNeeds>,
    track: Option<VideoTrack>,
    watch: DecodeWatch,
}

impl VideoWorker {
    /// One for another mid.
    fn another(&self) -> Self {
        Self {
            decoders: Arc::clone(&self.decoders),
            router: Arc::clone(&self.router),
            subscriptions: self.subscriptions.clone(),
            needs: Arc::clone(&self.needs),
            track: None,
            watch: DecodeWatch::default(),
        }
    }

    fn run(mut self, packets: &Receiver<VideoPacket>) {
        while let Ok(packet) = packets.recv() {
            let outcome = self.decode(&packet);
            if let Outcome::Refused {
                paused: Some(pause),
            } = outcome
            {
                self.subscriptions.pause(packet.stream.clone(), pause);
            }
            let decoded = outcome == Outcome::Picture;
            self.router.count_inbound(&packet.mid, true, decoded);
            self.watch.outcome(
                &self.needs,
                &packet.mid,
                decoded,
                outcome == Outcome::Refused { paused: None },
                || is_keyframe(packet.codec, packet.data.as_bytes()),
            );
        }
    }

    /// The decoder state for a packet, new if the sender or the codec is: a decoder built
    /// for another codec silently decodes nothing.
    fn track(&mut self, packet: &VideoPacket) -> Option<&mut VideoTrack> {
        let known = self
            .track
            .as_ref()
            .is_some_and(|track| track.sender == packet.sender && track.codec == packet.codec);
        if !known {
            self.watch.forget(&packet.mid);
            let name = packet.stream.as_ref().map(Stream::to_string);
            let decoder = self
                .decoders
                .video(packet.codec, name.as_deref())
                .inspect_err(|error| {
                    let (mid, codec) = (&packet.mid, packet.codec);
                    tracing::warn!(mid, ?codec, %error, "a remote video track cannot be shown");
                })
                .ok();
            self.track = Some(VideoTrack {
                sender: packet.sender,
                codec: packet.codec,
                decoder,
                shown: 0,
                failed: 0,
            });
        }
        self.track.as_mut()
    }

    /// Decode one packet into the slot the GUI draws from.
    ///
    /// Pictures and failures are both counted and logged, throttled, so that the log can
    /// tell a decoder that fails on every packet from a track nobody is publishing on.
    fn decode(&mut self, packet: &VideoPacket) -> Outcome {
        let Some(track) = self.track(packet) else {
            return Outcome::NoDecoder;
        };
        let Some(decoder) = track.decoder.as_mut() else {
            return Outcome::NoDecoder;
        };
        // Asked before decoding: a slot whose GUI refused a GPU frame gets pixels from then
        // on, and a decoder lends its picture only to a slot that takes it.
        let on_gpu = packet
            .slot
            .as_ref()
            .is_some_and(FrameSlot::takes_gpu_frames);
        match decoder.decode(&packet.data, on_gpu) {
            Ok(Some(frame)) => {
                track.shown = track.shown.saturating_add(1);
                // About once a second at 30 fps: often enough to read a rate from.
                if track.shown.is_multiple_of(30) {
                    tracing::debug!(
                        mid = packet.mid,
                        codec = ?packet.codec,
                        frames_decoded = track.shown,
                        decode_failures = track.failed,
                        "Inbound video frame decoded"
                    );
                }
                match (&packet.slot, frame) {
                    (Some(slot), SlotFrame::Picture(picture)) => slot.put(picture),
                    (Some(slot), SlotFrame::Gpu(lease)) => slot.put_gpu(lease),
                    (None, _) => {}
                }
                Outcome::Picture
            }
            Ok(None) => Outcome::Nothing,
            Err(error) => {
                let paused = decoder.paused();
                track.failed = track.failed.saturating_add(1);
                if track.failed == 1 || track.failed.is_multiple_of(VIDEO_FAILURE_REPORT_EVERY) {
                    tracing::warn!(
                        mid = packet.mid,
                        codec = ?packet.codec,
                        frames_decoded = track.shown,
                        decode_failures = track.failed,
                        %error,
                        "Failed to decode inbound video frame, dropping"
                    );
                }
                Outcome::Refused { paused }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Mutex;
    use std::sync::mpsc::{Sender, channel};

    use livekit_protocol::ParticipantInfo;
    use livekit_protocol::TrackInfo;
    use photon_codec::RemoteDecodeError;
    use photon_platform::call_media::CameraView;

    use super::*;
    use crate::livekit::voice_seats::SEATS;

    const SOON: Duration = Duration::from_secs(10);

    /// Decoders that report every packet with the number of the decoder it went to, and take
    /// packets only as `allow` lets them.
    struct Watched {
        made: Mutex<u32>,
        seen: Sender<(u32, Vec<u8>)>,
        allow: Option<Arc<Mutex<Receiver<()>>>>,
    }

    struct WatchedTrack {
        number: u32,
        seen: Sender<(u32, Vec<u8>)>,
        allow: Option<Arc<Mutex<Receiver<()>>>>,
    }

    impl Watched {
        fn track(&self) -> WatchedTrack {
            let mut made = self.made.lock().unwrap();
            *made = made.saturating_add(1);
            WatchedTrack {
                number: *made,
                seen: self.seen.clone(),
                allow: self.allow.clone(),
            }
        }
    }

    impl WatchedTrack {
        fn see(&self, packet: &PlaintextMedia) {
            if let Some(allow) = &self.allow
                && packet.as_bytes().get(1) != Some(&AT_ONCE)
            {
                let _ = allow.lock().unwrap().recv();
            }
            let _ = self.seen.send((self.number, packet.as_bytes().to_vec()));
        }
    }

    impl RemoteDecoders for Watched {
        fn video(
            &self,
            codec: VideoCodec,
            _: Option<&str>,
        ) -> Result<Box<dyn RemoteVideoDecoder>, RemoteDecodeError> {
            if codec == VideoCodec::Av1 {
                return Err(RemoteDecodeError::new("no AV1 here"));
            }
            Ok(Box::new(self.track()))
        }

        fn audio(&self, _: Option<&str>) -> Result<Box<dyn RemoteAudioDecoder>, RemoteDecodeError> {
            Ok(Box::new(self.track()))
        }
    }

    /// Begins what is seen in place of a lost packet.
    const LOST: u8 = 77;

    /// A packet of which the second byte is 1 is refused.
    fn refused(packet: &PlaintextMedia) -> Result<(), RemoteDecodeError> {
        if packet.as_bytes().get(1) == Some(&1) {
            return Err(RemoteDecodeError::new("refused"));
        }
        Ok(())
    }

    impl RemoteVideoDecoder for WatchedTrack {
        fn decode(
            &mut self,
            packet: &PlaintextMedia,
            _: bool,
        ) -> Result<Option<SlotFrame>, RemoteDecodeError> {
            self.see(packet);
            refused(packet).map(|()| None)
        }
    }

    impl RemoteAudioDecoder for WatchedTrack {
        fn decode(&mut self, packet: &PlaintextMedia) -> Result<AudioFrame, RemoteDecodeError> {
            self.see(packet);
            refused(packet).map(|()| AudioFrame {
                sample_rate: 48_000,
                channels: 2,
                data: vec![0.0; 1920],
                timestamp_us: 0,
            })
        }

        /// Stands in for each lost packet with one that holds only its number.
        fn decode_after_loss(
            &mut self,
            packet: &PlaintextMedia,
            lost: u8,
        ) -> Result<AudioFrame, RemoteDecodeError> {
            for missing in 0..lost {
                let _ = self.seen.send((self.number, vec![LOST, missing]));
            }
            RemoteAudioDecoder::decode(self, packet)
        }
    }

    type Seen = Receiver<(u32, Vec<u8>)>;

    fn watched(allow: Option<Receiver<()>>) -> (Arc<Watched>, Seen) {
        let (seen, record) = channel();
        let decoders = Watched {
            made: Mutex::new(0),
            seen,
            allow: allow.map(|allow| Arc::new(Mutex::new(allow))),
        };
        (Arc::new(decoders), record)
    }

    /// Subscriptions of nobody.
    fn subscriptions() -> ShareSubscriptions {
        ShareSubscriptions::for_test(Arc::default()).0
    }

    fn video(decoders: Arc<Watched>) -> (InboundVideo, Arc<KeyframeNeeds>) {
        let needs = Arc::new(KeyframeNeeds::default());
        let router = Arc::new(RemoteVideoRouter::default());
        let video = InboundVideo::new(decoders, router, subscriptions(), Arc::clone(&needs));
        (video, needs)
    }

    fn packet(bytes: &[u8]) -> PlaintextMedia {
        PlaintextMedia::from_decrypted(bytes.to_vec())
    }

    /// As the second byte: decoded without waiting to be allowed.
    const AT_ONCE: u8 = 5;

    const IN_A_ROW: Arrival = Arrival {
        lost: 0,
        depth: Duration::ZERO,
        after_pause: false,
    };

    const AS_SENT: Heard = Heard {
        even: false,
        gain: 1.0,
        place: 0.0,
        speaks: None,
    };

    #[test]
    fn a_track_is_heard_at_its_volume_and_from_its_place() {
        let (decoders, _seen) = watched(None);
        let mut track = AudioTrack {
            decoder: decoders.audio(None).unwrap(),
            leveller: Leveller::default(),
            panner: Panner::default(),
            decoded: 0,
            failed: 0,
        };
        let heard = Heard {
            gain: 0.5,
            place: -1.0,
            ..AS_SENT
        };
        let frame = |channels| AudioFrame {
            sample_rate: 48_000,
            channels,
            data: vec![1.0; 4],
            timestamp_us: 0,
        };
        let mut stereo = frame(2);
        track.shape(&mut stereo, heard);
        assert_eq!(stereo.data, [0.5, 0.125, 0.5, 0.125]);
        let mut mono = frame(1);
        track.shape(&mut mono, heard);
        assert_eq!(mono.data, [0.5; 4]);
    }

    /// VP8 calls an even first byte a keyframe.
    const KEYFRAME: u8 = 0;
    const DELTA: u8 = 1;

    /// One person's video may be slow to decode.
    #[test]
    fn nobody_waits_for_somebody_elses_video() {
        let (allow, allowed) = channel();
        let (decoders, seen) = watched(Some(allowed));
        let (mut video, _) = video(decoders);
        let mut show = |mid: &str, bytes: &[u8]| {
            video.show(mid.to_owned(), VideoCodec::Vp8, packet(bytes));
        };
        show("3", &[KEYFRAME]);
        show("4", &[KEYFRAME, AT_ONCE]);
        assert_eq!(seen.recv_timeout(SOON).unwrap().1, [KEYFRAME, AT_ONCE]);
        drop(allow);
        assert_eq!(seen.recv_timeout(SOON).unwrap().1, [KEYFRAME]);
    }

    /// Two cameras from one device are one picture: the one announced last, unless it stops.
    #[test]
    fn of_two_tracks_of_one_stream_the_last_is_decoded() {
        let router = Arc::new(RemoteVideoRouter::default());
        two_tracks(&router);
        let (decoders, seen) = watched(None);
        let needs = Arc::new(KeyframeNeeds::default());
        let mut video = InboundVideo::new(decoders, router, subscriptions(), needs);
        video.forget("0");
        video.forget("1");
        let start = Instant::now();
        let mut show = |mid: &str, number: u8, at: Instant| {
            let packet = packet(&[KEYFRAME, 8, number]);
            video.show_at(mid.to_owned(), VideoCodec::Vp8, packet, at);
        };
        show("0", 0, start);
        assert_eq!(seen.recv_timeout(SOON).unwrap().1, [KEYFRAME, 8, 0]);
        show("1", 1, start);
        show("0", 2, start);
        show("1", 3, start);
        assert_eq!(seen.recv_timeout(SOON).unwrap().1, [KEYFRAME, 8, 1]);
        assert_eq!(seen.recv_timeout(SOON).unwrap().1, [KEYFRAME, 8, 3]);
        show("0", 4, start.checked_add(IDLE).unwrap());
        assert_eq!(seen.recv_timeout(SOON).unwrap().1, [KEYFRAME, 8, 4]);
    }

    #[test]
    fn only_so_many_tracks_are_decoded_and_idle_ones_make_room() {
        let (decoders, seen) = watched(None);
        let (mut video, _) = video(decoders);
        let start = Instant::now();
        let mut show = |mid: usize, at: Instant| {
            video.show_at(mid.to_string(), VideoCodec::Vp8, packet(&[KEYFRAME]), at);
            seen.recv_timeout(Duration::from_millis(200)).is_ok()
        };
        for mid in 0..VIDEO_TRACKS {
            assert!(show(mid, start));
        }
        assert!(!show(VIDEO_TRACKS, start));
        let later = start.checked_add(IDLE).unwrap();
        assert!(show(1, later));
        assert!(show(VIDEO_TRACKS, later));
    }

    #[test]
    fn a_camera_nobody_can_see_makes_room_at_once() {
        let (decoders, seen) = watched(None);
        let (mut video, _) = video(decoders);
        let start = Instant::now();
        let router = Arc::clone(&video.router);
        router.note_participant(&ParticipantInfo {
            sid: "PA_a".to_owned(),
            identity: "@a:x:A".to_owned(),
            tracks: vec![TrackInfo {
                sid: "TR_a".to_owned(),
                source: livekit_protocol::TrackSource::Camera.into(),
                ..TrackInfo::default()
            }],
            ..ParticipantInfo::default()
        });
        router.note_mid("0", Some("PA_a|TR_a"));
        let mut show = |mid: usize| {
            video.show_at(mid.to_string(), VideoCodec::Vp8, packet(&[KEYFRAME]), start);
            seen.recv_timeout(Duration::from_millis(200)).is_ok()
        };
        for mid in 0..VIDEO_TRACKS {
            assert!(show(mid));
        }
        assert!(!show(VIDEO_TRACKS));
        router.set_camera_views(HashMap::from([("@a:x:A".to_owned(), CameraView::Hidden)]));
        assert_eq!(router.camera_setting_changes().len(), 1);
        assert!(show(VIDEO_TRACKS));
    }

    /// A mid announced again carries another sender, whose packets must not meet the last
    /// one's decoder. The other mids keep theirs.
    #[test]
    fn an_announced_mid_gets_a_new_video_decoder() {
        let (decoders, seen) = watched(None);
        let (mut video, _) = video(decoders);
        let number = |video: &mut InboundVideo, mid: &str| {
            video.show(mid.to_owned(), VideoCodec::Vp8, packet(&[KEYFRAME]));
            seen.recv_timeout(SOON).unwrap().0
        };
        assert_eq!(number(&mut video, "3"), 1);
        assert_eq!(number(&mut video, "4"), 2);
        assert_eq!(number(&mut video, "3"), 1);
        video.forget("3");
        assert_eq!(number(&mut video, "3"), 3);
        assert_eq!(number(&mut video, "4"), 2);
    }

    #[test]
    fn a_change_of_codec_gets_a_new_video_decoder() {
        let (decoders, seen) = watched(None);
        let (mut video, _) = video(decoders);
        for codec in [VideoCodec::Vp8, VideoCodec::Av1, VideoCodec::H264] {
            video.show("3".to_owned(), codec, packet(&[KEYFRAME]));
        }
        assert_eq!(seen.recv_timeout(SOON).unwrap().0, 1);
        assert_eq!(
            seen.recv_timeout(SOON).unwrap().0,
            2,
            "AV1 has none, H.264 does"
        );
    }

    /// Whoever speaks takes the seat of somebody quiet, whose decoder goes; a shared screen is
    /// always heard.
    #[test]
    fn a_speaker_past_the_seats_is_heard_in_place_of_somebody_quiet() {
        let microphone = |speaks| Heard {
            speaks: Some(speaks),
            ..AS_SENT
        };
        let start = Instant::now();
        let mut audio = InboundAudio::new(
            Arc::new(GivesUp::default()),
            ShareSubscriptions::for_test(Arc::default()).0,
        );
        for n in 0..SEATS {
            assert!(audio.makes_room(&n.to_string(), microphone(false), start));
        }
        assert!(!audio.makes_room("late", microphone(true), start));
        assert!(audio.makes_room("share", AS_SENT, start));
        let later = start.checked_add(Duration::from_secs(1)).unwrap();
        let muted_here = Heard {
            gain: 0.0,
            ..microphone(true)
        };
        for n in 0..SEATS {
            assert!(audio.makes_room(&n.to_string(), microphone(false), later));
        }
        assert!(!audio.makes_room("late", muted_here, later));
        assert!(audio.makes_room("late", microphone(true), later));
        assert!(audio.makes_room("late", microphone(false), later));
    }

    #[test]
    fn an_announced_mid_gets_a_new_audio_decoder() {
        let (decoders, seen) = watched(None);
        let mut audio = InboundAudio::new(decoders, subscriptions());
        for mid in ["3", "4"] {
            assert!(audio.play(mid, || None, (&packet(&[0]), IN_A_ROW), None, AS_SENT, || None));
        }
        audio.forget("3");
        assert!(audio.play("3", || None, (&packet(&[0]), IN_A_ROW), None, AS_SENT, || None));
        assert!(
            !audio.play("4", || None, (&packet(&[0, 1]), IN_A_ROW), None, AS_SENT, || None),
            "a refused packet"
        );
        let numbers: Vec<_> = seen.try_iter().map(|(number, _)| number).collect();
        assert_eq!(numbers, [1, 2, 3, 2]);
    }

    #[test]
    fn the_decoder_is_told_what_was_lost() {
        let (decoders, seen) = watched(None);
        let mut audio = InboundAudio::new(decoders, subscriptions());
        for lost in [0, 2] {
            assert!(audio.play("3", || None, (&packet(&[0]), Arrival { lost, ..IN_A_ROW }), None, AS_SENT, || None));
        }
        let packets: Vec<_> = seen.try_iter().map(|(_, packet)| packet).collect();
        assert_eq!(packets, [vec![0], vec![LOST, 0], vec![LOST, 1], vec![0]]);
    }

    /// The test stands in for the mixer, which counts each time it runs dry.
    #[test]
    fn running_dry_is_a_hole_only_when_the_sender_spoke_on() {
        let (sink, played) = photon_media::audio_playback::test_sink(48_000, 2);
        let mut audio = InboundAudio::new(watched(None).0, subscriptions());
        let after_pause = Arrival {
            after_pause: true,
            ..IN_A_ROW
        };
        let mut mixer = None;
        let mut next = |audio: &mut InboundAudio, arrival, ran_dry| {
            if ran_dry {
                let counter: &EventCounter = mixer.as_ref().unwrap();
                counter.record();
            }
            let hole = audio.had_hole("3", arrival);
            assert!(audio.play("3", || None, (&packet(&[0]), arrival), Some(&sink), AS_SENT, || None));
            let (_, _, notes) = played.try_recv().unwrap();
            // As the mixer does, it stays with the first one it was given.
            mixer.get_or_insert_with(|| notes.underruns.unwrap());
            hole
        };
        assert!(!next(&mut audio, IN_A_ROW, false), "the first packet");
        assert!(next(&mut audio, IN_A_ROW, true), "ran dry in the middle of speech");
        assert!(!next(&mut audio, IN_A_ROW, false), "the same hole is not counted again");
        assert!(!next(&mut audio, after_pause, true), "a pause");
        audio.forget("3");
        assert!(!next(&mut audio, IN_A_ROW, true), "another sender");
        assert!(next(&mut audio, IN_A_ROW, true), "ran dry on the other sender");
    }

    /// Each server numbers its tracks itself, so two people heard through two of them can have
    /// the same mid, and all of it goes to the one output.
    #[test]
    fn the_same_mid_on_two_servers_is_two_tracks_to_the_output() {
        let (sink, played) = photon_media::audio_playback::test_sink(48_000, 2);
        let mut servers = [(); 2].map(|()| InboundAudio::new(watched(None).0, subscriptions()));
        for _ in 0..2 {
            for audio in &mut servers {
                assert!(audio.play("1", || None, (&packet(&[0]), IN_A_ROW), Some(&sink), AS_SENT, || None));
            }
        }
        let tracks: Vec<_> = played.try_iter().map(|(track, ..)| track).collect();
        let [first, second, first_again, second_again]: [String; 4] = tracks.try_into().unwrap();
        assert_ne!(first, second);
        assert_eq!(first, first_again);
        assert_eq!(second, second_again);
    }

    /// Whoever sends more than the decoder can take loses pictures, not the call.
    #[test]
    fn a_full_queue_drops_a_track_until_its_next_keyframe_and_asks_for_one() {
        let (allow, allowed) = channel();
        let (decoders, seen) = watched(Some(allowed));
        let (mut video, needs) = video(decoders);
        let mut show = |bytes: &[u8]| video.show("3".to_owned(), VideoCodec::Vp8, packet(bytes));

        // One is in the decoder at most, so this is one more than fits.
        for _ in 0..=VIDEO_QUEUE.saturating_add(1) {
            show(&[DELTA]);
        }
        assert!(needs.needs_keyframe("3"));

        drop(allow);
        for _ in 0..VIDEO_QUEUE {
            seen.recv_timeout(SOON).unwrap();
        }
        while seen.recv_timeout(Duration::from_millis(100)).is_ok() {}
        show(&[DELTA, 7]);
        show(&[KEYFRAME, 8]);
        show(&[DELTA, 9]);
        assert_eq!(seen.recv_timeout(SOON).unwrap().1, [KEYFRAME, 8]);
        assert_eq!(seen.recv_timeout(SOON).unwrap().1, [DELTA, 9]);
    }

    /// Refuses everything, and is paused from the first packet on.
    struct GivenUp(Pause);

    /// Makes those, and keeps the names of the streams they are for.
    #[derive(Default)]
    struct GivesUp(Mutex<Vec<String>>);

    impl GivesUp {
        fn track(&self, stream: Option<&str>) -> GivenUp {
            let name = stream.unwrap_or("nobody").to_owned();
            self.0.lock().unwrap().push(name);
            GivenUp(Pause { retry_at: None })
        }
    }

    impl RemoteDecoders for GivesUp {
        fn video(
            &self,
            _: VideoCodec,
            stream: Option<&str>,
        ) -> Result<Box<dyn RemoteVideoDecoder>, RemoteDecodeError> {
            Ok(Box::new(self.track(stream)))
        }

        fn audio(
            &self,
            stream: Option<&str>,
        ) -> Result<Box<dyn RemoteAudioDecoder>, RemoteDecodeError> {
            Ok(Box::new(self.track(stream)))
        }
    }

    impl RemoteVideoDecoder for GivenUp {
        fn decode(
            &mut self,
            _: &PlaintextMedia,
            _: bool,
        ) -> Result<Option<SlotFrame>, RemoteDecodeError> {
            Err(RemoteDecodeError::new("paused"))
        }

        fn paused(&self) -> Option<Pause> {
            Some(self.0)
        }
    }

    impl RemoteAudioDecoder for GivenUp {
        fn decode(&mut self, _: &PlaintextMedia) -> Result<AudioFrame, RemoteDecodeError> {
            Err(RemoteDecodeError::new("paused"))
        }

        fn paused(&self) -> Option<Pause> {
            Some(self.0)
        }
    }

    /// Mids "0" and "1", both the camera of one device.
    fn two_tracks(router: &RemoteVideoRouter) {
        use livekit_protocol::{ParticipantInfo, TrackInfo, TrackSource};

        let camera = |sid: &str| TrackInfo {
            sid: sid.to_owned(),
            source: TrackSource::Camera.into(),
            ..TrackInfo::default()
        };
        router.note_participant(&ParticipantInfo {
            sid: "PA_a".to_owned(),
            identity: "@a:x:A".to_owned(),
            tracks: vec![camera("TR_0"), camera("TR_1")],
            ..ParticipantInfo::default()
        });
        router.note_mid("0", Some("PA_a|TR_0"));
        router.note_mid("1", Some("PA_a|TR_1"));
    }

    /// What the decoder gives up on is not received any more, sound or picture.
    #[test]
    fn a_paused_stream_is_unsubscribed_from() {
        use livekit_protocol::signal_request::Message;
        use livekit_protocol::{ParticipantInfo, TrackInfo, TrackSource};

        let router = Arc::new(RemoteVideoRouter::default());
        let track = |sid: &str, source: TrackSource| TrackInfo {
            sid: sid.to_owned(),
            source: source.into(),
            ..TrackInfo::default()
        };
        router.note_participant(&ParticipantInfo {
            sid: "PA_a".to_owned(),
            identity: "@a:x:A".to_owned(),
            tracks: vec![
                track("TR_c", TrackSource::Camera),
                track("TR_m", TrackSource::Microphone),
            ],
            ..ParticipantInfo::default()
        });
        router.note_mid("0", Some("PA_a|TR_c"));
        router.note_mid("1", Some("PA_a|TR_m"));
        let (subscriptions, mut sent) = ShareSubscriptions::for_test(Arc::clone(&router));
        let decoders = Arc::new(GivesUp::default());
        let mut dropped = |track: &str| {
            let request = sent.blocking_recv().unwrap().message;
            assert!(
                matches!(&request, Some(Message::Subscription(update))
                    if !update.subscribe && update.track_sids == [track]),
                "{request:?}"
            );
        };

        let mut audio = InboundAudio::new(decoders.clone(), subscriptions.clone());
        for _ in 0..2 {
            audio.play(
                "1",
                || router.stream_of("1"),
                (&packet(&[0]), IN_A_ROW),
                None,
                AS_SENT,
                || None,
            );
        }
        dropped("TR_m");
        let needs = Arc::new(KeyframeNeeds::default());
        let mut video =
            InboundVideo::new(decoders.clone(), Arc::clone(&router), subscriptions, needs);
        for _ in 0..2 {
            video.show("0".to_owned(), VideoCodec::Vp8, packet(&[KEYFRAME]));
        }
        dropped("TR_c");
        let names = std::mem::take(&mut *decoders.0.lock().unwrap());
        assert_eq!(names, ["Microphone of @a:x:A", "Camera of @a:x:A"]);
    }

    #[test]
    fn a_refused_keyframe_asks_for_another() {
        let (decoders, seen) = watched(None);
        let (mut video, needs) = video(decoders);
        needs.frame("3", true, true, Instant::now());
        assert!(!needs.needs_keyframe("3"));

        video.show("3".to_owned(), VideoCodec::Vp8, packet(&[KEYFRAME, 1]));
        // The second is seen only once the first is dealt with.
        video.show("3".to_owned(), VideoCodec::Vp8, packet(&[DELTA]));
        seen.recv_timeout(SOON).unwrap();
        seen.recv_timeout(SOON).unwrap();
        assert!(needs.needs_keyframe("3"));
    }
}

#[cfg(test)]
// The gains and samples are powers of two, so the products are exact.
#[allow(clippy::float_cmp)]
mod gain_tests {
    use super::apply_gain;

    #[test]
    fn gain_scales_every_sample() {
        let mut samples = [0.5, -0.25, 0.0];
        apply_gain(&mut samples, 2.0);
        assert_eq!(samples, [1.0, -0.5, 0.0]);
    }

    #[test]
    fn unit_gain_leaves_samples_exact() {
        let mut samples = [0.123_456_79, -0.987_654_3];
        apply_gain(&mut samples, 1.0);
        assert_eq!(samples, [0.123_456_79, -0.987_654_3]);
    }

    #[test]
    fn zero_gain_silences() {
        let mut samples = [0.5, -0.5];
        apply_gain(&mut samples, 0.0);
        assert_eq!(samples, [0.0, 0.0]);
    }
}
