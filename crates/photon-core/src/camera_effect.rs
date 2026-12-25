//! The camera's background effect in a call (spec 020 T073).
//!
//! The Camera page sets the backdrop in effect on a [`CameraEffectControl`], which every call
//! shares; the camera's encode worker holds a [`CameraEffectRunner`] that catches up with it
//! on each picture and runs the platform's effect in place, just before the encoder. With no
//! backdrop, no brightening and no softening, the camera takes the path it always did, untouched. An effect that cannot be made
//! or fails is dropped until the choice or the back-end changes, logged once, and the camera
//! goes on as captured.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use photon_api::camera_effects::{BlurStrength, CameraEffect, CameraFilter, Rgb};
use photon_platform::camera_effect::{
    Backdrop, CameraEffectBackends, FrameEffect, InFront, NoCameraEffects,
};
use photon_types::I420Frame;

use crate::call::controls::error_chain;
use crate::colour_filter::ColourFilter;
use crate::low_light::LowLight;
use crate::soft_focus::SoftFocus;

type Backends = Arc<dyn CameraEffectBackends + Send + Sync>;

struct Control {
    backdrop: Option<Backdrop>,
    in_front: InFront,
    /// Brighten the picture when the room is dark.
    brighten: bool,
    /// Soften skin.
    soften: bool,
    /// The colours of the picture.
    filter: CameraFilter,
    backends: Backends,
}

/// The backdrop every call's camera follows, and the back-end that makes it.
pub struct CameraEffectControl {
    state: Mutex<Control>,
    /// Bumped on every change, so the worker checks a number, not a lock, on each picture.
    version: AtomicU64,
}

impl std::fmt::Debug for CameraEffectControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CameraEffectControl")
            .field("backdrop", &self.backdrop())
            .field("version", &self.version.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

impl Default for CameraEffectControl {
    fn default() -> Self {
        Self {
            state: Mutex::new(Control {
                backdrop: None,
                in_front: InFront::default(),
                brighten: false,
                soften: false,
                filter: CameraFilter::None,
                backends: Arc::new(NoCameraEffects),
            }),
            version: AtomicU64::new(0),
        }
    }
}

impl CameraEffectControl {
    /// Put `backdrop` behind the person from the next picture; `None` sends the camera as
    /// it is.
    pub fn set(&self, backdrop: Option<Backdrop>) {
        let changed = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let changed = state.backdrop != backdrop;
            state.backdrop = backdrop;
            changed
        };
        if changed {
            self.version.fetch_add(1, Ordering::Release);
        }
    }

    /// Put the backdrop behind `in_front` from the next picture.
    pub fn set_in_front(&self, in_front: InFront) {
        let before = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut state.in_front, in_front)
        };
        if before != in_front {
            self.version.fetch_add(1, Ordering::Release);
        }
    }

    /// Brighten dark pictures from the next one on, or stop.
    pub fn set_brighten(&self, brighten: bool) {
        let before = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut state.brighten, brighten)
        };
        if before != brighten {
            self.version.fetch_add(1, Ordering::Release);
        }
    }

    /// Whether dark pictures are brightened now.
    #[must_use]
    pub fn brightens(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .brighten
    }

    /// Soften skin from the next picture on, or stop.
    pub fn set_soften(&self, soften: bool) {
        let before = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut state.soften, soften)
        };
        if before != soften {
            self.version.fetch_add(1, Ordering::Release);
        }
    }

    /// Whether skin is softened now.
    #[must_use]
    pub fn softens(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .soften
    }

    /// Send the picture in the colours of `filter` from the next one on.
    pub fn set_filter(&self, filter: CameraFilter) {
        let before = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut state.filter, filter)
        };
        if before != filter {
            self.version.fetch_add(1, Ordering::Release);
        }
    }

    /// The colours the picture is sent in now.
    #[must_use]
    pub fn filter(&self) -> CameraFilter {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .filter
    }

    /// Make effects with `backends` from the next picture; the one running now is dropped.
    pub fn set_backends(&self, backends: Backends) {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .backends = backends;
        self.version.fetch_add(1, Ordering::Release);
    }

    /// The backdrop the camera follows now.
    #[must_use]
    pub fn backdrop(&self) -> Option<Backdrop> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .backdrop
            .clone()
    }

    /// Who the backdrop goes behind now.
    #[must_use]
    pub fn in_front(&self) -> InFront {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .in_front
    }

    fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    fn snapshot(&self) -> (Option<Backdrop>, InFront, Backends) {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let backends = Arc::clone(&state.backends);
        (state.backdrop.clone(), state.in_front, backends)
    }
}

/// The backdrop `effect` stands for, where one is known without a picture to load; `None`
/// sends the camera as it is.
///
/// A replacement picture is loaded by the Camera page, which sets the backdrop itself
/// once it has the picture; until then the camera goes out as captured rather than blurred
/// or blanked as something else.
#[must_use]
pub const fn backdrop_for(effect: &CameraEffect) -> Option<Backdrop> {
    match effect {
        CameraEffect::Off | CameraEffect::Replace(_) => None,
        CameraEffect::Blur(strength) => Some(Backdrop::Blur {
            strong: matches!(strength, BlurStrength::Strong),
        }),
        CameraEffect::Remove(Rgb { red, green, blue }) => Some(Backdrop::Colour {
            red: *red,
            green: *green,
            blue: *blue,
        }),
    }
}

/// One camera worker's view of the control: the effect it made for the backdrop in effect.
pub struct CameraEffectRunner {
    control: Arc<CameraEffectControl>,
    /// The control's version the effect was made for; `None` before the first picture.
    seen: Option<u64>,
    effect: Option<Box<dyn FrameEffect>>,
    /// Brightens dark pictures, before the effect looks for the person in them.
    low_light: Option<LowLight>,
    /// Softens skin, once the picture is as bright as it will be.
    soft_focus: Option<SoftFocus>,
    /// Changes the colours last, so a background gets them too.
    filter: Option<ColourFilter>,
    /// When this worker first ran an effect: the clock for pictures that carry no time.
    started: Option<Instant>,
}

impl std::fmt::Debug for CameraEffectRunner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CameraEffectRunner")
            .field("seen", &self.seen)
            .field("running", &self.effect.is_some())
            .finish_non_exhaustive()
    }
}

impl CameraEffectRunner {
    #[must_use]
    pub const fn new(control: Arc<CameraEffectControl>) -> Self {
        Self {
            control,
            seen: None,
            effect: None,
            low_light: None,
            soft_focus: None,
            filter: None,
            started: None,
        }
    }

    /// Catch up with the control, and say whether anything is done to the next picture. When
    /// nothing is, the camera takes its usual path, untouched.
    pub fn refresh(&mut self) -> bool {
        let version = self.control.version();
        if self.seen != Some(version) {
            self.seen = Some(version);
            let (backdrop, in_front, backends) = self.control.snapshot();
            self.low_light = self
                .control
                .brightens()
                .then(|| self.low_light.take().unwrap_or_default());
            self.soft_focus = self
                .control
                .softens()
                .then(|| self.soft_focus.take().unwrap_or_default());
            self.filter = ColourFilter::of(self.control.filter());
            self.effect =
                backdrop.and_then(|backdrop| match backends.effect(&backdrop, in_front) {
                    Ok(effect) => Some(effect),
                    Err(error) => {
                        tracing::warn!(
                            error = %error_chain(&error),
                            ?backdrop,
                            "camera.effect unavailable; the camera is sent as it is"
                        );
                        None
                    }
                });
        }
        self.changes()
    }

    /// Whether anything is done to pictures.
    const fn changes(&self) -> bool {
        self.effect.is_some()
            || self.low_light.is_some()
            || self.soft_focus.is_some()
            || self.filter.is_some()
    }

    /// Brighten and soften `frame`, which reached the worker at `now`, if asked to, run the
    /// effect on it in place, and put the filter on what comes out. An effect that fails is
    /// dropped until the choice changes, and `frame` goes on as it was.
    ///
    /// A picture decoded or converted on the way here carries no time (0). It is given the
    /// time since this worker's first picture, so the effect can tell pictures apart: with
    /// every picture at 0 the effect read them all as one moment and never looked for the
    /// person again after the first (seen 2026-12-21: the mask stayed where it started).
    pub fn apply(&mut self, frame: &mut I420Frame, now: Instant) {
        if !self.changes() {
            return;
        }
        if frame.timestamp_us() == 0 {
            let started = *self.started.get_or_insert(now);
            let since = now.saturating_duration_since(started).as_micros();
            frame.set_timestamp_us(u64::try_from(since).unwrap_or(u64::MAX));
        }
        if let Some(low_light) = self.low_light.as_mut() {
            low_light.apply(frame);
        }
        if let Some(soft_focus) = self.soft_focus.as_mut() {
            soft_focus.apply(frame);
        }
        if let Some(effect) = self.effect.as_mut()
            && let Err(error) = effect.apply(frame)
        {
            tracing::warn!(
                error = %error_chain(&error),
                "camera.effect failed; the camera is sent as it is until the effect changes"
            );
            self.effect = None;
        }
        if let Some(filter) = &self.filter {
            filter.apply(frame);
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "tests fail loudly"
)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use photon_api::camera_effects::{BackgroundId, BlurStrength, CameraEffect, CameraFilter, Rgb};
    use photon_platform::camera_effect::{
        Backdrop, CameraEffectBackends, EffectError, FrameEffect, InFront,
    };
    use photon_types::I420Frame;

    use super::{CameraEffectControl, CameraEffectRunner, backdrop_for};

    /// Fills the luma plane with a byte, or fails after `fail_after` pictures; counts makes.
    struct Painter {
        made: Arc<AtomicUsize>,
        fail_after: Option<usize>,
    }

    struct Paint {
        value: u8,
        left: Option<usize>,
    }

    impl FrameEffect for Paint {
        fn apply(&mut self, frame: &mut I420Frame) -> Result<(), EffectError> {
            if let Some(left) = self.left.as_mut() {
                if *left == 0 {
                    return Err(EffectError::Backend {
                        source: "gave up".into(),
                    });
                }
                *left -= 1;
            }
            frame.planes_mut().0.fill(self.value);
            Ok(())
        }
    }

    impl CameraEffectBackends for Painter {
        fn effect(
            &self,
            backdrop: &Backdrop,
            in_front: InFront,
        ) -> Result<Box<dyn FrameEffect>, EffectError> {
            self.made.fetch_add(1, Ordering::Relaxed);
            let value = match backdrop {
                Backdrop::Blur { .. } if in_front == InFront::Everyone => 77,
                Backdrop::Blur { strong } => u8::from(*strong) + 1,
                Backdrop::Colour { red, .. } => *red,
                Backdrop::Picture(_) => 99,
            };
            Ok(Box::new(Paint {
                value,
                left: self.fail_after,
            }))
        }
    }

    fn frame() -> I420Frame {
        I420Frame::from_planes(2, 2, &[50; 4], &[128], &[128], 0).expect("valid frame")
    }

    fn luma(frame: &I420Frame) -> u8 {
        frame.y().first().copied().unwrap_or_default()
    }

    fn painted(fail_after: Option<usize>) -> (Arc<CameraEffectControl>, Arc<AtomicUsize>) {
        let control = Arc::new(CameraEffectControl::default());
        let made = Arc::new(AtomicUsize::new(0));
        control.set_backends(Arc::new(Painter {
            made: Arc::clone(&made),
            fail_after,
        }));
        (control, made)
    }

    #[test]
    fn each_effect_maps_to_its_backdrop_and_off_or_an_unloaded_picture_to_none() {
        assert_eq!(backdrop_for(&CameraEffect::Off), None);
        assert_eq!(
            backdrop_for(&CameraEffect::Blur(BlurStrength::Strong)),
            Some(Backdrop::Blur { strong: true })
        );
        let green = Rgb {
            red: 0,
            green: 200,
            blue: 0,
        };
        assert_eq!(
            backdrop_for(&CameraEffect::Remove(green)),
            Some(Backdrop::Colour {
                red: 0,
                green: 200,
                blue: 0
            })
        );
        let picture = CameraEffect::Replace(BackgroundId::BuiltIn(Arc::from("beach")));
        assert_eq!(backdrop_for(&picture), None);
    }

    /// Decoded camera pictures carry no time; the runner gives them the worker's, so the
    /// effect sees them as moments apart. A picture with its own time keeps it.
    #[test]
    fn a_picture_with_no_time_is_given_the_workers_clock() {
        let (control, _) = painted(None);
        let mut runner = CameraEffectRunner::new(Arc::clone(&control));
        control.set(Some(Backdrop::Blur { strong: false }));
        assert!(runner.refresh());
        let start = Instant::now();
        let mut first = frame();
        runner.apply(&mut first, start);
        let mut later = frame();
        runner.apply(&mut later, start + Duration::from_millis(100));
        assert_eq!((first.timestamp_us(), later.timestamp_us()), (0, 100_000));
        let mut timed = I420Frame::from_planes(2, 2, &[50; 4], &[128], &[128], 7).expect("valid");
        runner.apply(&mut timed, start + Duration::from_millis(200));
        assert_eq!(timed.timestamp_us(), 7);
    }

    #[test]
    fn with_no_backdrop_nothing_runs_and_the_picture_is_untouched() {
        let (control, made) = painted(None);
        let mut runner = CameraEffectRunner::new(control);
        assert!(!runner.refresh());
        let mut picture = frame();
        runner.apply(&mut picture, Instant::now());
        assert_eq!(luma(&picture), 50);
        assert_eq!(made.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_dark_picture_is_brightened_with_or_without_a_backdrop() {
        let (control, _) = painted(Some(0));
        let mut runner = CameraEffectRunner::new(Arc::clone(&control));
        control.set_brighten(true);
        assert!(runner.refresh());
        let mut alone = frame();
        runner.apply(&mut alone, Instant::now());
        assert!(luma(&alone) > 60, "{}", luma(&alone));

        // A backdrop that fails is dropped; the brightening goes on.
        control.set(Some(Backdrop::Blur { strong: false }));
        for _ in 0..2 {
            assert!(runner.refresh());
            let mut picture = frame();
            runner.apply(&mut picture, Instant::now());
            assert!(luma(&picture) > 60);
        }
        control.set_brighten(false);
        control.set(None);
        assert!(!runner.refresh());
    }

    #[test]
    fn skin_is_softened_while_asked_to_and_the_picture_untouched_otherwise() {
        let control = Arc::new(CameraEffectControl::default());
        let mut runner = CameraEffectRunner::new(Arc::clone(&control));
        assert!(!runner.refresh());
        let y: Vec<u8> = (0..32 * 32_u32)
            .map(|at| if at % 2 == 0 { 114 } else { 126 })
            .collect();
        let textured = I420Frame::from_planes(32, 32, &y, &[108; 256], &[152; 256], 0).unwrap();

        control.set_soften(true);
        assert!(runner.refresh());
        let mut picture = textured.clone();
        runner.apply(&mut picture, Instant::now());
        assert_ne!(picture.y(), textured.y());

        control.set_soften(false);
        assert!(!runner.refresh());
        let mut picture = textured.clone();
        runner.apply(&mut picture, Instant::now());
        assert_eq!(picture.y(), textured.y());
    }

    #[test]
    fn a_filter_colours_the_background_too_and_needs_none() {
        let (control, _) = painted(None);
        let mut runner = CameraEffectRunner::new(Arc::clone(&control));
        control.set_filter(CameraFilter::Warm);
        assert!(runner.refresh());
        let mut picture = frame();
        runner.apply(&mut picture, Instant::now());
        assert_ne!(picture.planes_mut().1, [128]);

        // One that makes everything vivid, over a backdrop of the shade 200.
        control.set_filter(CameraFilter::Vivid);
        let bright = Backdrop::Colour {
            red: 200,
            green: 0,
            blue: 0,
        };
        control.set(Some(bright));
        assert!(runner.refresh());
        let mut picture = frame();
        runner.apply(&mut picture, Instant::now());
        assert!(luma(&picture) > 200);

        control.set_filter(CameraFilter::None);
        control.set(None);
        assert!(!runner.refresh());
    }

    #[test]
    fn a_backdrop_is_made_once_and_followed_until_it_changes() {
        let (control, made) = painted(None);
        let mut runner = CameraEffectRunner::new(Arc::clone(&control));
        control.set(Some(Backdrop::Colour {
            red: 7,
            green: 0,
            blue: 0,
        }));
        for _ in 0..3 {
            assert!(runner.refresh());
            let mut picture = frame();
            runner.apply(&mut picture, Instant::now());
            assert_eq!(luma(&picture), 7);
        }
        assert_eq!(made.load(Ordering::Relaxed), 1);
        control.set(Some(Backdrop::Blur { strong: true }));
        assert!(runner.refresh());
        let mut picture = frame();
        runner.apply(&mut picture, Instant::now());
        assert_eq!(luma(&picture), 2);
        control.set(None);
        assert!(!runner.refresh());
    }

    #[test]
    fn who_is_in_front_is_followed_and_setting_the_same_changes_nothing() {
        let (control, made) = painted(None);
        control.set(Some(Backdrop::Blur { strong: false }));
        let mut runner = CameraEffectRunner::new(Arc::clone(&control));
        let mut shown = |in_front| {
            control.set_in_front(in_front);
            assert!(runner.refresh());
            let mut picture = frame();
            runner.apply(&mut picture, Instant::now());
            luma(&picture)
        };
        assert_eq!(shown(InFront::Nearest), 1);
        assert_eq!(shown(InFront::Everyone), 77);
        assert_eq!(shown(InFront::Everyone), 77);
        assert_eq!(made.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn a_failed_effect_is_dropped_until_the_choice_changes() {
        let (control, made) = painted(Some(1));
        let mut runner = CameraEffectRunner::new(Arc::clone(&control));
        control.set(Some(Backdrop::Blur { strong: false }));
        assert!(runner.refresh());
        runner.apply(&mut frame(), Instant::now());
        let mut failed = frame();
        runner.apply(&mut failed, Instant::now());
        assert_eq!(luma(&failed), 50, "sent as it was");
        assert!(!runner.refresh(), "dropped");
        control.set(Some(Backdrop::Blur { strong: true }));
        assert!(runner.refresh(), "made again for the new choice");
        assert_eq!(made.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn with_no_back_end_the_camera_goes_on_as_it_is() {
        let control = Arc::new(CameraEffectControl::default());
        control.set(Some(Backdrop::Blur { strong: false }));
        let mut runner = CameraEffectRunner::new(control);
        assert!(!runner.refresh());
    }
}
