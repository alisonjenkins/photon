//! The desktop's idle events, for showing someone as away (spec 018).
//!
//! [`os_idle_watch`] is the platform's [`IdleWatch`]: on Linux under Wayland, the compositor's
//! `ext-idle-notify-v1` events. Elsewhere there is none, and Photon leaves presence as the
//! person set it. [`follow`] starts a watch and keeps its latest news in an [`Idle`] a GUI
//! takes from on its next wake, then hands to the core's `notice_idle`.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use elementium_platform::{BoxAny, IdleWatch, ui_wake};

#[cfg(target_os = "linux")]
mod wayland;

/// How long without input before someone shows as away.
pub const IDLE_AFTER: Duration = Duration::from_mins(10);

/// The desktop's idle watch, or `None` on a platform that has none. Whether this desktop
/// session actually says is found out when watching starts.
#[must_use]
pub fn os_idle_watch() -> Option<Box<dyn IdleWatch>> {
    #[cfg(target_os = "linux")]
    {
        Some(Box::new(wayland::WaylandIdleWatch))
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// A running idle watch and its news.
pub struct Idle {
    /// The latest change not yet taken: `true` idle, `false` back.
    news: Arc<Mutex<Option<bool>>>,
    /// Keeps the watch running.
    _guard: BoxAny,
}

impl std::fmt::Debug for Idle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Idle").finish_non_exhaustive()
    }
}

impl Idle {
    /// The change since the last take, if any: `Some(true)` went idle, `Some(false)` came
    /// back. Only the latest counts, so idle then back before a take is `Some(false)`.
    #[must_use]
    pub fn take(&self) -> Option<bool> {
        self.news
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

/// Start `watch` with [`IDLE_AFTER`]. Each change is kept for [`Idle::take`] and wakes the
/// UI. `None` when the desktop does not say, which leaves presence as the person set it.
#[must_use]
pub fn follow(watch: &dyn IdleWatch) -> Option<Idle> {
    follow_after(watch, IDLE_AFTER)
}

/// [`follow`] with another wait, for tests.
#[must_use]
pub fn follow_after(watch: &dyn IdleWatch, after: Duration) -> Option<Idle> {
    let news = Arc::new(Mutex::new(None));
    let sink = Arc::clone(&news);
    let started = watch.watch(
        after,
        Arc::new(move |idle| {
            tracing::info!(idle, "the desktop says the person is idle or back");
            *sink.lock().unwrap_or_else(PoisonError::into_inner) = Some(idle);
            ui_wake::request();
        }),
    );
    match started {
        Ok(guard) => Some(Idle {
            news,
            _guard: guard,
        }),
        Err(error) => {
            tracing::info!(
                %error,
                cause = ?std::error::Error::source(&error),
                "no idle events from this desktop; presence stays as set"
            );
            None
        }
    }
}

#[cfg(all(test, feature = "fake"))]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use elementium_platform::fake::FakeIdleWatch;

    use super::*;

    #[test]
    fn the_latest_change_is_taken_once() {
        let watch = FakeIdleWatch::default();
        let idle = follow(&watch).unwrap_or_else(|| panic!("the fake watches"));
        assert_eq!(watch.after(), Some(IDLE_AFTER));
        assert_eq!(idle.take(), None, "nothing happened yet");

        watch.set_idle(true);
        assert_eq!(idle.take(), Some(true));
        assert_eq!(idle.take(), None, "taken once");

        watch.set_idle(true);
        watch.set_idle(false);
        assert_eq!(idle.take(), Some(false), "only the latest counts");
    }

    #[test]
    fn dropping_it_stops_the_watch_and_a_refusal_gives_none() {
        let watch = FakeIdleWatch::default();
        let idle = follow(&watch);
        assert_eq!(watch.watching(), 1);
        drop(idle);
        assert_eq!(watch.watching(), 0);

        watch.refuse();
        assert!(follow(&watch).is_none());
    }
}
