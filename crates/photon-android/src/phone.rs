//! What the activity tells the app about the phone, and does for it.

use iced::Size;
use iced_winit::android::AndroidApp;
use photon_iced::phone::{Bars, Phone};

/// The phone `app` runs on.
pub fn of(app: &AndroidApp) -> Phone {
    let shown = app.clone();
    Phone::new(
        move || bars(&shown),
        move || {
            if let Err(error) = photon_native::phone::to_background() {
                tracing::warn!(%error, "the app did not go to the background");
            }
        },
    )
}

/// What the status bar, the navigation bar and the keyboard cover.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a screen is thousands of pixels"
)]
fn bars(app: &AndroidApp) -> Bars {
    let Some(window) = app.native_window() else {
        return Bars::default();
    };
    let clear = app.content_rect();
    Bars::around(
        Size::new(window.width() as f32, window.height() as f32),
        clear.left as f32,
        clear.top as f32,
        clear.right as f32,
        clear.bottom as f32,
    )
}
