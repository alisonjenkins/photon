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
