//! Photon's side of the decoder children: hands packets over, checks every answer, and keeps
//! one stream's crashes from becoming everyone's.
//!
//! All tracks of a kind start in one shared child. What happens to a stream whose packets
//! crash it (spec 010, "Failure and recovery"):
//!
//! 1. The child is started again after a pause that grows with each crash.
//! 2. After [`CRASHES`] crashes in [`WINDOW`] the track gets a child of its own, so the others
//!    stop restarting with it.
//! 3. After as many there, the track is paused. It is tried again after a wait that grows
//!    ([`RETRY_WAITS`]), and one more crash pauses it again.
//!
//! A track that takes far more than its share of the time goes the same way: to a child of its
//! own, where nobody waits for it, and then to a pause.
//!
//! A child that sends something it cannot have meant is taken for one an attacker controls.
//! Which track did it is not known while several share it, so each gets a child of its own;
//! a track that does it alone is refused for good.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use photon_platform::DecoderStats;
use photon_types::I420Frame;
use photon_types::dmabuf::{DmaBufLease, LeaseReturns};
use thiserror::Error;

use crate::link::{
    ChildEnd, DecoderLink, DecoderSandbox, LentError, LinkError, SpawnError, Started,
};
use crate::spent::Spent;
use crate::tally::Tally;
use crate::wire::{
    MAX_SAMPLES, MediaKind, Refusal, Reply, Request, TrackCodec, WireError, picture_bytes,
};

/// Crashes against one track, within [`WINDOW`], before it moves a step down.
pub const CRASHES: usize = 3;
/// How long a crash counts.
pub const WINDOW: Duration = Duration::from_mins(1);
/// How long a paused track waits before each new try; the last one repeats.
pub const RETRY_WAITS: [Duration; 4] = [
    Duration::from_secs(30),
    Duration::from_mins(2),
    Duration::from_mins(5),
    Duration::from_mins(10),
];
const FIRST_RESTART_WAIT: Duration = Duration::from_millis(100);
const LONGEST_RESTART_WAIT: Duration = Duration::from_secs(5);

/// How long a child may take over one packet. Decoding takes a few milliseconds; a child that
/// needs this long is stuck.
const fn patience(kind: MediaKind) -> Duration {
    match kind {
        // Everyone's sound waits behind this one packet.
        MediaKind::Audio => Duration::from_millis(500),
        MediaKind::Video | MediaKind::VideoOnCard => Duration::from_secs(2),
    }
}

/// What a packet decoded to.
#[derive(Debug)]
pub enum Output {
    Picture(I420Frame),
    /// A picture still in the card's memory, which goes back to the child when dropped.
    Lent(DmaBufLease),
    /// Interleaved stereo: of 48 kHz, or at the rate a file's own sound has.
    Samples(Vec<f32>),
    /// The packet was taken and completed nothing.
    Nothing,
}

/// An answer that cannot be true, or that nobody asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum MalformedAnswer {
    #[error(transparent)]
    Message(#[from] WireError),
    #[error("it answers a question that was not asked")]
    Unasked,
    #[error("the picture is impossible or does not fit the shared buffer")]
    Picture,
    #[error("the picture it lends is not one: {0}")]
    Lent(LentError),
    #[error("the samples are impossible or do not fit the shared buffer")]
    Samples,
}

/// Why a child had to be stopped or had stopped.
#[derive(Debug, Error)]
pub enum CrashCause {
    #[error("the decoder child {0}")]
    Ended(ChildEnd),
    #[error("the decoder child did not answer in time")]
    Stuck,
    #[error("the decoder child sent an answer it cannot have meant")]
    Malformed(#[from] MalformedAnswer),
    #[error("the line to the decoder child failed")]
    Line(#[source] std::io::Error),
}

/// Why a packet was not decoded.
#[derive(Debug, Error)]
pub enum SandboxError {
    #[error("no confined decoder child could be started")]
    Spawn(#[from] SpawnError),
    #[error("the decoder child crashed on this packet")]
    Crashed(#[from] CrashCause),
    #[error("the decoder child crashed and is about to be started again")]
    Restarting,
    #[error("the decoder is new and has not seen a keyframe yet")]
    AwaitingKeyframe,
    #[error("the stream is paused because it kept crashing the decoder")]
    Paused,
    #[error("the decoder refused the packet: {0:?}")]
    Refused(Refusal),
    #[error("a packet of {len} bytes is larger than any this decodes")]
    PacketTooLarge { len: usize },
}

/// Where a track is on the way down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackState {
    /// In the child it shares with the others.
    Shared,
    /// In a child of its own.
    Alone,
    /// Not decoded until a retry is due. `None`: not again.
    Paused { retry_at: Option<Instant> },
}

/// One child, or the wait for the next.
#[derive(Default)]
struct Slot {
    link: Option<Box<dyn DecoderLink>>,
    /// Counts children, so a track can tell that its decoder went with an earlier one.
    generation: u64,
    seq: u32,
    /// Failures without [`WINDOW`] of quiet in between, for the wait before a restart.
    failures: u32,
    failed_at: Option<Instant>,
}

impl Slot {
    /// How long after its last failure a new child may start.
    fn restart_wait(&self) -> Duration {
        let doublings = self.failures.saturating_sub(1).min(16);
        FIRST_RESTART_WAIT
            .saturating_mul(1_u32.checked_shl(doublings).unwrap_or(u32::MAX))
            .min(LONGEST_RESTART_WAIT)
    }

    fn note_failure(&mut self, now: Instant) {
        let quiet = self
            .failed_at
            .is_none_or(|at| now.saturating_duration_since(at) >= WINDOW);
        self.failures = if quiet {
            1
        } else {
            self.failures.saturating_add(1)
        };
        self.failed_at = Some(now);
    }

    /// A running child, started now if need be.
    fn running(
        &mut self,
        sandbox: &dyn DecoderSandbox,
        kind: MediaKind,
        now: Instant,
        tally: &Tally,
    ) -> Result<&mut Box<dyn DecoderLink>, SandboxError> {
        if self.link.is_none() {
            let waited = self
                .failed_at
                .is_none_or(|at| now.saturating_duration_since(at) >= self.restart_wait());
            if !waited {
                return Err(SandboxError::Restarting);
            }
            match sandbox.spawn(kind) {
                Ok(Started { link, layers }) => {
                    self.generation = self.generation.saturating_add(1);
                    tally.started(layers);
                    tracing::info!(
                        ?kind,
                        ?layers,
                        failures = self.failures,
                        "decoder child ready"
                    );
                    self.link = Some(link);
                }
                Err(error) => {
                    self.note_failure(now);
                    let error_line = with_causes(&error);
                    if kind == MediaKind::VideoOnCard {
                        // Ordinary on a machine without a card this knows; software takes over.
                        tracing::info!(error = error_line, "no decoder child on the graphics card");
                    } else {
                        tracing::error!(
                            ?kind,
                            failures = self.failures,
                            error = error_line,
                            "no confined decoder child; nothing is decoded"
                        );
                    }
                    return Err(error.into());
                }
            }
        }
        self.link.as_mut().ok_or(SandboxError::Restarting)
    }
}

struct Track {
    codec: TrackCodec,
    /// Whose it is, for what is remembered after it is gone: [`Host::past`].
    stream: Option<String>,
    state: TrackState,
    /// The track's own child, once it has one.
    own: Slot,
    /// The child its decoder lives in, by [`Slot::generation`].
    decoder_in: Option<u64>,
    /// Its decoder is new and has shown nothing yet.
    fresh: bool,
    /// Where pictures lent by [`Self::decoder_in`] come back.
    returns: LeaseReturns,
    crashes: VecDeque<Instant>,
    spent: Spent,
    /// Times it has been paused, for the next wait.
    pauses: usize,
    /// When its latest retry began, until it has lasted [`WINDOW`]. One crash before that
    /// pauses it again.
    on_trial: Option<Instant>,
}

impl Track {
    fn new(codec: TrackCodec) -> Self {
        Self {
            codec,
            stream: None,
            state: TrackState::Shared,
            own: Slot::default(),
            decoder_in: None,
            fresh: false,
            returns: LeaseReturns::default(),
            crashes: VecDeque::new(),
            spent: Spent::default(),
            pauses: 0,
            on_trial: None,
        }
    }

    /// Hand what is held against this track to the next one of the same stream. The decoder
    /// and the child stay here.
    fn hand_over(&mut self) -> Self {
        Self {
            stream: self.stream.take(),
            state: self.state,
            own: Slot {
                failures: self.own.failures,
                failed_at: self.own.failed_at,
                ..Slot::default()
            },
            crashes: std::mem::take(&mut self.crashes),
            spent: self.spent,
            pauses: self.pauses,
            on_trial: self.on_trial,
            ..Self::new(self.codec)
        }
    }

    /// Whether anything is held against it.
    fn has_a_past(&self) -> bool {
        self.state != TrackState::Shared || !self.crashes.is_empty() || self.spent.is_much()
    }

    fn move_alone(&mut self) {
        self.state = TrackState::Alone;
        self.own = Slot::default();
        self.decoder_in = None;
        self.crashes.clear();
        self.spent = Spent::default();
    }

    /// Count a crash that happened while this track's packet was being decoded.
    fn blame(&mut self, now: Instant, malformed: bool) {
        self.crashes.push_back(now);
        while self
            .crashes
            .front()
            .is_some_and(|&at| now.saturating_duration_since(at) >= WINDOW)
        {
            self.crashes.pop_front();
        }
        let too_many = self.crashes.len() >= CRASHES;
        match self.state {
            TrackState::Shared if malformed || too_many => self.move_alone(),
            TrackState::Alone if malformed => self.pause(None),
            TrackState::Alone if too_many || self.on_trial.is_some() => {
                self.pause_for_a_while(now);
            }
            _ => {}
        }
    }

    /// It has had far more than its share of the time.
    fn overspent(&mut self, now: Instant) {
        match self.state {
            TrackState::Shared => self.move_alone(),
            TrackState::Alone => self.pause_for_a_while(now),
            TrackState::Paused { .. } => {}
        }
    }

    fn pause_for_a_while(&mut self, now: Instant) {
        let wait = RETRY_WAITS
            .get(self.pauses)
            .or(RETRY_WAITS.last())
            .copied()
            .unwrap_or(LONGEST_RESTART_WAIT);
        self.pauses = self.pauses.saturating_add(1);
        self.pause(now.checked_add(wait));
    }

    fn pause(&mut self, retry_at: Option<Instant>) {
        self.move_alone();
        self.state = TrackState::Paused { retry_at };
    }

    /// Let a paused track try again if it is time.
    fn retry_if_due(&mut self, now: Instant) -> Result<(), SandboxError> {
        match self.state {
            TrackState::Paused { retry_at: Some(at) } if now >= at => {
                self.move_alone();
                self.on_trial = Some(now);
                Ok(())
            }
            TrackState::Paused { .. } => Err(SandboxError::Paused),
            TrackState::Shared | TrackState::Alone => Ok(()),
        }
    }

    /// After [`WINDOW`] without a crash the track is trusted as before, alone.
    fn end_trial_if_quiet(&mut self, now: Instant) {
        if self
            .on_trial
            .is_some_and(|at| now.saturating_duration_since(at) >= WINDOW)
        {
            self.on_trial = None;
            self.pauses = 0;
        }
    }
}

/// An error and everything that caused it, on one line.
fn with_causes(error: &dyn std::error::Error) -> String {
    let mut line = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        line.push_str(": ");
        line.push_str(&cause.to_string());
        source = cause.source();
    }
    line
}

type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

/// What decoding a track takes besides the track and a child.
#[derive(Clone)]
struct Kit {
    kind: MediaKind,
    sandbox: Arc<dyn DecoderSandbox>,
    clock: Clock,
    tally: Arc<Tally>,
    /// Whether a track may take only its share of the time: see [`Spent`].
    timed: bool,
}

struct Host {
    kit: Kit,
    shared: Slot,
    /// All but one that is being decoded in a child of its own just now.
    tracks: HashMap<u32, Track>,
    next_track: u32,
    /// Tracks that are gone and had something held against them, by stream: publishing again does not start over.
    past: HashMap<String, Track>,
}

impl Host {
    fn add(&mut self, codec: TrackCodec, stream: Option<&str>) -> u32 {
        // The last track of the stream may not have been dropped yet.
        let last = stream.and_then(|stream| {
            self.past.remove(stream).or_else(|| {
                self.tracks
                    .values_mut()
                    .find(|track| track.stream.as_deref() == Some(stream))
                    .map(Track::hand_over)
            })
        });
        let mut track = last.unwrap_or_else(|| Track::new(codec));
        track.codec = codec;
        track.stream = stream.map(str::to_owned);
        let id = self.next_track;
        self.next_track = id.wrapping_add(1);
        self.tracks.insert(id, track);
        id
    }

    fn retry(&mut self, stream: &str) {
        let now = (self.kit.clock)();
        let live = self
            .tracks
            .values_mut()
            .filter(|track| track.stream.as_deref() == Some(stream));
        for track in live.chain(self.past.get_mut(stream)) {
            if let TrackState::Paused { retry_at: Some(at) } = &mut track.state {
                *at = now;
            }
        }
    }

    /// Decode in the shared child, unless the track has one of its own: then it is handed
    /// out, to be decoded without holding up the others, and comes back by
    /// [`Self::check_in`].
    fn decode_or_hand_out(&mut self, id: u32, packet: &Packet<'_>) -> Decoding {
        let Some(mut track) = self.tracks.remove(&id) else {
            return Decoding::Done(Err(SandboxError::Paused));
        };
        if let Err(error) = track.retry_if_due((self.kit.clock)()) {
            self.tracks.insert(id, track);
            return Decoding::Done(Err(error));
        }
        if track.state != TrackState::Shared {
            return Decoding::Alone(Box::new(track));
        }
        let result = self.kit.decode(id, &mut track, &mut self.shared, packet);
        let lied = matches!(result, Err(SandboxError::Crashed(CrashCause::Malformed(_))));
        if lied {
            for other in self.tracks.values_mut() {
                if other.state == TrackState::Shared {
                    other.move_alone();
                }
            }
        }
        if track.state != TrackState::Shared {
            // It moved away from a child that may still be running.
            self.forget_in_shared(id);
        }
        self.tracks.insert(id, track);
        Decoding::Done(result)
    }

    /// Take back a track that was handed out.
    fn check_in(&mut self, id: u32, mut track: Track) {
        // Its stream may have been published again meanwhile. What it did counts there.
        let next = self.tracks.iter_mut().find(|(_, other)| {
            track.has_a_past()
                && other.stream.is_some()
                && other.stream == track.stream
                && !other.has_a_past()
        });
        if let Some((&next_id, next)) = next {
            let codec = next.codec;
            let stream = next.stream.take();
            *next = track.hand_over();
            next.codec = codec;
            next.stream = stream;
            // It may have begun there.
            self.forget_in_shared(next_id);
        }
        self.tracks.insert(id, track);
    }

    fn forget_in_shared(&mut self, id: u32) {
        // A child that has died is noticed at the next packet. Its decoder is gone either way.
        if let Some(link) = self.shared.link.as_mut()
            && let Err(error) = link.send(Request::Forget { track: id }, &[])
        {
            tracing::debug!(%error, track = id, "a decoder child was not told to forget a track");
        }
    }

    fn forget(&mut self, id: u32) {
        let Some(mut track) = self.tracks.remove(&id) else {
            return;
        };
        let lives_in_shared =
            track.state == TrackState::Shared && track.decoder_in == Some(self.shared.generation);
        if lives_in_shared {
            self.forget_in_shared(id);
        }
        if track.has_a_past()
            && let Some(stream) = track.stream.clone()
        {
            self.past.insert(stream, track.hand_over());
        }
        if self.tracks.is_empty() {
            // Nobody to decode for: give the memory back.
            self.shared = Slot::default();
        }
    }
}

/// A packet, whether its picture may be lent, and how many before it were lost.
struct Packet<'a> {
    bytes: &'a [u8],
    lend: bool,
    lost: u8,
}

/// What [`Host::decode_or_hand_out`] did.
enum Decoding {
    Done(Result<Output, SandboxError>),
    Alone(Box<Track>),
}

impl Kit {
    /// Decode in the track's own child.
    fn decode_alone(
        &self,
        id: u32,
        track: &mut Track,
        packet: &Packet<'_>,
    ) -> Result<Output, SandboxError> {
        let mut own = std::mem::take(&mut track.own);
        let result = self.decode(id, track, &mut own, packet);
        // A track that was paused gives its child up.
        if track.state == TrackState::Alone {
            track.own = own;
        }
        result
    }

    /// Decode in the child of `slot`, started if need be, and decide what becomes of the
    /// track.
    fn decode(
        &self,
        id: u32,
        track: &mut Track,
        slot: &mut Slot,
        packet: &Packet<'_>,
    ) -> Result<Output, SandboxError> {
        let now = (self.clock)();
        let too_large = SandboxError::PacketTooLarge {
            len: packet.bytes.len(),
        };
        let len = u32::try_from(packet.bytes.len())
            .ok()
            .filter(|&len| len <= self.kind.packet_room())
            .ok_or(too_large)?;
        track.end_trial_if_quiet(now);
        slot.running(&*self.sandbox, self.kind, now, &self.tally)?;
        if track.decoder_in != Some(slot.generation) {
            // The first decoder of a track is new too, but waiting for its first keyframe is
            // the ordinary start of a call and is asked for elsewhere.
            track.fresh = track.decoder_in.is_some() || track.state != TrackState::Shared;
            track.decoder_in = Some(slot.generation);
            // What the last child lent went with it.
            track.returns = LeaseReturns::default();
        }
        slot.seq = slot.seq.wrapping_add(1);
        let request = Request::Decode {
            seq: slot.seq,
            track: id,
            codec: track.codec,
            len,
            lend: packet.lend,
            lost: packet.lost,
        };
        let Some(link) = slot.link.as_mut() else {
            return Err(SandboxError::Restarting);
        };
        let asked_at = (self.clock)();
        let answer = hand_back(link.as_mut(), id, &track.returns).and_then(|()| {
            exchange(
                link.as_mut(),
                self.kind,
                request,
                &track.returns,
                packet.bytes,
            )
        });
        let answer = match answer {
            Ok(answer) => answer,
            Err(failure) => {
                let end = slot
                    .link
                    .take()
                    .map_or(ChildEnd::Unknown, |mut link| link.end());
                slot.note_failure((self.clock)());
                self.tally.crashed();
                return Err(self.crashed(id, track, failure, end).into());
            }
        };
        self.charge(id, track, asked_at, &answer);
        match answer {
            Answer::Refused(refusal) => Err(SandboxError::Refused(refusal)),
            Answer::Decoded(Output::Nothing) if track.fresh && self.kind.is_video() => {
                Err(SandboxError::AwaitingKeyframe)
            }
            Answer::Decoded(output) => {
                track.fresh = false;
                Ok(output)
            }
        }
    }

    /// Count the time the packet handed over at `asked_at` took.
    fn charge(&self, id: u32, track: &mut Track, asked_at: Instant, answer: &Answer) {
        let now = (self.clock)();
        let took = now.saturating_duration_since(asked_at);
        self.tally.round_trip(took);
        let picture_alone = track.state == TrackState::Alone
            && matches!(
                answer,
                Answer::Decoded(Output::Picture(_) | Output::Lent(_))
            );
        if self.timed && track.spent.add(self.kind, took, picture_alone, now) {
            let was = track.state;
            track.overspent(now);
            tracing::warn!(
                kind = ?self.kind,
                codec = ?track.codec,
                track = id,
                ?was,
                now = ?track.state,
                "a stream takes too long to decode"
            );
        }
    }

    /// The child decoding for `track` is gone. Decide what becomes of the track.
    fn crashed(&self, id: u32, track: &mut Track, failure: Failure, end: ChildEnd) -> CrashCause {
        let cause = match failure {
            Failure::Closed => CrashCause::Ended(end),
            Failure::Forbidden { call, second } => {
                CrashCause::Ended(ChildEnd::ForbiddenCallTo { call, second })
            }
            Failure::Stuck => CrashCause::Stuck,
            Failure::Malformed(why) => CrashCause::Malformed(why),
            Failure::Line(error) => CrashCause::Line(error),
        };
        let was = track.state;
        track.blame((self.clock)(), matches!(cause, CrashCause::Malformed(_)));
        tracing::error!(
            kind = ?self.kind,
            codec = ?track.codec,
            track = id,
            ?was,
            now = ?track.state,
            %end,
            cause = with_causes(&cause),
            "a decoder child crashed"
        );
        cause
    }
}

enum Answer {
    Decoded(Output),
    Refused(Refusal),
}

enum Failure {
    Closed,
    Forbidden { call: u32, second: u32 },
    Stuck,
    Malformed(MalformedAnswer),
    Line(std::io::Error),
}

impl From<LinkError> for Failure {
    fn from(error: LinkError) -> Self {
        match error {
            LinkError::Closed => Self::Closed,
            LinkError::TimedOut => Self::Stuck,
            LinkError::Malformed(why) => Self::Malformed(why.into()),
            LinkError::Io(error) => Self::Line(error),
        }
    }
}

impl From<MalformedAnswer> for Failure {
    fn from(why: MalformedAnswer) -> Self {
        Self::Malformed(why)
    }
}

/// Give the child back what it lent and nobody reads any more.
fn hand_back(
    link: &mut dyn DecoderLink,
    track: u32,
    returns: &LeaseReturns,
) -> Result<(), Failure> {
    for key in returns.returned() {
        // Always fits: the child named it in 32 bits.
        let generation = u32::try_from(key.generation).unwrap_or(u32::MAX);
        let request = Request::Return {
            track,
            generation,
            surface: key.surface,
        };
        link.send(request, &[])?;
    }
    Ok(())
}

/// Ask, wait, and check the answer against what was asked and what is possible.
fn exchange(
    link: &mut dyn DecoderLink,
    kind: MediaKind,
    request: Request,
    returns: &LeaseReturns,
    packet: &[u8],
) -> Result<Answer, Failure> {
    let Request::Decode {
        seq: asked, lend, ..
    } = request
    else {
        return Err(MalformedAnswer::Unasked.into());
    };
    link.send(request, packet)?;
    let reply = link.receive(patience(kind))?;
    match (reply, kind) {
        (Reply::Nothing { seq }, _) if seq == asked => Ok(Answer::Decoded(Output::Nothing)),
        (Reply::Refused { seq, refusal }, _) if seq == asked => Ok(Answer::Refused(refusal)),
        (
            Reply::Picture {
                seq,
                width,
                height,
                y_stride,
                uv_stride,
            },
            MediaKind::Video | MediaKind::VideoOnCard,
        ) if seq == asked => {
            let len = picture_bytes(width, height, y_stride, uv_stride, kind.output_room())
                .ok_or(MalformedAnswer::Picture)?;
            let bytes = link.output(len)?;
            let strides = usize::try_from(y_stride)
                .ok()
                .zip(usize::try_from(uv_stride).ok());
            let picture = strides.and_then(|(y_stride, uv_stride)| {
                // No time of its own, as the decoders themselves: that comes with the packet.
                I420Frame::from_padded(width, height, bytes, y_stride, uv_stride, 0)
            });
            Ok(Answer::Decoded(Output::Picture(
                picture.ok_or(MalformedAnswer::Picture)?,
            )))
        }
        (Reply::Lent { seq, picture }, MediaKind::VideoOnCard) if seq == asked && lend => {
            // The same bounds as for one in the shared buffer.
            let (width, height) = (picture.width, picture.height);
            picture_bytes(width, height, width, width.div_ceil(2), kind.output_room())
                .ok_or(MalformedAnswer::Picture)?;
            let lease = link
                .lent(&picture, returns)
                .map_err(MalformedAnswer::Lent)?;
            Ok(Answer::Decoded(Output::Lent(lease)))
        }
        (Reply::Samples { seq, samples }, MediaKind::Audio) if seq == asked => {
            let len = samples
                .checked_mul(4)
                .filter(|_| samples <= MAX_SAMPLES && samples.is_multiple_of(2))
                .ok_or(MalformedAnswer::Samples)?;
            let bytes = link.output(len)?;
            let samples: Vec<f32> = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|four| f32::from_le_bytes(*four))
                .collect();
            // One that is not a number would stay in the mixer and the loudness filters.
            if !samples.iter().all(|sample| sample.is_finite()) {
                return Err(MalformedAnswer::Samples.into());
            }
            Ok(Answer::Decoded(Output::Samples(samples)))
        }
        (Reply::Forbidden { call, second }, _) => Err(Failure::Forbidden { call, second }),
        _ => Err(MalformedAnswer::Unasked.into()),
    }
}

/// Decodes one kind of media in confined children. Clones share them.
#[derive(Clone)]
pub struct DecoderHost {
    host: Arc<Mutex<Host>>,
    kit: Kit,
}

impl DecoderHost {
    #[must_use]
    pub fn new(sandbox: Arc<dyn DecoderSandbox>, kind: MediaKind) -> Self {
        Self::with_clock(sandbox, kind, Instant::now)
    }

    /// This host for files the user plays. They are decoded as fast as it goes, to get to
    /// where playing starts, and nobody else waits for them: no track is held to a share of
    /// the time.
    #[must_use]
    pub fn for_files(mut self) -> Self {
        self.lock().kit.timed = false;
        self.kit.timed = false;
        self
    }

    /// A host that takes the time from `clock`.
    #[must_use]
    pub fn with_clock(
        sandbox: Arc<dyn DecoderSandbox>,
        kind: MediaKind,
        clock: impl Fn() -> Instant + Send + Sync + 'static,
    ) -> Self {
        let kit = Kit {
            kind,
            sandbox,
            clock: Arc::new(clock),
            tally: Arc::default(),
            timed: true,
        };
        let host = Host {
            kit: kit.clone(),
            shared: Slot::default(),
            tracks: HashMap::new(),
            next_track: 0,
            past: HashMap::new(),
        };
        Self {
            host: Arc::new(Mutex::new(host)),
            kit,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Host> {
        self.host.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A decoder for one track. The track is forgotten when it is dropped.
    ///
    /// `codec` must be of this host's kind; packets of any other are refused by the child.
    #[must_use]
    pub fn track(&self, codec: TrackCodec) -> TrackDecoder {
        self.track_of(codec, None)
    }

    /// As [`Self::track`], for the next track of `stream`: it goes on from where the last one
    /// was on the way down.
    #[must_use]
    pub fn track_of(&self, codec: TrackCodec, stream: Option<&str>) -> TrackDecoder {
        TrackDecoder {
            id: self.lock().add(codec, stream),
            host: self.clone(),
        }
    }

    /// What the children did so far. Never waits for one.
    #[must_use]
    pub fn stats(&self) -> DecoderStats {
        self.kit.tally.stats(self.kit.kind)
    }

    /// Let `stream` try again at its next packet if it is paused. One that sent what only a
    /// taken-over decoder would is not.
    pub fn retry(&self, stream: &str) {
        self.lock().retry(stream);
    }
}

/// Decodes one remote track in a confined child.
pub struct TrackDecoder {
    host: DecoderHost,
    id: u32,
}

impl TrackDecoder {
    /// Decode one packet, waiting for the child.
    ///
    /// # Errors
    ///
    /// [`SandboxError`]. None of them ends the track: go on handing it packets, and it
    /// recovers by itself. After a crash, video needs a keyframe.
    pub fn decode(&mut self, packet: &[u8]) -> Result<Output, SandboxError> {
        self.decode_packet(&Packet {
            bytes: packet,
            lend: false,
            lost: 0,
        })
    }

    /// As [`Self::decode`], where the `lost` packets before this one never came. Sound that
    /// fills in for them comes first, where the codec is Opus.
    ///
    /// # Errors
    ///
    /// As [`Self::decode`].
    pub fn decode_after_loss(&mut self, packet: &[u8], lost: u8) -> Result<Output, SandboxError> {
        self.decode_packet(&Packet {
            bytes: packet,
            lend: false,
            lost,
        })
    }

    /// As [`Self::decode`], and the picture may come as [`Output::Lent`].
    ///
    /// # Errors
    ///
    /// As [`Self::decode`].
    pub fn decode_for_gpu(&mut self, packet: &[u8]) -> Result<Output, SandboxError> {
        self.decode_packet(&Packet {
            bytes: packet,
            lend: true,
            lost: 0,
        })
    }

    fn decode_packet(&self, packet: &Packet<'_>) -> Result<Output, SandboxError> {
        // The lock ends with this statement: nobody waits for a track that is alone.
        let decoding = self.host.lock().decode_or_hand_out(self.id, packet);
        let result = match decoding {
            Decoding::Done(result) => result,
            Decoding::Alone(mut track) => {
                let result = self.host.kit.decode_alone(self.id, &mut track, packet);
                self.host.lock().check_in(self.id, *track);
                result
            }
        };
        self.host.kit.tally.packet(result.is_ok());
        result
    }

    /// Where this track is on the way down.
    #[must_use]
    pub fn state(&self) -> TrackState {
        self.host
            .lock()
            .tracks
            .get(&self.id)
            .map_or(TrackState::Paused { retry_at: None }, |track| track.state)
    }
}

impl Drop for TrackDecoder {
    fn drop(&mut self) {
        self.host.lock().forget(self.id);
    }
}
