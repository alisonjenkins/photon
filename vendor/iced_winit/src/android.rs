//! Photon change: what iced needs to run as an Android activity.
//!
//! Android hands the app object to `android_main`, and winit cannot make an event loop without
//! it. iced builds its event loop itself, so the app is left here first.
use std::sync::OnceLock;
use std::time::Duration;

pub use winit::platform::android::activity::AndroidApp;

/// How long an app in the background goes between reading what arrived. Short enough for a notice
/// to feel prompt, long enough not to keep the phone busy.
pub(crate) const BACKGROUND_WAIT: Duration = Duration::from_secs(1);

static APP: OnceLock<(AndroidApp, fn() -> bool)> = OnceLock::new();

/// Keeps the app object for [`run`](crate::run), and `is_over`, which says whether the system has
/// ended the activity: `run` returns then. Call it once, before `run`; later calls are ignored.
pub fn set_app(app: AndroidApp, is_over: fn() -> bool) {
    let _ = APP.set((app, is_over));
}

/// The app object, once [`set_app`] was called.
pub fn app() -> Option<&'static AndroidApp> {
    APP.get().map(|(app, _)| app)
}

static FRONT: OnceLock<Box<dyn Fn(bool) + Send + Sync>> = OnceLock::new();

/// Calls `told` on the event loop's thread with whether the app is in front, each time the system
/// gives it the screen or takes it away. Call it once; later calls are ignored.
pub fn on_front(told: impl Fn(bool) + Send + Sync + 'static) {
    let _ = FRONT.set(Box::new(told));
}

/// Passes on that the system gave the app the screen, or took it away.
pub(crate) fn in_front(in_front: bool) {
    if let Some(told) = FRONT.get() {
        told(in_front);
    }
}

/// Whether the system has ended the activity. It waits for the app to stop then, and blocks its
/// own thread until it does.
pub(crate) fn is_over() -> bool {
    APP.get().is_some_and(|(_, is_over)| is_over())
}

/// The part of the native window that the system's bars and the keyboard leave clear, and the
/// size of that window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Clear {
    edges: [i32; 4],
    window: [i32; 2],
}

/// [`Clear`] as it is now, or nothing while the app has no native window.
pub(crate) fn clear() -> Option<Clear> {
    let app = app()?;
    let window = app.native_window()?;
    let rect = app.content_rect();

    Some(Clear {
        edges: [rect.left, rect.top, rect.right, rect.bottom],
        window: [window.width(), window.height()],
    })
}
