//! What the host does with a stream whose packets crash its decoder, on a fake child and a
//! fake clock (spec 010, "Failure and recovery").
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

use std::io;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(unix)]
use photon_decoder::host::{CrashCause, MalformedAnswer};
use photon_decoder::host::{
    DecoderHost, Output, RETRY_WAITS, SandboxError, TrackDecoder, TrackState, WINDOW,
};
#[cfg(unix)]
use photon_decoder::link::LentError;
use photon_decoder::link::{ChildEnd, DecoderLink, DecoderSandbox, LinkError, SpawnError, Started};
use photon_decoder::wire::{Layers, MediaKind, Refusal, Reply, Request, TrackCodec};
#[cfg(unix)]
use photon_decoder::wire::{LentPicture, LentPlane};
#[cfg(unix)]
use photon_types::dmabuf::{DmaBufLayout, DmaBufLease, DmaBufPlane, LeaseKey, LeaseReturns};

const KEYFRAME: &[u8] = b"keyframe";
const DELTA: &[u8] = b"delta";
const CRASH: &[u8] = b"crash";
const LIE: &[u8] = b"lie";
const HANG: &[u8] = b"hang";
const BROKEN: &[u8] = b"broken";
/// Takes a second, and is a picture after a keyframe.
const SLOW: &[u8] = b"slow";
/// Takes a second, and is refused.
const SLOW_BROKEN: &[u8] = b"slow and broken";
/// Is decoded once the test says so.
const WAIT: &[u8] = b"wait";
#[cfg(unix)]
const LEND: &[u8] = b"lend";

#[derive(Default)]
struct Seen {
    spawned: usize,
    running: usize,
    forgotten: Vec<u32>,
    /// Surfaces handed back, and the child each went to, counted from 1.
    returned: Vec<(usize, u32)>,
    /// How many of the next spawns fail.
    refuse_spawns: usize,
    /// Told when a [`WAIT`] packet has arrived, and what lets it go on.
    waiting: Option<(Sender<()>, Receiver<()>)>,
    /// The clock that slow packets move on.
    clock: Option<Arc<Mutex<Instant>>>,
}

/// A sandbox whose children do what the packet says.
#[derive(Clone, Default)]
struct FakeSandbox(Arc<Mutex<Seen>>);

impl FakeSandbox {
    fn seen<T>(&self, read: impl FnOnce(&mut Seen) -> T) -> T {
        read(&mut self.0.lock().unwrap())
    }
}

impl DecoderSandbox for FakeSandbox {
    fn spawn(&self, _: MediaKind) -> Result<Started, SpawnError> {
        let number = self.seen(|seen| {
            if seen.refuse_spawns > 0 {
                seen.refuse_spawns -= 1;
                return Err(SpawnError::Start(io::ErrorKind::NotFound.into()));
            }
            seen.spawned += 1;
            seen.running += 1;
            Ok(seen.spawned)
        })?;
        Ok(Started {
            link: Box::new(FakeLink {
                sandbox: self.clone(),
                with_picture: Vec::new(),
                number,
                next: None,
            }),
            layers: Layers::SYSCALLS,
        })
    }
}

struct FakeLink {
    sandbox: FakeSandbox,
    /// Tracks this child has decoded a keyframe of.
    with_picture: Vec<u32>,
    /// Which child it is, counted from 1.
    number: usize,
    next: Option<Result<Reply, LinkError>>,
}

impl DecoderLink for FakeLink {
    fn send(&mut self, request: Request, packet: &[u8]) -> Result<(), LinkError> {
        let (seq, track) = match request {
            Request::Decode { seq, track, .. } => (seq, track),
            Request::Forget { track } => {
                self.sandbox.seen(|seen| seen.forgotten.push(track));
                return Ok(());
            }
            Request::Return { surface, .. } => {
                let child = self.number;
                self.sandbox
                    .seen(|seen| seen.returned.push((child, surface)));
                return Ok(());
            }
        };
        if packet == KEYFRAME {
            self.with_picture.push(track);
        }
        if packet == SLOW || packet == SLOW_BROKEN {
            let clock = self.sandbox.seen(|seen| seen.clock.clone()).unwrap();
            *clock.lock().unwrap() += Duration::from_secs(1);
        }
        if packet == WAIT {
            let (arrived, go_on) = self.sandbox.seen(|seen| seen.waiting.take()).unwrap();
            arrived.send(()).unwrap();
            go_on.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        self.next = Some(match packet {
            CRASH => Err(LinkError::Closed),
            HANG => Err(LinkError::TimedOut),
            #[cfg(unix)]
            LEND => Ok(Reply::Lent {
                seq,
                picture: lent(seq),
            }),
            LIE => Ok(Reply::Nothing { seq: seq + 1 }),
            BROKEN | SLOW_BROKEN => Ok(Reply::Refused {
                seq,
                refusal: Refusal::Packet,
            }),
            _ if self.with_picture.contains(&track) => Ok(Reply::Picture {
                seq,
                width: 2,
                height: 2,
                y_stride: 2,
                uv_stride: 1,
            }),
            _ => Ok(Reply::Nothing { seq }),
        });
        Ok(())
    }

    fn receive(&mut self, _: Duration) -> Result<Reply, LinkError> {
        self.next.take().expect("something was asked")
    }

    fn output(&mut self, len: u32) -> Result<Vec<u8>, LinkError> {
        Ok(vec![0; usize::try_from(len).unwrap()])
    }

    #[cfg(unix)]
    fn lent(
        &mut self,
        picture: &LentPicture,
        returns: &LeaseReturns,
    ) -> Result<DmaBufLease, LentError> {
        let key = LeaseKey {
            generation: picture.generation.into(),
            surface: picture.surface,
        };
        let layout = DmaBufLayout {
            fourcc: 0,
            modifier: picture.modifier,
            width: picture.width,
            height: picture.height,
        };
        let buffer = std::fs::File::open("/dev/null").unwrap().into();
        let plane = DmaBufPlane {
            object: 0,
            offset: 0,
            pitch: 2,
        };
        Ok(returns
            .lend(key, layout, vec![buffer], &[plane, plane])
            .unwrap())
    }

    fn end(&mut self) -> ChildEnd {
        ChildEnd::Signalled { signal: 11 }
    }
}

impl Drop for FakeLink {
    fn drop(&mut self) {
        self.sandbox.seen(|seen| seen.running -= 1);
    }
}

/// A tiny picture on surface `surface`.
#[cfg(unix)]
const fn lent(surface: u32) -> LentPicture {
    const PLANE: LentPlane = LentPlane {
        object: 0,
        offset: 0,
        pitch: 2,
    };
    LentPicture {
        width: 2,
        height: 2,
        modifier: 0,
        planes: [PLANE; 2],
        generation: 1,
        surface,
    }
}

struct Bench {
    sandbox: FakeSandbox,
    now: Arc<Mutex<Instant>>,
    host: DecoderHost,
}

impl Bench {
    fn new() -> Self {
        Self::of(MediaKind::Video)
    }

    fn of(kind: MediaKind) -> Self {
        let sandbox = FakeSandbox::default();
        let now = Arc::new(Mutex::new(Instant::now()));
        let clock = Arc::clone(&now);
        sandbox.seen(|seen| seen.clock = Some(Arc::clone(&now)));
        let host = DecoderHost::with_clock(Arc::new(sandbox.clone()), kind, move || {
            *clock.lock().unwrap()
        });
        Self { sandbox, now, host }
    }

    fn pass(&self, time: Duration) {
        *self.now.lock().unwrap() += time;
    }

    fn track(&self) -> TrackDecoder {
        self.host.track(TrackCodec::Vp8)
    }

    /// Crash the track's child, and wait until a new one may start.
    fn crash(&self, track: &mut TrackDecoder) {
        let result = track.decode(CRASH);
        assert!(
            matches!(result, Err(SandboxError::Crashed(_))),
            "{result:?}"
        );
        self.pass(Duration::from_secs(5));
    }

    fn spawned(&self) -> usize {
        self.sandbox.seen(|seen| seen.spawned)
    }
}

fn shows(track: &mut TrackDecoder, packet: &[u8]) -> bool {
    matches!(track.decode(packet), Ok(Output::Picture(_)))
}

#[test]
fn tracks_share_one_child_until_the_last_is_gone() {
    let bench = Bench::new();
    let (mut a, mut b) = (bench.track(), bench.track());
    assert!(shows(&mut a, KEYFRAME));
    assert!(shows(&mut b, KEYFRAME));
    assert_eq!(bench.spawned(), 1);

    drop(a);
    assert_eq!(bench.sandbox.seen(|seen| seen.forgotten.clone()), [0]);
    assert!(shows(&mut b, DELTA), "the other is untouched");
    drop(b);
    assert_eq!(bench.sandbox.seen(|seen| seen.running), 0);
}

#[test]
fn after_a_crash_everyone_recovers_at_their_next_keyframe() {
    let bench = Bench::new();
    let (mut bad, mut good) = (bench.track(), bench.track());
    assert!(shows(&mut good, KEYFRAME));
    assert!(matches!(bad.decode(CRASH), Err(SandboxError::Crashed(_))));

    assert!(
        matches!(good.decode(DELTA), Err(SandboxError::Restarting)),
        "no child is started within the first wait"
    );
    bench.pass(Duration::from_millis(100));
    assert!(
        matches!(good.decode(DELTA), Err(SandboxError::AwaitingKeyframe)),
        "a refusal, so that the call asks the sender for a keyframe"
    );
    assert!(shows(&mut good, KEYFRAME));
    assert!(shows(&mut good, DELTA));
    assert_eq!(bench.spawned(), 2);
}

/// The ordinary start of a call: the keyframe is on its way and was asked for elsewhere.
#[test]
fn a_new_track_without_a_keyframe_is_not_refused() {
    let bench = Bench::new();
    assert!(matches!(bench.track().decode(DELTA), Ok(Output::Nothing)));
}

#[test]
fn a_refused_packet_is_not_a_crash() {
    let bench = Bench::new();
    let mut track = bench.track();
    for _ in 0..10 {
        let result = track.decode(BROKEN);
        assert!(matches!(
            result,
            Err(SandboxError::Refused(Refusal::Packet))
        ));
    }
    assert_eq!(track.state(), TrackState::Shared);
    assert_eq!(bench.spawned(), 1);
}

#[test]
fn a_stuck_child_counts_as_crashed() {
    let bench = Bench::new();
    let mut track = bench.track();
    assert!(matches!(track.decode(HANG), Err(SandboxError::Crashed(_))));
    assert_eq!(bench.sandbox.seen(|seen| seen.running), 0);
}

#[test]
fn the_wait_before_a_restart_doubles_up_to_five_seconds() {
    let bench = Bench::new();
    // A new track each time, so none is moved to a child of its own.
    let mut tracks: Vec<_> = (0..8).map(|_| bench.track()).collect();
    let waits: Vec<u128> = tracks
        .iter_mut()
        .map(|track| {
            assert!(matches!(track.decode(CRASH), Err(SandboxError::Crashed(_))));
            let mut waited = Duration::ZERO;
            while matches!(track.decode(DELTA), Err(SandboxError::Restarting)) {
                bench.pass(Duration::from_millis(100));
                waited += Duration::from_millis(100);
            }
            waited.as_millis()
        })
        .collect();
    assert_eq!(waits, [100, 200, 400, 800, 1600, 3200, 5000, 5000]);
}

#[test]
fn the_third_crash_moves_a_track_to_its_own_child() {
    let bench = Bench::new();
    let (mut bad, mut good) = (bench.track(), bench.track());
    bench.crash(&mut bad);
    bench.crash(&mut bad);
    assert_eq!(bad.state(), TrackState::Shared);
    bench.crash(&mut bad);
    assert_eq!(bad.state(), TrackState::Alone);

    assert!(shows(&mut good, KEYFRAME));
    let before = bench.spawned();
    bench.crash(&mut bad);
    assert!(shows(&mut good, DELTA), "not restarted with it any more");
    assert_eq!(bench.spawned(), before + 1);
    assert_eq!(good.state(), TrackState::Shared);
}

#[test]
fn crashes_a_minute_apart_do_not_add_up() {
    let bench = Bench::new();
    let mut track = bench.track();
    for _ in 0..6 {
        bench.crash(&mut track);
        bench.pass(WINDOW / 2);
    }
    assert_eq!(track.state(), TrackState::Shared);
}

/// Crash a track until it is paused.
fn paused(bench: &Bench) -> TrackDecoder {
    pause(bench, bench.track())
}

fn pause(bench: &Bench, mut track: TrackDecoder) -> TrackDecoder {
    for _ in 0..5 {
        bench.crash(&mut track);
    }
    assert_eq!(track.state(), TrackState::Alone);
    assert!(matches!(track.decode(CRASH), Err(SandboxError::Crashed(_))));
    assert!(matches!(track.state(), TrackState::Paused { .. }));
    track
}

#[test]
fn three_crashes_alone_pause_a_track_and_nothing_of_it_is_decoded() {
    let bench = Bench::new();
    let mut track = paused(&bench);
    let before = bench.spawned();
    bench.pass(RETRY_WAITS[0].saturating_sub(Duration::from_millis(1)));
    assert!(matches!(track.decode(KEYFRAME), Err(SandboxError::Paused)));
    assert_eq!(bench.spawned(), before);
    bench.pass(Duration::from_millis(1));
    assert!(shows(&mut track, KEYFRAME), "tried again by itself");
}

#[test]
fn a_retry_that_crashes_waits_longer_each_time() {
    let bench = Bench::new();
    let mut track = paused(&bench);
    let last = RETRY_WAITS[3];
    for wait in RETRY_WAITS.into_iter().chain([last]) {
        bench.pass(wait.saturating_sub(Duration::from_millis(1)));
        assert!(matches!(track.decode(CRASH), Err(SandboxError::Paused)));
        bench.pass(Duration::from_millis(1));
        assert!(matches!(track.decode(CRASH), Err(SandboxError::Crashed(_))));
    }
}

/// Whether the last track of the stream is dropped before the next one starts or after.
#[test]
fn publishing_again_does_not_start_over() {
    let bench = Bench::new();
    let next = || bench.host.track_of(TrackCodec::H264, Some("ann"));
    let first = pause(&bench, bench.host.track_of(TrackCodec::Vp8, Some("ann")));
    let state = first.state();

    let second = next();
    assert_eq!(second.state(), state);
    drop(first);
    drop(second);
    let mut third = next();
    assert!(matches!(third.decode(KEYFRAME), Err(SandboxError::Paused)));
    let other = bench.host.track_of(TrackCodec::Vp8, Some("bob"));
    assert_eq!(other.state(), TrackState::Shared);

    bench.pass(RETRY_WAITS[0]);
    assert!(shows(&mut third, KEYFRAME));
    drop(third);
    assert!(matches!(
        next().decode(CRASH),
        Err(SandboxError::Crashed(_))
    ));
    assert!(
        matches!(next().state(), TrackState::Paused { .. }),
        "still on trial, so one crash is enough"
    );
}

#[test]
fn a_paused_stream_can_be_told_to_try_now() {
    let bench = Bench::new();
    let mut track = pause(&bench, bench.host.track_of(TrackCodec::Vp8, Some("ann")));
    bench.host.retry("bob");
    assert!(matches!(track.decode(KEYFRAME), Err(SandboxError::Paused)));
    bench.host.retry("ann");
    assert!(shows(&mut track, KEYFRAME));
}

#[test]
fn a_stream_that_lied_alone_is_not_tried_even_when_told() {
    let bench = Bench::new();
    let mut track = bench.host.track_of(TrackCodec::Vp8, Some("ann"));
    for _ in 0..2 {
        assert!(matches!(track.decode(LIE), Err(SandboxError::Crashed(_))));
        bench.pass(Duration::from_secs(5));
    }
    bench.host.retry("ann");
    assert_eq!(track.state(), TrackState::Paused { retry_at: None });
}

#[test]
fn a_minute_without_a_crash_ends_the_trial() {
    let bench = Bench::new();
    let mut track = paused(&bench);
    bench.pass(RETRY_WAITS[0]);
    assert!(shows(&mut track, KEYFRAME));
    bench.pass(WINDOW);
    assert!(shows(&mut track, DELTA));
    bench.crash(&mut track);
    assert_eq!(
        track.state(),
        TrackState::Alone,
        "one crash is forgiven again"
    );
}

#[test]
fn a_lying_child_parts_everyone_who_shared_it() {
    let bench = Bench::new();
    let (mut a, mut b) = (bench.track(), bench.track());
    assert!(shows(&mut a, KEYFRAME));
    assert!(matches!(b.decode(LIE), Err(SandboxError::Crashed(_))));
    assert_eq!(
        (a.state(), b.state()),
        (TrackState::Alone, TrackState::Alone),
        "either could have done it"
    );
    assert!(shows(&mut a, KEYFRAME));
}

#[test]
fn a_track_that_lies_alone_is_never_decoded_again() {
    let bench = Bench::new();
    let mut track = bench.track();
    assert!(matches!(track.decode(LIE), Err(SandboxError::Crashed(_))));
    assert!(matches!(track.decode(LIE), Err(SandboxError::Crashed(_))));
    assert_eq!(track.state(), TrackState::Paused { retry_at: None });
    bench.pass(Duration::from_hours(24));
    assert!(matches!(track.decode(KEYFRAME), Err(SandboxError::Paused)));
}

/// Without a confined child nothing is decoded: there is no other way to decode.
#[test]
fn without_a_child_packets_are_refused_and_starting_is_retried() {
    let bench = Bench::new();
    bench.sandbox.seen(|seen| seen.refuse_spawns = 2);
    let mut track = bench.track();
    assert!(matches!(
        track.decode(KEYFRAME),
        Err(SandboxError::Spawn(_))
    ));
    assert!(matches!(
        track.decode(KEYFRAME),
        Err(SandboxError::Restarting)
    ));
    bench.pass(Duration::from_millis(100));
    assert!(matches!(
        track.decode(KEYFRAME),
        Err(SandboxError::Spawn(_))
    ));
    bench.pass(Duration::from_millis(200));
    assert!(shows(&mut track, KEYFRAME));
    assert_eq!(track.state(), TrackState::Shared, "not the track's fault");
}

#[test]
fn a_packet_too_large_for_the_buffer_never_leaves() {
    let bench = Bench::new();
    let mut track = bench.track();
    let room = usize::try_from(MediaKind::Video.packet_room()).unwrap();
    let result = track.decode(&vec![0; room + 1]);
    assert!(matches!(result, Err(SandboxError::PacketTooLarge { .. })));
    assert!(track.decode(&vec![0; room]).is_ok());
}

#[test]
fn crashes_and_packets_that_were_not_decoded_are_counted() {
    let bench = Bench::new();
    let mut track = bench.track();
    assert!(shows(&mut track, KEYFRAME));
    bench.crash(&mut track);
    assert!(track.decode(DELTA).is_err(), "no keyframe yet");
    assert!(shows(&mut track, KEYFRAME));

    let stats = bench.host.stats();
    assert_eq!((stats.children, stats.crashes), (2, 1));
    assert_eq!((stats.packets, stats.dropped), (4, 2));
}

/// Everyone else waits for a track in the shared child, so one that takes all the time
/// leaves it. Refused packets count like any other.
#[test]
fn a_track_that_takes_all_the_time_gets_its_own_child_and_is_then_paused() {
    let bench = Bench::new();
    let (mut slow, mut good) = (bench.track(), bench.track());
    assert!(shows(&mut good, KEYFRAME));
    for _ in 0..7 {
        assert_eq!(slow.state(), TrackState::Shared);
        assert!(matches!(
            slow.decode(SLOW_BROKEN),
            Err(SandboxError::Refused(_))
        ));
    }
    assert_eq!(slow.state(), TrackState::Alone);
    assert_eq!(bench.sandbox.seen(|seen| seen.forgotten.clone()), [0]);
    assert!(shows(&mut good, DELTA), "the child it left goes on");
    assert_eq!(bench.spawned(), 1);

    for _ in 0..7 {
        assert_eq!(slow.state(), TrackState::Alone);
        let _ = slow.decode(SLOW_BROKEN);
    }
    assert!(matches!(slow.state(), TrackState::Paused { .. }));
    assert_eq!(bench.sandbox.seen(|seen| seen.running), 1);

    bench.pass(RETRY_WAITS[0]);
    assert!(shows(&mut slow, KEYFRAME));
}

/// A file is decoded as fast as it goes up to where playing starts.
#[test]
fn a_file_may_take_all_the_time() {
    let bench = Bench::new();
    let mut file = bench.host.for_files().track(TrackCodec::H264File);
    for _ in 0..100 {
        let _ = file.decode(SLOW);
    }
    assert_eq!(file.state(), TrackState::Shared);
}

#[test]
fn publishing_again_does_not_give_a_slow_stream_more_time() {
    let bench = Bench::new();
    for _ in 0..4 {
        let mut slow = bench.host.track_of(TrackCodec::Vp8, Some("camera"));
        let _ = slow.decode(SLOW_BROKEN);
        let _ = slow.decode(SLOW_BROKEN);
    }
    let slow = bench.host.track_of(TrackCodec::Vp8, Some("camera"));
    assert_eq!(slow.state(), TrackState::Alone);
}

/// The ordinary case: a few milliseconds of each frame.
#[test]
fn an_ordinary_track_is_never_moved() {
    let bench = Bench::new();
    let mut track = bench.track();
    assert!(shows(&mut track, KEYFRAME));
    for _ in 0..200 {
        assert!(shows(&mut track, SLOW));
        bench.pass(Duration::from_secs(2));
    }
    assert_eq!(track.state(), TrackState::Shared);
}

/// The new track has begun in the shared child, and takes over what the old one did.
#[test]
fn publishing_again_while_the_last_track_is_decoded_does_not_start_over() {
    let bench = Bench::new();
    let camera = || bench.host.track_of(TrackCodec::Vp8, Some("camera"));
    let mut old = camera();
    let _ = old.decode(LIE);
    bench.pass(Duration::from_secs(5));
    let (arrived, is_there) = channel();
    let (go_on, may_go_on) = channel();
    bench
        .sandbox
        .seen(|seen| seen.waiting = Some((arrived, may_go_on)));
    let waiting = std::thread::spawn(move || old.decode(WAIT).is_err());
    is_there.recv_timeout(Duration::from_secs(10)).unwrap();
    let mut new = camera();
    assert!(shows(&mut new, KEYFRAME));
    assert_eq!(new.state(), TrackState::Shared);
    go_on.send(()).unwrap();
    assert!(waiting.join().unwrap());
    assert_eq!(new.state(), TrackState::Alone);
    assert_eq!(bench.sandbox.seen(|seen| seen.forgotten.clone()), [1]);
}

#[test]
fn nobody_waits_for_a_track_that_is_alone() {
    let bench = Bench::new();
    let mut slow = bench.track();
    let _ = slow.decode(LIE);
    assert_eq!(slow.state(), TrackState::Alone);
    let mut good = bench.track();

    bench.pass(Duration::from_secs(5));
    let (arrived, is_there) = channel();
    let (go_on, may_go_on) = channel();
    bench
        .sandbox
        .seen(|seen| seen.waiting = Some((arrived, may_go_on)));
    let waiting = std::thread::spawn(move || slow.decode(WAIT).is_err());
    is_there.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(shows(&mut good, KEYFRAME));
    go_on.send(()).unwrap();
    assert!(waiting.join().unwrap(), "it still awaits its keyframe");
}

#[cfg(unix)]
fn borrowed(track: &mut TrackDecoder) -> DmaBufLease {
    match track.decode_for_gpu(LEND) {
        Ok(Output::Lent(lease)) => lease,
        other => panic!("{other:?}"),
    }
}

#[cfg(unix)]
#[test]
fn a_lent_picture_goes_back_before_the_next_packet() {
    let bench = Bench::of(MediaKind::VideoOnCard);
    let mut track = bench.host.track(TrackCodec::H264);
    let first = borrowed(&mut track);
    let second = borrowed(&mut track);
    assert!(bench.sandbox.seen(|seen| seen.returned.is_empty()));
    let surface = first.key().surface;
    drop(first);
    let _third = borrowed(&mut track);
    assert_eq!(
        bench.sandbox.seen(|seen| seen.returned.clone()),
        [(1, surface)]
    );
    drop(second);
}

/// Its surfaces have the same names in the next child, and are not free there.
#[cfg(unix)]
#[test]
fn what_a_crashed_child_lent_is_not_returned_to_the_next() {
    let bench = Bench::of(MediaKind::VideoOnCard);
    let mut track = bench.host.track(TrackCodec::H264);
    let old = borrowed(&mut track);
    bench.crash(&mut track);
    let _new = borrowed(&mut track);
    drop(old);
    let _newer = borrowed(&mut track);
    assert_eq!(bench.spawned(), 2);
    assert!(bench.sandbox.seen(|seen| seen.returned.is_empty()));
}

#[cfg(unix)]
#[test]
fn a_picture_lent_without_being_asked_is_a_lie() {
    let bench = Bench::of(MediaKind::VideoOnCard);
    let mut track = bench.host.track(TrackCodec::H264);
    assert!(matches!(
        track.decode(LEND),
        Err(SandboxError::Crashed(CrashCause::Malformed(
            MalformedAnswer::Unasked
        )))
    ));
}
