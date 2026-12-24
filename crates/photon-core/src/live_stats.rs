//! The live connection readout: turns the media's readings into one row per device while the
//! user has it open, and does nothing at all while it is closed.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::time::Duration;

use photon_api::Observable;
use photon_api::UserId;
use photon_api::live_stats::LiveStatsVm;
use photon_api::live_stats::PersonStats;
use photon_api::live_stats::PictureStats;
use photon_platform::call_media::TrackId;
use photon_platform::call_media::TrackKind;
use photon_platform::track_reading::TrackReading;

use crate::request_ui_wake;

/// The least time between two readings. A little under the call loop's one second, so that a
/// tick that comes early does not skip a whole turn.
const PACE: Duration = Duration::from_millis(900);

/// The readout of the running call, shared by the call task, which measures, and the API,
/// which opens and closes it.
pub struct LiveStats {
    vm: Observable<LiveStatsVm>,
    /// Held across every publish, so a reading taken as the user closes the readout cannot
    /// open it again.
    gauge: Mutex<Option<Gauge>>,
}

impl std::fmt::Debug for LiveStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveStats")
            .field("vm", &self.vm)
            .finish_non_exhaustive()
    }
}

impl Default for LiveStats {
    fn default() -> Self {
        Self {
            vm: Observable::new(LiveStatsVm::Closed, request_ui_wake),
            gauge: Mutex::new(None),
        }
    }
}

impl LiveStats {
    pub const fn vm(&self) -> &Observable<LiveStatsVm> {
        &self.vm
    }

    fn gauge(&self) -> MutexGuard<'_, Option<Gauge>> {
        self.gauge.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Open or close the readout. Opening one that is open changes nothing.
    pub fn show(&self, open: bool) {
        let mut gauge = self.gauge();
        if gauge.is_some() == open {
            return;
        }
        *gauge = open.then(Gauge::default);
        self.publish(if open {
            LiveStatsVm::Measuring
        } else {
            LiveStatsVm::Closed
        });
        drop(gauge);
        tracing::info!(open, "the live connection readout");
    }

    /// The call's connection was made anew: what was measured on the old one no longer holds.
    pub fn restart(&self) {
        let mut gauge = self.gauge();
        if gauge.is_some() {
            *gauge = Some(Gauge::default());
            self.publish(LiveStatsVm::Measuring);
        }
        drop(gauge);
    }

    /// Measure again at `now` if the readout is open and due. `read` is called only then.
    pub fn follow(&self, now: Duration, read: impl FnOnce() -> Option<Vec<TrackReading>>) {
        if !self.gauge().as_ref().is_some_and(|gauge| gauge.is_due(now)) {
            return;
        }
        // Not under the lock: the media takes locks of its own.
        let readings = read();
        let mut gauge = self.gauge();
        if let Some(open) = gauge.as_mut() {
            let shown = readings.map_or(LiveStatsVm::NotMeasured, |readings| {
                open.measure(now, &readings)
            });
            self.publish(shown);
        }
        drop(gauge);
    }

    fn publish(&self, vm: LiveStatsVm) {
        if *self.vm.snapshot() != vm {
            self.vm.publish(vm);
        }
    }
}

/// What an open readout remembers from one reading to the next.
#[derive(Debug, Default)]
struct Gauge {
    last: Option<Duration>,
    /// Each video track's frame count at `last`.
    frames: HashMap<TrackId, u64>,
}

impl Gauge {
    fn is_due(&self, now: Duration) -> bool {
        self.last
            .is_none_or(|last| now.saturating_sub(last) >= PACE)
    }

    fn measure(&mut self, now: Duration, readings: &[TrackReading]) -> LiveStatsVm {
        let elapsed = self.last.map(|last| now.saturating_sub(last));
        let mut people = BTreeMap::<(&str, &str), PersonStats>::new();
        for reading in readings {
            let fps = elapsed.and_then(|elapsed| {
                let before = self.frames.get(&reading.track_id)?;
                frame_rate(reading.frames.checked_sub(*before)?, elapsed)
            });
            let who = &reading.participant;
            let person = people
                .entry((&who.user_id, &who.device_id))
                .or_insert_with(|| nothing_from(&who.user_id));
            add(person, reading, fps);
        }
        self.last = Some(now);
        self.frames = readings
            .iter()
            .filter(|reading| is_video(reading.kind))
            .map(|reading| (reading.track_id.clone(), reading.frames))
            .collect();
        LiveStatsVm::People(name_devices(people))
    }
}

/// Says which device each row is of, for those people heard from more than one.
fn name_devices(people: BTreeMap<(&str, &str), PersonStats>) -> Arc<[PersonStats]> {
    let mut devices = HashMap::<&str, usize>::new();
    for (user, _) in people.keys() {
        let count = devices.entry(user).or_default();
        *count = count.saturating_add(1);
    }
    people
        .into_iter()
        .map(|((user, device), stats)| PersonStats {
            device: (devices.get(user) > Some(&1)).then(|| Arc::from(device)),
            ..stats
        })
        .collect()
}

fn nothing_from(user: &str) -> PersonStats {
    PersonStats {
        user: UserId::new(user),
        device: None,
        round_trip_ms: None,
        loss_pct: None,
        jitter_ms: None,
        kbps: None,
        camera: None,
        screen: None,
    }
}

fn add(person: &mut PersonStats, reading: &TrackReading, fps: Option<u32>) {
    person.round_trip_ms = person.round_trip_ms.max(reading.round_trip_ms.map(whole));
    person.jitter_ms = person.jitter_ms.max(reading.jitter_ms.map(whole));
    if let Some(loss) = reading.loss_pct.map(tenths) {
        person.loss_pct = Some(person.loss_pct.map_or(loss, |worst| worst.max(loss)));
    }
    if let Some(kbps) = reading.kbps {
        person.kbps = Some(person.kbps.unwrap_or_default().saturating_add(kbps));
    }
    let picture = Some(PictureStats {
        size: reading.size,
        fps,
    });
    match reading.kind {
        TrackKind::Camera => person.camera = picture,
        TrackKind::Screen => person.screen = picture,
        TrackKind::Microphone | TrackKind::ScreenAudio => {}
    }
}

const fn is_video(kind: TrackKind) -> bool {
    matches!(kind, TrackKind::Camera | TrackKind::Screen)
}

/// `None` when no time passed.
fn frame_rate(frames: u64, elapsed: Duration) -> Option<u32> {
    let ms = elapsed.as_millis();
    let half = ms.checked_div(2)?;
    let scaled = u128::from(frames).checked_mul(1_000)?.checked_add(half)?;
    u32::try_from(scaled.checked_div(ms)?).ok()
}

/// A time in milliseconds, whole. `as` holds a float outside the range at its nearest end.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
const fn whole(value: f32) -> u32 {
    value.round() as u32
}

fn tenths(value: f32) -> f32 {
    (value * 10.0).round() / 10.0
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use super::LiveStats;
    use photon_api::live_stats::LiveStatsVm;
    use photon_api::live_stats::PersonStats;
    use photon_api::live_stats::PictureStats;
    use photon_platform::call_media::ParticipantId;
    use photon_platform::call_media::TrackId;
    use photon_platform::call_media::TrackKind;
    use photon_platform::track_reading::TrackReading;
    use std::time::Duration;

    fn reading(device: &str, kind: TrackKind, track: &str, frames: u64) -> TrackReading {
        TrackReading {
            participant: ParticipantId {
                user_id: "@a:x.test".to_owned(),
                device_id: device.to_owned(),
            },
            kind,
            track_id: TrackId(track.to_owned()),
            round_trip_ms: None,
            loss_pct: None,
            jitter_ms: None,
            kbps: None,
            frames,
            size: None,
        }
    }

    const fn at(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn opened() -> LiveStats {
        let stats = LiveStats::default();
        stats.show(true);
        stats
    }

    fn people(stats: &LiveStats) -> Vec<PersonStats> {
        match &*stats.vm().snapshot() {
            LiveStatsVm::People(people) => people.to_vec(),
            other => panic!("no people shown: {other:?}"),
        }
    }

    fn camera_fps(stats: &LiveStats) -> Option<u32> {
        people(stats)
            .first()
            .and_then(|person| person.camera)
            .and_then(|camera| camera.fps)
    }

    #[test]
    fn a_closed_readout_never_reads_the_media() {
        let stats = LiveStats::default();
        stats.follow(at(0), || panic!("read while closed"));
        stats.show(true);
        stats.show(false);
        stats.follow(at(5_000), || panic!("read after closing"));
        assert_eq!(*stats.vm().snapshot(), LiveStatsVm::Closed);
    }

    #[test]
    fn closing_while_the_media_is_read_stays_closed() {
        let stats = opened();
        stats.follow(at(0), || {
            stats.show(false);
            Some(vec![reading("A", TrackKind::Camera, "TR_1", 1)])
        });
        assert_eq!(*stats.vm().snapshot(), LiveStatsVm::Closed);
    }

    #[test]
    fn it_reads_about_once_a_second_and_publishes_only_changes() {
        let stats = opened();
        let read = || Some(vec![reading("A", TrackKind::Microphone, "TR_1", 0)]);
        stats.follow(at(0), read);
        let version = stats.vm().version();
        stats.follow(at(500), || panic!("read again after half a second"));
        stats.follow(at(1_000), read);
        assert_eq!(stats.vm().version(), version, "the same numbers again");
    }

    #[test]
    fn a_transport_that_cannot_measure_says_so_and_one_with_no_tracks_shows_nobody() {
        let stats = opened();
        assert_eq!(*stats.vm().snapshot(), LiveStatsVm::Measuring);
        stats.follow(at(0), || None);
        assert_eq!(*stats.vm().snapshot(), LiveStatsVm::NotMeasured);
        stats.follow(at(1_000), || Some(Vec::new()));
        assert!(people(&stats).is_empty());
    }

    #[test]
    fn the_frame_rate_goes_by_the_time_that_really_passed() {
        let stats = opened();
        let camera = |track: &str, frames| {
            let track = track.to_owned();
            move || Some(vec![reading("A", TrackKind::Camera, &track, frames)])
        };
        stats.follow(at(0), camera("TR_1", 100));
        assert_eq!(camera_fps(&stats), None, "one reading has no rate");
        stats.follow(at(1_000), camera("TR_1", 130));
        assert_eq!(camera_fps(&stats), Some(30));
        stats.follow(at(4_000), camera("TR_1", 220));
        assert_eq!(camera_fps(&stats), Some(30), "a late tick");
        stats.follow(at(5_000), camera("TR_1", 220));
        assert_eq!(camera_fps(&stats), Some(0), "a frozen picture");
        stats.follow(at(6_000), camera("TR_2", 900));
        assert_eq!(camera_fps(&stats), None, "a new track");
        stats.follow(at(7_000), camera("TR_2", 5));
        assert_eq!(camera_fps(&stats), None, "a count that went back");
        stats.follow(at(8_000), camera("TR_2", 20));
        assert_eq!(camera_fps(&stats), Some(15));
    }

    #[test]
    fn a_new_connection_starts_measuring_over() {
        let stats = opened();
        let camera = |frames| move || Some(vec![reading("A", TrackKind::Camera, "TR_1", frames)]);
        stats.follow(at(0), camera(100));
        stats.restart();
        assert_eq!(*stats.vm().snapshot(), LiveStatsVm::Measuring);
        stats.follow(at(100), camera(130));
        assert_eq!(camera_fps(&stats), None);

        stats.show(false);
        stats.restart();
        assert_eq!(*stats.vm().snapshot(), LiveStatsVm::Closed);
    }

    #[test]
    fn a_device_shows_its_worst_link_its_whole_rate_and_each_picture() {
        let stats = opened();
        stats.follow(at(0), || {
            Some(vec![
                TrackReading {
                    round_trip_ms: Some(41.6),
                    loss_pct: Some(0.04),
                    jitter_ms: Some(9.5),
                    kbps: Some(40),
                    ..reading("A", TrackKind::Microphone, "TR_1", 0)
                },
                TrackReading {
                    round_trip_ms: Some(41.6),
                    loss_pct: Some(2.34),
                    jitter_ms: Some(3.2),
                    kbps: Some(1_500),
                    size: Some((1280, 720)),
                    ..reading("A", TrackKind::Camera, "TR_2", 0)
                },
                TrackReading {
                    size: Some((2560, 1440)),
                    ..reading("A", TrackKind::Screen, "TR_3", 0)
                },
            ])
        });
        let picture = |size| {
            Some(PictureStats {
                size: Some(size),
                fps: None,
            })
        };
        assert_eq!(
            people(&stats),
            [PersonStats {
                user: photon_api::UserId::new("@a:x.test"),
                device: None,
                round_trip_ms: Some(42),
                loss_pct: Some(2.3),
                jitter_ms: Some(10),
                kbps: Some(1_540),
                camera: picture((1280, 720)),
                screen: picture((2560, 1440)),
            }]
        );
    }

    #[test]
    fn a_person_in_the_call_twice_has_a_row_for_each_device() {
        let stats = opened();
        stats.follow(at(0), || {
            Some(vec![
                reading("B", TrackKind::Microphone, "TR_2", 0),
                reading("A", TrackKind::Microphone, "TR_1", 0),
            ])
        });
        let devices: Vec<Option<String>> = people(&stats)
            .iter()
            .map(|person| person.device.as_deref().map(str::to_owned))
            .collect();
        assert_eq!(devices, [Some("A".to_owned()), Some("B".to_owned())]);
    }
}
