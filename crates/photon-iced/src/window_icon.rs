//! What every window of Photon's opens with: iced's defaults and the icon.

use std::sync::LazyLock;

use ::image as png;
use iced::window;

const ICON: &[u8] = include_bytes!("../assets/icon.png");

/// Decoded once, for the first window.
static DECODED: LazyLock<Option<window::Icon>> = LazyLock::new(|| {
    let pixels = png::load_from_memory_with_format(ICON, png::ImageFormat::Png)
        .inspect_err(|error| tracing::warn!(%error, "the window icon does not decode"))
        .ok()?
        .into_rgba8();
    let (width, height) = pixels.dimensions();
    window::icon::from_rgba(pixels.into_raw(), width, height)
        .inspect_err(|error| tracing::warn!(%error, "the window icon does not fit its size"))
        .ok()
});

/// iced's own defaults, with Photon's icon.
#[must_use]
pub fn settings() -> window::Settings {
    window::Settings {
        icon: DECODED.clone(),
        ..window::Settings::default()
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn every_window_carries_the_icon() {
        let windows = [
            settings(),
            crate::call_window::settings(),
            crate::thread_window::settings(),
        ];
        for window in windows {
            let (_, size) = window.icon.expect("an icon").into_raw();
            assert_eq!(size, iced::Size::new(64, 64));
        }
    }
}
