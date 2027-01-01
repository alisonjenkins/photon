//! What the activity tells the app about the phone, and does for it.

use std::ffi::CStr;
use std::io::Read as _;

use iced::Size;
use iced_winit::android::AndroidApp;
use photon_iced::phone::{Bars, Phone};

/// The emoji font scripts/android-apk.sh packs: bitmaps, where the system's has `COLR` outlines.
const EMOJI: &CStr = c"NotoColorEmoji.ttf";

/// The phone `app` runs on.
pub fn of(app: &AndroidApp) -> Phone {
    let shown = app.clone();
    let phone = Phone::new(
        move || bars(&shown),
        move || {
            if let Err(error) = photon_native::phone::to_background() {
                tracing::warn!(%error, "the app did not go to the background");
            }
        },
    );
    match emoji(app) {
        Some(font) => phone.with_emoji(font),
        None => phone,
    }
}

/// The emoji font the app brings along.
fn emoji(app: &AndroidApp) -> Option<Vec<u8>> {
    let Some(mut packed) = app.asset_manager().open(EMOJI) else {
        tracing::warn!("the app brings no emoji font");
        return None;
    };
    let mut font = Vec::new();
    if let Err(error) = packed.read_to_end(&mut font) {
        tracing::warn!(%error, "the emoji font cannot be read");
        return None;
    }
    Some(font)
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
