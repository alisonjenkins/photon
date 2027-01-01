//! Photon change: what iced needs to run as an Android activity.
//!
//! Android hands the app object to `android_main`, and winit cannot make an event loop without
//! it. iced builds its event loop itself, so the app is left here first.
use std::sync::OnceLock;

pub use winit::platform::android::activity::AndroidApp;

static APP: OnceLock<AndroidApp> = OnceLock::new();

/// Keeps the app object for [`run`](crate::run). Call it once, before `run`; later calls are
/// ignored.
pub fn set_app(app: AndroidApp) {
    let _ = APP.set(app);
}

/// The app object, once [`set_app`] was called.
pub fn app() -> Option<&'static AndroidApp> {
    APP.get()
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
