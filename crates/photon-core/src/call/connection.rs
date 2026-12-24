//! How one person's tracks arrive, read only while a GUI shows it.
//!
//! [`ConnectionWatch`] is shared: the GUI names a person on it and the running call answers
//! there. The call's [`ConnectionReader`] keeps the last few readings of the transport's
//! counters, because a rate is the difference between two of them.

use std::collections::BTreeMap;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;

use photon_api::Observable;
use photon_api::UserId;
use photon_api::connection::Carries;
use photon_api::connection::ConnectionVm;
use photon_api::connection::TrackConnection;
use photon_platform::call_media::InboundTrackStats;
use photon_platform::call_media::OutboundLink;
use photon_platform::call_media::ParticipantId;
use photon_platform::call_media::TrackKind;

use crate::request_ui_wake;

/// The least time between two readings: the transport's own counters move once a second, and
/// the call's tick may come a little early.
const EVERY: Duration = Duration::from_millis(900);

/// How many readings a rate spans. The counters and the ticks are not in step, so a rate over
/// one second would jump between nothing and double.
const KEPT: usize = 5;

/// Whose connection is watched, and what it was last.
#[derive(Debug)]
pub struct ConnectionWatch {
    user: Mutex<Option<UserId>>,
    vm: Observable<Option<ConnectionVm>>,
}

impl Default for ConnectionWatch {
    fn default() -> Self {
        Self {
            user: Mutex::new(None),
            vm: Observable::new(None, request_ui_wake),
        }
    }
}

impl ConnectionWatch {
    #[must_use]
    pub const fn vm(&self) -> &Observable<Option<ConnectionVm>> {
        &self.vm
    }

    /// Watch `user` from now on, or nobody.
    pub fn watch(&self, user: Option<&UserId>) {
        let mut watched = self.user.lock().unwrap_or_else(PoisonError::into_inner);
        if watched.as_ref() == user {
            return;
        }
        *watched = user.cloned();
        // Held across the publish, so an answer about the last person cannot land after it.
        self.show(None);
        drop(watched);
    }

    /// Who is watched.
    #[must_use]
    pub fn watched(&self) -> Option<UserId> {
        self.user
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Shows `vm`, unless the GUI has moved to someone else since it was read.
    pub fn answer(&self, vm: ConnectionVm) {
        let watched = self.user.lock().unwrap_or_else(PoisonError::into_inner);
        if watched.as_ref() == Some(&vm.user) {
            self.show(Some(vm));
        }
        drop(watched);
    }

    fn show(&self, vm: Option<ConnectionVm>) {
        if *self.vm.snapshot() != vm {
            self.vm.publish(vm);
        }
    }
}

/// What the media says when asked for a reading.
#[derive(Debug, Default)]
pub struct Reading {
    pub inbound: Vec<InboundTrackStats>,
    /// How this device's own tracks go out.
    pub outbound: Vec<OutboundLink>,
    /// Whose camera is on; `None` when the transport cannot tell.
    pub cameras: Option<Vec<ParticipantId>>,
    /// Whose microphone is on; `None` when the transport cannot tell.
    pub microphones: Option<Vec<ParticipantId>>,
}

impl Reading {
    /// Whether tracks of `user` arrive that nobody counts the bytes of.
    fn has_unmeasured(&self, user: &UserId) -> bool {
        self.inbound.iter().any(|track| {
            track.participant.user_id == user.as_str()
                && track.kind.is_none()
                && track.bytes_received.is_none()
        })
    }

    /// Whether `user` means to send this now, so that silence is worth telling.
    fn expected(&self, user: &UserId, carries: Carries) -> bool {
        let senders = match carries {
            Carries::Voice => &self.microphones,
            Carries::Camera => &self.cameras,
            // A share is only sent to those who watch it.
            Carries::Screen | Carries::ScreenSound => return false,
        };
        senders
            .iter()
            .flatten()
            .any(|device| device.user_id == user.as_str())
    }
}

/// One track's figures, whichever way it travels.
#[derive(Debug, Clone, Copy)]
struct Figures {
    carries: Carries,
    bytes: u64,
    /// `None` for a track going out: nothing here decodes it.
    decoded: Option<u64>,
    jitter_ms: Option<f32>,
    lost_percent: Option<f32>,
    round_trip_ms: Option<f32>,
}

impl Figures {
    fn arriving(track: &InboundTrackStats) -> Option<Self> {
        Some(Self {
            carries: carries(track.kind?),
            bytes: track.bytes_received?,
            decoded: Some(track.frames_decoded),
            jitter_ms: track.jitter_ms,
            lost_percent: track.packet_loss_pct,
            round_trip_ms: track.rtt_ms,
        })
    }

    const fn sent(track: &OutboundLink) -> Self {
        Self {
            carries: carries(track.kind),
            bytes: track.bytes_sent,
            decoded: None,
            jitter_ms: track.jitter_ms,
            lost_percent: track.packet_loss_pct,
            round_trip_ms: track.rtt_ms,
        }
    }
}

/// One kind of track's counters, a person's devices added up.
#[derive(Debug, Default, Clone, Copy)]
struct Counters {
    bytes: u64,
    decoded: Option<u64>,
}

type Counted = BTreeMap<Carries, Counters>;

/// The running call's side of [`ConnectionWatch`].
#[derive(Debug)]
pub struct ConnectionReader {
    watch: Arc<ConnectionWatch>,
    /// The user of this device.
    own: String,
    user: Option<UserId>,
    readings: VecDeque<(Duration, Counted)>,
}

impl ConnectionReader {
    #[must_use]
    pub const fn new(watch: Arc<ConnectionWatch>, own: String) -> Self {
        Self {
            watch,
            own,
            user: None,
            readings: VecDeque::new(),
        }
    }

    /// Reads the watched person's tracks if it is time to. `read` is not called when nobody
    /// is watched.
    pub fn follow(&mut self, now: Duration, read: impl FnOnce() -> Reading) {
        let watched = self.watch.watched();
        if watched != self.user {
            self.readings.clear();
            self.user = watched;
        }
        let Some(user) = &self.user else {
            return;
        };
        if let Some((last, _)) = self.readings.back()
            && now.saturating_sub(*last) < EVERY
        {
            return;
        }
        let reading = read();
        let own = user.as_str() == self.own;
        let theirs: Vec<_> = if own {
            reading.outbound.iter().map(Figures::sent).collect()
        } else {
            reading
                .inbound
                .iter()
                .filter(|track| track.participant.user_id == user.as_str())
                .filter_map(Figures::arriving)
                .collect()
        };
        let counted = count(&theirs);
        if let Some((then, before)) = self.readings.front() {
            let tracks = rates(&counted, before, now.saturating_sub(*then), &theirs)
                .into_iter()
                .filter(|track| track.kbps > 0 || (!own && reading.expected(user, track.carries)))
                .collect();
            self.watch.answer(ConnectionVm {
                user: user.clone(),
                own,
                unmeasured: theirs.is_empty() && reading.has_unmeasured(user),
                tracks,
                round_trip_ms: worst(theirs.iter().map(|track| track.round_trip_ms)),
            });
        }
        if self.readings.len() >= KEPT {
            self.readings.pop_front();
        }
        self.readings.push_back((now, counted));
    }
}

impl Drop for ConnectionReader {
    /// The figures end with the call they are about.
    fn drop(&mut self) {
        self.watch.show(None);
    }
}

const fn carries(kind: TrackKind) -> Carries {
    match kind {
        TrackKind::Camera => Carries::Camera,
        TrackKind::Microphone => Carries::Voice,
        TrackKind::Screen => Carries::Screen,
        TrackKind::ScreenAudio => Carries::ScreenSound,
    }
}

fn count(tracks: &[Figures]) -> Counted {
    let mut counted = Counted::new();
    for track in tracks {
        let sum = counted.entry(track.carries).or_default();
        sum.bytes = sum.bytes.saturating_add(track.bytes);
        if let Some(decoded) = track.decoded {
            sum.decoded = Some(sum.decoded.unwrap_or(0).saturating_add(decoded));
        }
    }
    counted
}

/// The highest of the figures that were measured.
fn worst(figures: impl Iterator<Item = Option<f32>>) -> Option<f32> {
    figures.flatten().reduce(f32::max)
}

/// How each track moved from `before` to `now`, `over` later.
fn rates(
    now: &Counted,
    before: &Counted,
    over: Duration,
    tracks: &[Figures],
) -> Vec<TrackConnection> {
    let ms = u64::try_from(over.as_millis()).unwrap_or(u64::MAX);
    let per = |rise: u64, times: u64| {
        let rounded = rise
            .saturating_mul(times)
            .saturating_add(ms.div_euclid(2))
            .checked_div(ms)
            .unwrap_or_default();
        u32::try_from(rounded).unwrap_or(u32::MAX)
    };
    now.iter()
        .map(|(carries, now)| {
            // A track that is new since then is measured from the next reading on.
            let before = before.get(carries).unwrap_or(now);
            let of = |figure: fn(&Figures) -> Option<f32>| {
                worst(
                    tracks
                        .iter()
                        .filter(|track| track.carries == *carries)
                        .map(figure),
                )
            };
            TrackConnection {
                carries: *carries,
                // Bits per millisecond are kilobits per second.
                kbps: per(now.bytes.saturating_sub(before.bytes), 8),
                fps: matches!(carries, Carries::Camera | Carries::Screen)
                    .then_some(now.decoded.zip(before.decoded))
                    .flatten()
                    .map(|(now, before)| per(now.saturating_sub(before), 1000)),
                lost_percent: of(|track| track.lost_percent),
                jitter_ms: of(|track| track.jitter_ms),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALICE: &str = "@alice:x.test";
    const ME: &str = "@me:x.test";

    fn device(user: &str) -> ParticipantId {
        ParticipantId {
            user_id: user.to_owned(),
            device_id: "D".to_owned(),
        }
    }

    fn track(user: &str, kind: TrackKind, bytes: u64, decoded: u64) -> InboundTrackStats {
        InboundTrackStats {
            participant: device(user),
            kind: Some(kind),
            bytes_received: Some(bytes),
            frames_received: decoded,
            frames_decrypted: decoded,
            frames_decoded: decoded,
            decrypt_failures_no_key: 0,
            decrypt_failures_bad_key: 0,
            keyframe_requests_sent: 0,
            fps_shown: None,
            jitter_ms: Some(3.0),
            packet_loss_pct: Some(0.5),
            rtt_ms: Some(24.0),
            playout_underruns: None,
        }
    }

    fn of(inbound: Vec<InboundTrackStats>) -> Reading {
        Reading {
            inbound,
            ..Reading::default()
        }
    }

    fn watching(user: &str) -> (Arc<ConnectionWatch>, ConnectionReader) {
        let watch = Arc::new(ConnectionWatch::default());
        watch.watch(Some(&UserId::new(user)));
        let reader = ConnectionReader::new(Arc::clone(&watch), ME.to_owned());
        (watch, reader)
    }

    const fn at(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    fn tracks(watch: &ConnectionWatch) -> Option<Vec<(Carries, u32, Option<u32>)>> {
        watch.vm().snapshot().as_ref().as_ref().map(|vm| {
            vm.tracks
                .iter()
                .map(|track| (track.carries, track.kbps, track.fps))
                .collect()
        })
    }

    #[test]
    fn nobody_watched_reads_nothing() {
        let watch = Arc::new(ConnectionWatch::default());
        let mut reader = ConnectionReader::new(Arc::clone(&watch), ME.to_owned());
        let mut reads = 0_u32;
        reader.follow(at(1), || {
            reads = reads.saturating_add(1);
            Reading::default()
        });
        assert_eq!(reads, 0);
        assert!(watch.vm().snapshot().is_none());
    }

    #[test]
    fn two_readings_give_the_rates_of_the_watched_person_only() {
        let (watch, mut reader) = watching(ALICE);
        reader.follow(at(1), || {
            of(vec![
                track(ALICE, TrackKind::Microphone, 0, 0),
                track(ALICE, TrackKind::Camera, 1_000, 10),
                track("@bob:x.test", TrackKind::Camera, 0, 0),
            ])
        });
        assert_eq!(tracks(&watch), None, "one reading is no rate");
        reader.follow(at(2), || {
            of(vec![
                track(ALICE, TrackKind::Microphone, 4_000, 50),
                track(ALICE, TrackKind::Camera, 126_000, 40),
                track("@bob:x.test", TrackKind::Camera, 9_000_000, 60),
            ])
        });
        assert_eq!(
            tracks(&watch),
            Some(vec![
                (Carries::Voice, 32, None),
                (Carries::Camera, 1_000, Some(30))
            ])
        );
        let vm = watch.vm().snapshot();
        assert_eq!(
            vm.as_ref().as_ref().and_then(|vm| vm.round_trip_ms),
            Some(24.0)
        );
    }

    #[test]
    fn readings_come_about_once_a_second_and_the_rate_spans_the_last_few() {
        let (watch, mut reader) = watching(ALICE);
        let mut reads = 0_u32;
        for step in 0..=80_u32 {
            let bytes = u64::from(step).saturating_mul(400);
            reader.follow(Duration::from_millis(100).saturating_mul(step), || {
                reads = reads.saturating_add(1);
                of(vec![track(ALICE, TrackKind::Microphone, bytes, 0)])
            });
        }
        assert_eq!(reads, 9, "every 900 ms over 8 s");
        assert_eq!(tracks(&watch), Some(vec![(Carries::Voice, 32, None)]));
        assert!(reader.readings.len() <= KEPT);
    }

    #[test]
    fn silence_is_told_of_a_camera_that_is_on_and_not_of_one_that_is_off() {
        for (cameras, told) in [
            (vec![device(ALICE)], vec![(Carries::Camera, 0, Some(0))]),
            (Vec::new(), Vec::new()),
        ] {
            let (watch, mut reader) = watching(ALICE);
            for second in 1..=2 {
                reader.follow(at(second), || Reading {
                    cameras: Some(cameras.clone()),
                    ..of(vec![track(ALICE, TrackKind::Camera, 500, 5)])
                });
            }
            assert_eq!(tracks(&watch), Some(told));
        }
    }

    #[test]
    fn the_users_own_connection_is_what_this_device_sends() {
        let (watch, mut reader) = watching(ME);
        for second in 1..=2 {
            reader.follow(at(second), || Reading {
                outbound: vec![OutboundLink {
                    kind: TrackKind::Camera,
                    bytes_sent: second.saturating_mul(125_000),
                    jitter_ms: None,
                    packet_loss_pct: Some(7.0),
                    rtt_ms: Some(90.0),
                }],
                ..of(vec![track(ME, TrackKind::Microphone, 0, 0)])
            });
        }
        assert_eq!(tracks(&watch), Some(vec![(Carries::Camera, 1_000, None)]));
        let vm = watch.vm().snapshot();
        assert!(vm.as_ref().as_ref().is_some_and(|vm| vm.own));
    }

    #[test]
    fn tracks_without_figures_are_not_called_silence() {
        let (watch, mut reader) = watching(ALICE);
        let bare = InboundTrackStats {
            kind: None,
            bytes_received: None,
            ..track(ALICE, TrackKind::Camera, 0, 90)
        };
        for second in 1..=2 {
            reader.follow(at(second), || of(vec![bare.clone()]));
        }
        let vm = watch.vm().snapshot();
        assert!(vm.as_ref().as_ref().is_some_and(|vm| vm.unmeasured));
    }

    #[test]
    fn watching_someone_else_starts_afresh() {
        let (watch, mut reader) = watching(ALICE);
        for second in 1..=2 {
            reader.follow(at(second), || {
                of(vec![track(ALICE, TrackKind::Microphone, second, 0)])
            });
        }
        assert!(watch.vm().snapshot().is_some());
        watch.watch(Some(&UserId::new("@bob:x.test")));
        assert!(watch.vm().snapshot().is_none(), "Alice's figures stayed");
        reader.follow(at(3), Reading::default);
        assert!(watch.vm().snapshot().is_none(), "one reading is no rate");
        reader.follow(at(4), Reading::default);
        assert_eq!(tracks(&watch), Some(Vec::new()));
    }

    #[test]
    fn an_answer_about_the_last_person_is_dropped() {
        let (watch, _reader) = watching(ALICE);
        watch.answer(ConnectionVm {
            user: UserId::new("@bob:x.test"),
            own: false,
            unmeasured: false,
            tracks: Vec::new(),
            round_trip_ms: None,
        });
        assert!(watch.vm().snapshot().is_none());
    }

    #[test]
    fn the_figures_end_with_the_call() {
        let (watch, mut reader) = watching(ALICE);
        reader.follow(at(1), Reading::default);
        reader.follow(at(2), Reading::default);
        assert!(watch.vm().snapshot().is_some());
        drop(reader);
        assert!(watch.vm().snapshot().is_none());
    }
}
