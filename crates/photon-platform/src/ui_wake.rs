//! Waking the UI when something it shows has changed.
//!
//! The app draws a frame only when there is something new to draw (an input event, a finished
//! request, a sync update, a video frame), so that an idle window costs next to no CPU, GPU or
//! battery. Work that runs off the UI thread calls [`request`] after it hands the UI something
//! new; the app installs the hook that wakes its event loop with [`install`], and calls
//! [`frame_started`] at the top of every frame.
//!
//! Requests between two frames are coalesced: only the first one after a frame starts calls the
//! hook, so a producer may call [`request`] for every item it sends without flooding the event
//! loop. Before a hook is installed (tests, headless tools) a request does nothing.
//!
//! A new picture of a video asks with [`request_picture`] instead, or [`request_soon`] for a
//! running camera's, so that several cameras share frames. [`frame_started`] then says whether
//! anything but pictures is waiting, so a UI need not look through everything it shows for
//! each picture of a video.
//!
//! A channel or stream that the UI drains each frame can wake it by itself: poll it with
//! [`waker`] instead of a no-op waker, and the sender's next item calls [`request`].

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, PoisonError, RwLock};
use std::task::{Context, Wake, Waker};
use std::time::Duration;

use web_time::Instant;

type Hook = Arc<dyn Fn() + Send + Sync>;

static HOOK: RwLock<Option<Hook>> = RwLock::new(None);
/// Set by the first request after a frame started; cleared when the next frame starts.
static PENDING: AtomicBool = AtomicBool::new(false);
/// Set by each request for more than a video's picture; cleared when the next frame starts.
static CHANGED: AtomicBool = AtomicBool::new(false);
/// When the last frame started, in microseconds on [`micros`]'s clock, plus one; 0 before the
/// first.
static LAST_FRAME: AtomicU64 = AtomicU64::new(0);

/// How soon after a frame starts [`request_soon`] lets another be drawn: a little under one
/// picture of a 30 fps camera, so that a camera arriving a few milliseconds early still gets
/// a frame of its own.
pub const SOON: Duration = Duration::from_millis(25);

/// How many requests reached the hook, for telemetry.
static WAKES: AtomicU64 = AtomicU64::new(0);

/// What a frame has to show; see [`frame_started`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waiting {
    /// Something asked with [`request`]: anything the UI shows may have changed.
    Anything,
    /// At most new pictures of videos: nothing else has changed since the last frame.
    Pictures,
}

/// Make `hook` the way [`request`] wakes the UI, replacing any earlier one.
pub fn install(hook: impl Fn() + Send + Sync + 'static) {
    *HOOK.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(hook));
    // A request made before the hook existed was lost; the first frame shows its result.
    PENDING.store(false, Ordering::Release);
}

/// Remove the hook; later requests do nothing until another is installed.
pub fn uninstall() {
    *HOOK.write().unwrap_or_else(PoisonError::into_inner) = None;
}

/// Ask for a frame because something the UI shows has changed. Cheap and callable from any
/// thread; calls the hook at most once between two frames.
pub fn request() {
    // Before `PENDING`, so that the frame which answers this request sees it.
    CHANGED.store(true, Ordering::Release);
    wake();
}

/// [`request`], when all that changed is a video's picture waiting in its
/// [`FrameSlot`](crate::call_media::FrameSlot).
pub fn request_picture() {
    wake();
}

/// Call the hook, unless a frame is already on its way.
fn wake() {
    if PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    let hook = HOOK
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map(Arc::clone);
    if let Some(hook) = hook {
        WAKES.fetch_add(1, Ordering::Relaxed);
        hook();
    }
}

/// [`request_picture`], for pictures that come again and again on their own (a camera's):
/// asks for a frame only if none started within [`SOON`].
///
/// Each camera in a call has its own rhythm, so with a plain request two of them at 30 fps
/// draw the window 60 times a second, and every frame costs the whole window. A picture that
/// does not ask is still waiting where the UI looks, and is drawn by the next frame, which
/// the next picture of any camera asks for. Never use it for a thing that may not come again:
/// nothing else would draw it.
pub fn request_soon() {
    if !just_drew(LAST_FRAME.load(Ordering::Relaxed), micros()) {
        request_picture();
    }
}

/// Whether a frame that started at `last` (as [`LAST_FRAME`] keeps it) is within [`SOON`] of
/// `now`.
fn just_drew(last: u64, now: u64) -> bool {
    last.checked_sub(1)
        .is_some_and(|last| Duration::from_micros(now.saturating_sub(last)) < SOON)
}

/// Microseconds since the first look at this clock.
fn micros() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    u64::try_from(START.get_or_init(Instant::now).elapsed().as_micros()).unwrap_or(u64::MAX)
}

/// Called by the app as a frame starts: the frame picks up everything requested so far, so the
/// next request must wake the UI again.
///
/// Says what was requested, for a UI that shows a video's new picture without looking at
/// anything else.
pub fn frame_started() -> Waiting {
    LAST_FRAME.store(micros().saturating_add(1), Ordering::Relaxed);
    // A swap, not a store: it takes in the last request, and so the `CHANGED` set before it.
    PENDING.swap(false, Ordering::AcqRel);
    if CHANGED.swap(false, Ordering::AcqRel) {
        Waiting::Anything
    } else {
        Waiting::Pictures
    }
}

/// Whether nothing but videos' pictures is waiting for the next frame.
///
/// For the hook, which may wake a UI in a cheaper way for those. [`frame_started`] still has the
/// last word, as a change may come in between.
#[must_use]
pub fn only_pictures() -> bool {
    !CHANGED.load(Ordering::Acquire)
}

/// How many requests have woken the UI since start-up.
#[must_use]
pub fn wakes() -> u64 {
    WAKES.load(Ordering::Relaxed)
}

/// A [`Waker`] that calls [`request`] when woken.
struct UiWaker;

impl Wake for UiWaker {
    fn wake(self: Arc<Self>) {
        request();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        request();
    }
}

/// A waker that asks for a frame when woken, for polling the UI's channels and streams.
#[must_use]
pub fn waker() -> Waker {
    Waker::from(Arc::new(UiWaker))
}

/// Poll `poll` once with [`waker`], so that whatever it waits on wakes the UI when it is ready.
pub fn poll_once<T>(poll: impl FnOnce(&mut Context<'_>) -> std::task::Poll<T>) -> Option<T> {
    let waker = waker();
    match poll(&mut Context::from_waker(&waker)) {
        std::task::Poll::Ready(value) => Some(value),
        std::task::Poll::Pending => None,
    }
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    reason = "tests over small fixed numbers"
)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    // One test, because the hook is process-wide and tests run in parallel.
    #[test]
    fn requests_between_two_frames_wake_the_ui_once() {
        request(); // No hook yet: nothing to call, and nothing breaks.
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        install(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        });

        request();
        request();
        request();
        assert_eq!(calls.load(Ordering::SeqCst), 1, "coalesced until the frame starts");

        frame_started();
        request();
        assert_eq!(calls.load(Ordering::SeqCst), 2, "a new frame needs a new wake");

        frame_started();
        waker().wake_by_ref();
        assert_eq!(calls.load(Ordering::SeqCst), 3, "the waker asks for a frame");

        frame_started();
        assert_eq!(poll_once(|_| std::task::Poll::Ready(7)), Some(7));
        assert_eq!(poll_once(|cx| {
            cx.waker().wake_by_ref();
            std::task::Poll::<()>::Pending
        }), None);
        assert_eq!(calls.load(Ordering::SeqCst), 4, "poll_once hands its waker on");

        frame_started();
        request_soon();
        assert_eq!(calls.load(Ordering::SeqCst), 4, "a frame has only just started");
        std::thread::sleep(SOON);
        request_soon();
        assert_eq!(calls.load(Ordering::SeqCst), 5, "the last frame is long enough ago");

        assert_eq!(frame_started(), Waiting::Pictures, "only a camera asked");
        request_picture();
        assert_eq!(calls.load(Ordering::SeqCst), 6, "a picture need not wait for another");
        assert_eq!(frame_started(), Waiting::Pictures);
        request_picture();
        assert!(only_pictures());
        request();
        assert!(!only_pictures());
        assert_eq!(calls.load(Ordering::SeqCst), 7, "one frame shows both");
        assert_eq!(frame_started(), Waiting::Anything, "a change behind a picture is not lost");
        assert_eq!(frame_started(), Waiting::Pictures, "the last frame took the change in");

        uninstall();
        frame_started();
        request();
        assert_eq!(calls.load(Ordering::SeqCst), 7, "no hook, no call");
        frame_started();
    }

    #[test]
    fn two_cameras_out_of_step_draw_one_frame_for_each_picture_of_one() {
        // Thirty pictures a second each, the second camera's half way between the first's,
        // every picture up to 4 ms early or late.
        let jitter = |n: u64| [0, 4_000, 1_000, 3_000, 2_000][usize::try_from(n % 5).unwrap_or(0)];
        let mut arrivals: Vec<u64> = (0..300)
            .flat_map(|n| [n * 33_333 + jitter(n), n * 33_333 + 16_666 + jitter(n * 3 + 1)])
            .collect();
        arrivals.sort_unstable();
        let (mut last, mut frames) = (0, 0);
        for now in arrivals {
            if !just_drew(last, now) {
                last = now + 1;
                frames += 1;
            }
        }
        assert!((290..=310).contains(&frames), "{frames} frames for 300 pictures each");
    }

    #[test]
    fn the_first_picture_asks_for_a_frame() {
        assert!(!just_drew(0, 0));
        assert!(just_drew(1, 0));
    }
}
