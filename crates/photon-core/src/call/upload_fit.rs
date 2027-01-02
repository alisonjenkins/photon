//! Fits the pictures this device sends to what its connection carries, so that voice is never
//! behind them in a queue.
//!
//! The transport estimates what the connection takes ([`MediaWriter::upload_kbps`]). Voice gets
//! its part first and the camera and the shared screen divide the rest. A picture with less data
//! than it was picked for first gets a lower bitrate, which costs nothing. Once it would look
//! poor at its size it is sent smaller, or in fewer of its sizes, and when even the smallest
//! does not fit it is left out. It shrinks at once and grows again only after the connection has
//! had room to spare for a while, as each change of size takes a keyframe.
//!
//! The SFU reports on the connection only while pictures reach it, and the estimate stands still
//! without reports. So a track that is left out is sent in its smallest way for a moment now and
//! then. Otherwise a connection that was bad once would never be found to be good again.
//!
//! [`MediaWriter::upload_kbps`]: photon_platform::call_media::MediaWriter::upload_kbps

use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::Instant;

use photon_platform::call_media::SentSize;
use photon_platform::call_media::TrackKind;

use super::video_quality::SendLimits;

/// Kept free for the microphone: its packets, and their headers, with room to spare.
const VOICE_KBPS: u32 = 64;
/// Kept free for what a share plays, which is sent in stereo.
const SHARE_SOUND_KBPS: u32 = 128;
/// A track that asked for nothing for so long is not sent any more.
pub(super) const GONE_AFTER: Duration = Duration::from_secs(2);
/// How long there has to be room for a larger picture before it is sent.
const GROW_AFTER: Duration = Duration::from_secs(4);
/// Nothing is sent of a picture that would get less.
const LEAST_KBPS: u32 = 50;
/// How long a track is left out before the connection is tried with the least of it. It doubles
/// with each trial in vain.
const FIRST_TRIAL_AFTER: Duration = Duration::from_secs(4);
const LONGEST_BETWEEN_TRIALS: Duration = Duration::from_secs(60);
/// How long such a trial lasts at the least: the SFU needs over a second of it to report, and a
/// picture grows only after [`GROW_AFTER`]. It goes on while the estimate is well above the
/// lowest of the trial, as the connection then takes what is sent.
const TRIAL_LASTS: Duration = Duration::from_secs(8);

/// What a track's pictures are sent in now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Fitted {
    /// The size of the full picture, its rate and its bitrate. The bitrate is 0 while the full
    /// size is not sent.
    pub limits: SendLimits,
    /// The bitrates of the sizes of [`SentSize::SMALLER`]; 0 for one that is not sent.
    pub smaller_kbps: [u32; 2],
    /// It gets less data than it was picked for.
    pub strained: bool,
    /// What the camera and the screen would take together if the connection carried it.
    pub wished_kbps: u32,
}

impl Fitted {
    /// The bitrate of `size`, 0 while it is not sent.
    pub(super) const fn kbps(&self, size: SentSize) -> u32 {
        let [half, quarter] = self.smaller_kbps;
        match size {
            SentSize::Full => self.limits.bitrate_kbps,
            SentSize::Half => half,
            SentSize::Quarter => quarter,
        }
    }

    /// All of it together.
    pub(super) const fn total(&self) -> u32 {
        let [half, quarter] = self.smaller_kbps;
        self.limits
            .bitrate_kbps
            .saturating_add(half)
            .saturating_add(quarter)
    }
}

/// One way of sending a picture, and the least data it is worth doing with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Step {
    max_size: (u32, u32),
    framerate: u32,
    /// How many of the largest sizes somebody receives are left out.
    left_out: usize,
    least_kbps: u32,
}

/// The camera's sizes and the least that each looks well with.
const CAMERA_SIZES: [((u32, u32), u32); 3] =
    [((1280, 720), 600), ((640, 360), 200), ((320, 180), LEAST_KBPS)];

/// A screen stays large, as its text has to be read, and gives up pictures a second instead.
const SCREEN_SIZES: [((u32, u32), u32, u32); 3] = [
    ((1920, 1080), 30, 900),
    ((1280, 720), 15, 300),
    ((1280, 720), 5, LEAST_KBPS),
];

/// What a track needs at the least as it was picked.
fn least_as_picked(track: TrackKind, picked: SendLimits) -> u32 {
    let pixels = |size: (u32, u32)| size.0.saturating_mul(size.1);
    let least = if track == TrackKind::Screen {
        SCREEN_SIZES
            .iter()
            .find(|(size, ..)| pixels(*size) <= pixels(picked.max_size))
            .map(|(.., least)| *least)
    } else {
        CAMERA_SIZES
            .iter()
            .find(|(size, _)| pixels(*size) <= pixels(picked.max_size))
            .map(|(_, least)| *least)
    };
    least.unwrap_or(LEAST_KBPS).min(picked.bitrate_kbps)
}

/// The ways to send `track`, from the best, when `received` sizes are wanted.
fn steps(track: TrackKind, picked: SendLimits, received: &[SentSize]) -> Vec<Step> {
    let as_picked = Step {
        max_size: picked.max_size,
        framerate: picked.framerate,
        left_out: 0,
        least_kbps: least_as_picked(track, picked),
    };
    if received != [SentSize::Full] {
        return steps_in_sizes(as_picked, picked, received);
    }
    let smaller: Vec<((u32, u32), u32, u32)> = if track == TrackKind::Screen {
        SCREEN_SIZES.to_vec()
    } else {
        CAMERA_SIZES
            .map(|(size, least)| (size, picked.framerate, least))
            .to_vec()
    };
    let below = smaller
        .into_iter()
        .filter(|(size, _, least)| {
            *least < as_picked.least_kbps
                && size.0 <= picked.max_size.0
                && size.1 <= picked.max_size.1
        })
        .map(|(max_size, framerate, least_kbps)| Step {
            max_size,
            framerate: framerate.min(picked.framerate),
            left_out: 0,
            least_kbps,
        });
    std::iter::once(as_picked).chain(below).collect()
}

/// The ways to send a track in several sizes: without the largest, then without the next. The
/// SFU takes each size by its name, so what a size measures has to stay.
fn steps_in_sizes(as_picked: Step, picked: SendLimits, received: &[SentSize]) -> Vec<Step> {
    (0..received.len())
        .filter_map(|left_out| {
            let (largest, below) = received.get(left_out..)?.split_first()?;
            let below: u32 = below
                .iter()
                .map(|size| size.bitrate_kbps(picked.bitrate_kbps))
                .sum();
            let own = if below == 0 {
                LEAST_KBPS
            } else {
                // Less than this looks no better than the next size does.
                largest.bitrate_kbps(picked.bitrate_kbps) / 2
            };
            Some(Step {
                left_out,
                least_kbps: below.saturating_add(own),
                ..as_picked
            })
        })
        .collect()
}

/// What one track does now.
#[derive(Debug, Default)]
struct Track {
    /// What it would take, and when it last said so.
    wished: Option<(u32, Instant)>,
    /// How many of its [`steps`] down it is; as many as there are of them while nothing of it
    /// is sent.
    down: usize,
    /// Since when there is room for a step up.
    roomy_since: Option<Instant>,
    /// Since when nothing of it fits, or since the last trial, and how long to wait for the next.
    left_out: Option<(Instant, Duration)>,
    /// The lowest estimate of the trial that runs.
    lowest: Option<u32>,
    /// What it was given last, so that not every small change of the estimate reaches the
    /// encoder.
    given: u32,
}

impl Track {
    fn wish(&self, now: Instant) -> u32 {
        self.wished
            .filter(|(_, at)| now.saturating_duration_since(*at) < GONE_AFTER)
            .map_or(0, |(kbps, _)| kbps)
    }

    /// Goes down to what `kbps` carries, or up once it has carried more for a while.
    fn step(&mut self, steps: &[Step], kbps: u32, now: Instant) {
        self.down = self.down.min(steps.len());
        let fits = |spare: u32| {
            steps
                .iter()
                .position(|step| step.least_kbps.saturating_add((step.least_kbps / 4).saturating_mul(spare)) <= kbps)
                .unwrap_or(steps.len())
        };
        let (fitting, roomy) = (fits(0), fits(1));
        if fitting > self.down {
            self.down = fitting;
        }
        if roomy >= self.down {
            self.roomy_since = None;
            return;
        }
        let since = *self.roomy_since.get_or_insert(now);
        if now.saturating_duration_since(since) >= GROW_AFTER {
            self.down = roomy;
            self.roomy_since = None;
        }
    }

    /// Whether the least of a track that does not fit in `upload` is sent now, to learn of the
    /// connection.
    fn tries(&mut self, steps: &[Step], upload: u32, now: Instant) -> bool {
        if self.down < steps.len() {
            self.left_out = None;
            self.lowest = None;
            return false;
        }
        let (since, wait) = *self.left_out.get_or_insert((now, FIRST_TRIAL_AFTER));
        let Some(trying) = now.saturating_duration_since(since).checked_sub(wait) else {
            return false;
        };
        let lowest = self.lowest.map_or(upload, |lowest| lowest.min(upload));
        self.lowest = Some(lowest);
        if trying < TRIAL_LASTS || upload > lowest.saturating_add(lowest / 4) {
            return true;
        }
        self.left_out = Some((now, wait.saturating_mul(2).min(LONGEST_BETWEEN_TRIALS)));
        self.lowest = None;
        false
    }

    /// `kbps`, or what was given last if that is about the same and still fits.
    const fn settle(&mut self, kbps: u32, wished: u32) -> u32 {
        let about_the_same = kbps >= self.given && kbps.saturating_sub(self.given) <= self.given / 10;
        if kbps == wished || !about_the_same {
            self.given = kbps;
        }
        self.given
    }
}

/// How the camera and a shared screen are fitted to the connection; see the module.
#[derive(Debug, Default)]
pub(super) struct UploadFit(Mutex<Tracks>);

#[derive(Debug, Default)]
struct Tracks {
    camera: Track,
    screen: Track,
}

impl UploadFit {
    /// How `track` is sent from now on, which was picked to be sent as `picked` and is
    /// `received` in these sizes, from the largest. `upload` is what the connection carries of
    /// everything in kbit/s, or `None` while nobody knows.
    pub(super) fn fit(
        &self,
        track: TrackKind,
        picked: SendLimits,
        received: &[SentSize],
        upload: Option<u32>,
        now: Instant,
    ) -> Fitted {
        let wish: u32 = received
            .iter()
            .map(|size| size.bitrate_kbps(picked.bitrate_kbps))
            .sum();
        let mut tracks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Tracks { camera, screen } = &mut *tracks;
        let is_screen = track == TrackKind::Screen;
        let (own, other) = if is_screen {
            (screen, camera)
        } else {
            (camera, screen)
        };
        own.wished = Some((wish, now));
        let others = other.wish(now);
        let wished_kbps = wish.saturating_add(others);
        let screen_runs = is_screen || others > 0;
        let given = upload.map_or(wish, |upload| {
            let voice = if screen_runs {
                VOICE_KBPS.saturating_add(SHARE_SOUND_KBPS)
            } else {
                VOICE_KBPS
            };
            // A tenth is left, so that the queue empties and the estimate can grow.
            let pictures = upload.saturating_sub(upload / 10).saturating_sub(voice);
            // The screen is what everybody looks at while there is one.
            let share = if others == 0 {
                pictures
            } else if is_screen {
                pictures.saturating_sub(others.min(pictures / 4))
            } else {
                pictures.saturating_sub(others).max(pictures / 4)
            };
            share.min(wish)
        });
        let steps = steps(track, picked, received);
        if upload.is_some() {
            own.step(&steps, given, now);
        } else {
            own.down = 0;
        }
        let settled = own.settle(given, wish);
        let (step, given) = match steps.last() {
            Some(least) if upload.is_some_and(|upload| own.tries(&steps, upload, now)) => {
                (Some(least), least.least_kbps)
            }
            _ => (steps.get(own.down), settled),
        };
        let fitted = divide(step, picked, received, given, wished_kbps);
        drop(tracks);
        fitted
    }
}

/// `given` kbit/s, for the sizes that `step` leaves: each its own from the smallest, and the
/// rest for the largest.
fn divide(
    step: Option<&Step>,
    picked: SendLimits,
    received: &[SentSize],
    given: u32,
    wished_kbps: u32,
) -> Fitted {
    let mut fitted = Fitted {
        limits: SendLimits {
            bitrate_kbps: 0,
            ..picked
        },
        smaller_kbps: [0; 2],
        strained: true,
        wished_kbps,
    };
    let Some(step) = step else {
        return fitted;
    };
    fitted.limits.max_size = step.max_size;
    fitted.limits.framerate = step.framerate;
    let mut left = given;
    for size in received.iter().skip(step.left_out).rev() {
        let kbps = size.bitrate_kbps(picked.bitrate_kbps).min(left);
        left = left.saturating_sub(kbps);
        let [half, quarter] = &mut fitted.smaller_kbps;
        match size {
            SentSize::Full => fitted.limits.bitrate_kbps = kbps,
            SentSize::Half => *half = kbps,
            SentSize::Quarter => *quarter = kbps,
        }
    }
    let wish: u32 = received
        .iter()
        .map(|size| size.bitrate_kbps(picked.bitrate_kbps))
        .sum();
    fitted.strained = fitted.total() < wish;
    fitted
}

#[cfg(test)]
mod tests {
    use super::super::video_quality::VideoQuality;
    use super::*;

    const CAMERA: SendLimits = VideoQuality::Standard.camera();
    const SCREEN: SendLimits = VideoQuality::Standard.screen();
    const FULL: [SentSize; 1] = [SentSize::Full];

    struct Call {
        fit: UploadFit,
        now: Instant,
    }

    impl Call {
        fn new() -> Self {
            Self {
                fit: UploadFit::default(),
                now: Instant::now(),
            }
        }

        fn camera(&self, upload: impl Into<Option<u32>>) -> Fitted {
            self.camera_in(&FULL, upload)
        }

        fn camera_in(&self, received: &[SentSize], upload: impl Into<Option<u32>>) -> Fitted {
            self.fit
                .fit(TrackKind::Camera, CAMERA, received, upload.into(), self.now)
        }

        fn screen(&self, upload: impl Into<Option<u32>>) -> Fitted {
            self.fit
                .fit(TrackKind::Screen, SCREEN, &FULL, upload.into(), self.now)
        }

        fn later(&mut self, seconds: u64) {
            self.now = self
                .now
                .checked_add(Duration::from_secs(seconds))
                .unwrap_or(self.now);
        }
    }

    #[test]
    fn a_picture_is_sent_as_picked_while_nobody_knows_the_connection_or_it_has_room() {
        let call = Call::new();
        for upload in [None, Some(10_000), Some(1_750)] {
            let fitted = call.camera(upload);
            assert_eq!(fitted.limits, CAMERA, "{upload:?}");
            assert!(!fitted.strained);
            assert_eq!(fitted.wished_kbps, 1_500);
        }
    }

    #[test]
    fn a_lower_bitrate_comes_first_and_then_a_smaller_picture_and_then_none() {
        let call = Call::new();
        let sent = |upload| {
            let Fitted { limits, strained, .. } = call.camera(upload);
            assert!(strained);
            (limits.max_size, limits.bitrate_kbps)
        };
        assert_eq!(sent(1_000), ((1280, 720), 836));
        assert_eq!(sent(600), ((640, 360), 476));
        assert_eq!(sent(200), ((320, 180), 116));
        assert_eq!(sent(100).1, 0, "voice has it alone");
    }

    #[test]
    fn voice_has_room_at_every_speed() {
        for upload in 0..3_000 {
            let call = Call::new();
            let pictures = call.camera(upload).total();
            assert!(pictures == 0 || pictures + VOICE_KBPS <= upload, "{upload}");
            let call = Call::new();
            call.camera(upload);
            let (screen, camera) = (call.screen(upload).total(), call.camera(upload).total());
            let sound = VOICE_KBPS + SHARE_SOUND_KBPS;
            assert!(screen + camera == 0 || screen + camera + sound <= upload, "{upload}");
        }
    }

    #[test]
    fn a_picture_grows_only_after_a_while_of_room() {
        let mut call = Call::new();
        assert_eq!(call.camera(600).limits.max_size, (640, 360));
        call.later(1);
        assert_eq!(call.camera(3_000).limits.max_size, (640, 360));
        call.later(2);
        assert_eq!(call.camera(600).limits.max_size, (640, 360), "it was short");
        call.later(2);
        assert_eq!(call.camera(3_000).limits.max_size, (640, 360));
        call.later(4);
        assert_eq!(call.camera(3_000).limits, CAMERA);
    }

    #[test]
    fn a_picture_that_does_not_fit_is_tried_now_and_then_and_ever_less_often() {
        let mut call = Call::new();
        let mut sent = Vec::new();
        for second in 0..=100_u32 {
            let fitted = call.camera(100);
            if fitted.total() > 0 {
                assert_eq!(fitted.limits.max_size, (320, 180));
                assert_eq!(fitted.total(), LEAST_KBPS);
                assert!(fitted.strained);
                sent.push(second);
            }
            call.later(1);
        }
        let tried: Vec<u32> = [4..12, 20..28, 44..52, 84..92].into_iter().flatten().collect();
        assert_eq!(sent, tried);
    }

    #[test]
    fn a_picture_comes_back_once_a_trial_finds_room() {
        let mut call = Call::new();
        assert_eq!(call.camera(100).total(), 0);
        call.later(4);
        assert_eq!(call.camera(100).total(), LEAST_KBPS);
        call.later(2);
        assert_eq!(call.camera(600).total(), LEAST_KBPS, "not for a moment of room");
        call.later(4);
        assert_eq!(call.camera(600).limits.max_size, (640, 360));
        call.later(60);
        assert_eq!(call.camera(100).total(), 0, "it waits again before the next trial");
    }

    #[test]
    fn a_trial_goes_on_while_the_connection_takes_it() {
        let mut call = Call::new();
        call.camera(100);
        call.later(4);
        for upload in [100, 40, 45, 60, 70, 75, 80, 80, 80] {
            assert_eq!(call.camera(upload).total(), LEAST_KBPS, "{upload}");
            call.later(2);
        }
        assert_eq!(call.camera(45).total(), 0, "it fell again");
    }

    #[test]
    fn a_picture_that_nobody_receives_is_not_tried() {
        let mut call = Call::new();
        for _ in 0..20 {
            assert_eq!(call.camera_in(&[], 100).total(), 0);
            call.later(1);
        }
    }

    #[test]
    fn a_picture_that_only_just_fits_does_not_grow() {
        let mut call = Call::new();
        call.camera(600);
        for _ in 0..10 {
            call.later(1);
            // 656 for the camera: 720p can do with it, but not with a little less.
            assert_eq!(call.camera(800).limits.max_size, (640, 360));
        }
    }

    #[test]
    fn small_changes_up_do_not_reach_the_encoder_and_any_down_do() {
        let call = Call::new();
        let first = call.camera(1_000).limits.bitrate_kbps;
        assert_eq!(call.camera(1_050).limits.bitrate_kbps, first);
        assert!(call.camera(1_200).limits.bitrate_kbps > first);
        assert!(call.camera(990).limits.bitrate_kbps < first);
    }

    #[test]
    fn the_largest_size_goes_first_and_the_others_keep_what_they_measure() {
        let sent = |upload: u32| {
            let fitted = Call::new().camera_in(&SentSize::ALL, upload);
            assert_eq!(fitted.limits.max_size, CAMERA.max_size);
            SentSize::ALL.map(|size| fitted.kbps(size))
        };
        assert_eq!(sent(3_000), [1_500, 500, 166]);
        assert_eq!(sent(1_800), [890, 500, 166]);
        assert_eq!(sent(1_200), [0, 500, 166]);
        assert_eq!(sent(700), [0, 400, 166]);
        assert_eq!(sent(300), [0, 0, 166]);
        assert_eq!(sent(100), [0, 0, 0]);
    }

    #[test]
    fn a_screen_has_more_of_the_connection_than_the_camera_and_what_it_leaves() {
        let call = Call::new();
        call.camera(2_000);
        let (screen, camera) = (call.screen(2_000), call.camera(2_000));
        assert_eq!(screen.limits.bitrate_kbps, 1_206);
        assert_eq!(camera.limits.bitrate_kbps, 402);
        assert_eq!(screen.wished_kbps, 4_000);
        // The screen has all it wants, so the camera gets the rest.
        let (screen, camera) = (call.screen(4_200), call.camera(4_200));
        assert_eq!(screen.limits, SCREEN);
        assert_eq!(camera.limits.bitrate_kbps, 1_088);
    }

    #[test]
    fn a_screen_gives_up_pictures_a_second_before_it_gets_hard_to_read() {
        let sent = |upload| {
            let limits = Call::new().screen(upload).limits;
            (limits.max_size, limits.framerate)
        };
        assert_eq!(sent(1_500), ((1920, 1080), 30));
        assert_eq!(sent(900), ((1280, 720), 15));
        assert_eq!(sent(400), ((1280, 720), 5));
    }

    #[test]
    fn a_track_that_stopped_leaves_its_part_to_the_other() {
        let mut call = Call::new();
        call.screen(2_000);
        assert_eq!(call.camera(2_000).limits.bitrate_kbps, 402);
        call.later(3);
        let camera = call.camera(2_000);
        assert_eq!((camera.limits.bitrate_kbps, camera.wished_kbps), (1_500, 1_500));
    }

    /// Low bandwidth mode asks for little, and gets it as it is.
    #[test]
    fn a_picture_that_was_picked_small_is_not_made_smaller_while_it_fits() {
        let call = Call::new();
        let picked = SendLimits {
            max_size: (320, 180),
            bitrate_kbps: 150,
            framerate: 30,
        };
        let fit = |upload| {
            call.fit
                .fit(TrackKind::Camera, picked, &FULL, Some(upload), call.now)
                .limits
        };
        assert_eq!(fit(300), picked);
        assert_eq!(fit(200).bitrate_kbps, 116);
    }
}
