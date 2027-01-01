//! What a phone's system tells the app, and does for it: the bars it draws over the window, and
//! the back key. No desktop or page has these.

use std::fmt;
use std::sync::Arc;

use iced::{Padding, Size};

/// Whether the app runs on a phone, which seldom has a keyboard with a Ctrl key.
pub const IS_PHONE: bool = cfg!(target_os = "android");

/// How much of the window the system's own bars cover at each edge, as a share of its width or
/// height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bars {
    /// Share of the height under the status bar.
    pub top: f32,
    /// Share of the width covered at the right.
    pub right: f32,
    /// Share of the height under the navigation bar or the keyboard.
    pub bottom: f32,
    /// Share of the width covered at the left.
    pub left: f32,
}

impl Bars {
    /// The bars beside the clear part of a window, all in pixels from the window's top left.
    /// None for a window or a clear part with no size, which is what the system gives before it
    /// has laid the window out.
    #[must_use]
    pub fn around(window: Size, left: f32, top: f32, right: f32, bottom: f32) -> Self {
        if window.width <= 0.0 || window.height <= 0.0 || right <= left || bottom <= top {
            return Self::default();
        }
        let share = |part: f32, whole: f32| (part / whole).clamp(0.0, 1.0);
        Self {
            top: share(top, window.height),
            right: share(window.width - right, window.width),
            bottom: share(window.height - bottom, window.height),
            left: share(left, window.width),
        }
    }

    /// The room to leave at each edge of a window of `size`.
    #[must_use]
    pub fn padding(&self, size: Size) -> Padding {
        Padding {
            top: self.top * size.height,
            right: self.right * size.width,
            bottom: self.bottom * size.height,
            left: self.left * size.width,
        }
    }
}

/// The phone the app runs on.
#[derive(Clone)]
pub struct Phone {
    bars: Arc<dyn Fn() -> Bars + Send + Sync>,
    leave: Arc<dyn Fn() + Send + Sync>,
    emoji: Option<Arc<Vec<u8>>>,
}

impl Phone {
    /// `bars` says what the system covers now; `leave` puts the app behind the home screen and
    /// keeps it running.
    #[must_use]
    pub fn new(
        bars: impl Fn() -> Bars + Send + Sync + 'static,
        leave: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self {
            bars: Arc::new(bars),
            leave: Arc::new(leave),
            emoji: None,
        }
    }

    /// Draw emoji with `font`, as the system's own may have outlines the app cannot draw.
    #[must_use]
    pub fn with_emoji(mut self, font: Vec<u8>) -> Self {
        self.emoji = Some(Arc::new(font));
        self
    }

    /// The font to draw emoji with, if not the system's own.
    #[must_use]
    pub fn emoji(&self) -> Option<Arc<Vec<u8>>> {
        self.emoji.clone()
    }

    /// What the system covers now.
    #[must_use]
    pub fn bars(&self) -> Bars {
        (self.bars)()
    }

    /// Put the app behind the home screen.
    pub fn leave(&self) {
        (self.leave)();
    }
}

impl fmt::Debug for Phone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Phone").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_scale_to_the_size_the_page_is_laid_out_at() {
        let bars = Bars::around(Size::new(1000.0, 2000.0), 0.0, 100.0, 1000.0, 1800.0);
        let room = bars.padding(Size::new(400.0, 800.0));
        assert!((room.top - 40.0).abs() < 0.01, "{room:?}");
        assert!((room.bottom - 80.0).abs() < 0.01, "{room:?}");
        assert!(room.left.abs() < 0.01 && room.right.abs() < 0.01, "{room:?}");
    }

    #[test]
    fn a_window_not_laid_out_yet_has_no_bars() {
        let window = Size::new(1000.0, 2000.0);
        assert_eq!(Bars::around(window, 0.0, 0.0, 0.0, 0.0), Bars::default());
        assert_eq!(
            Bars::around(Size::ZERO, 0.0, 10.0, 20.0, 30.0),
            Bars::default()
        );
    }
}
