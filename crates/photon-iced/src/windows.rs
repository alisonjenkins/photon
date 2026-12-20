//! Which watched screens are popped out into windows of their own (spec 017, row 78).
//!
//! [`Windows`] is the shell's bookkeeping, with no window in it: the OS windows are opened
//! and closed by the tasks the shell builds, and this records which window shows which screen,
//! so every rule about when one opens and closes can be tested without a display.
//!
//! A popped-out screen stays watched, and its picture keeps arriving, but the main window's
//! stage swaps its tile for a placeholder. The window goes when the user closes it, puts the
//! screen back, the share ends or the call does.

use iced::window::Id;
use photon_api::frames::FrameTarget;

/// The largest a pop-out opens, in logical pixels; the screen's shape decides which side
/// reaches it.
const OPEN_WIDTH: f32 = 1280.0;
const OPEN_HEIGHT: f32 = 800.0;

/// The size a pop-out opens at for a picture of `width` by `height`: as large as fits
/// [`OPEN_WIDTH`] by [`OPEN_HEIGHT`] in the picture's shape.
#[must_use]
pub fn open_size(width: u32, height: u32) -> (f32, f32) {
    #[allow(
        clippy::cast_precision_loss,
        reason = "a picture side is far below 2^24"
    )]
    let aspect = width as f32 / height as f32;
    let aspect = if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        16.0 / 9.0
    };
    let size = if aspect >= OPEN_WIDTH / OPEN_HEIGHT {
        (OPEN_WIDTH, OPEN_WIDTH / aspect)
    } else {
        (OPEN_HEIGHT * aspect, OPEN_HEIGHT)
    };
    (size.0.round().max(1.0), size.1.round().max(1.0))
}

/// A pop-out's title, from the sharer's name, or `None` for this user's own screen.
#[must_use]
pub fn window_title(name: Option<&str>) -> String {
    name.map_or_else(
        || "Your screen \u{b7} Photon".to_owned(),
        |name| format!("{name}'s screen \u{b7} Photon"),
    )
}

#[derive(Debug)]
struct Popped {
    target: FrameTarget,
    id: Id,
}

/// The windows the shell has opened for screens, in the order they were popped out.
#[derive(Debug, Default)]
pub struct Windows {
    popped: Vec<Popped>,
}

impl Windows {
    /// Whether `target` has a window of its own.
    #[must_use]
    pub fn is_popped(&self, target: &FrameTarget) -> bool {
        self.popped.iter().any(|popped| &popped.target == target)
    }

    /// The window `target` is shown in, if it has one.
    #[must_use]
    pub fn id_of(&self, target: &FrameTarget) -> Option<Id> {
        self.popped
            .iter()
            .find(|popped| &popped.target == target)
            .map(|popped| popped.id)
    }

    /// The screen window `id` shows, or `None` when `id` is not a pop-out.
    #[must_use]
    pub fn target_of(&self, id: Id) -> Option<&FrameTarget> {
        self.popped
            .iter()
            .find(|popped| popped.id == id)
            .map(|popped| &popped.target)
    }

    /// Records that window `id` shows `target`. False, and nothing recorded, when `target`
    /// already has a window.
    pub fn pop_out(&mut self, target: FrameTarget, id: Id) -> bool {
        if self.is_popped(&target) {
            return false;
        }
        self.popped.push(Popped { target, id });
        true
    }

    /// Forgets the window `id`, which is closed or closing, and says which screen it showed.
    pub fn forget(&mut self, id: Id) -> Option<FrameTarget> {
        let at = self.popped.iter().position(|popped| popped.id == id)?;
        Some(self.popped.remove(at).target)
    }

    /// Takes `target`'s window away: the id to close, if it had one.
    pub fn put_back(&mut self, target: &FrameTarget) -> Option<Id> {
        let at = self
            .popped
            .iter()
            .position(|popped| &popped.target == target)?;
        Some(self.popped.remove(at).id)
    }

    /// Forgets every window whose screen is no longer `live`: the ids to close.
    pub fn retain_live(&mut self, live: impl Fn(&FrameTarget) -> bool) -> Vec<Id> {
        let mut gone = Vec::new();
        self.popped.retain(|popped| {
            let keep = live(&popped.target);
            if !keep {
                gone.push(popped.id);
            }
            keep
        });
        gone
    }

    /// Forgets every window: the ids to close.
    pub fn clear(&mut self) -> Vec<Id> {
        self.popped.drain(..).map(|popped| popped.id).collect()
    }
}

#[cfg(test)]
mod tests {
    use photon_api::frames::VideoTrack;
    use photon_api::ids::{DeviceId, UserId};

    use super::*;

    fn screen(name: &str) -> FrameTarget {
        FrameTarget {
            user: UserId::new(format!("@{name}:example.org")),
            device: DeviceId::new("DEVICE"),
            track: VideoTrack::Screen,
        }
    }

    #[test]
    fn a_screen_has_one_window() {
        let mut windows = Windows::default();
        let (first, second) = (Id::unique(), Id::unique());
        assert!(windows.pop_out(screen("alice"), first));
        assert!(!windows.pop_out(screen("alice"), second));
        assert!(windows.is_popped(&screen("alice")));
        assert_eq!(windows.target_of(first), Some(&screen("alice")));
        assert_eq!(windows.target_of(second), None);
    }

    #[test]
    fn closing_a_window_puts_its_screen_back() {
        let mut windows = Windows::default();
        let id = Id::unique();
        windows.pop_out(screen("alice"), id);
        assert_eq!(windows.forget(id), Some(screen("alice")));
        assert!(!windows.is_popped(&screen("alice")));
        assert_eq!(windows.forget(id), None);
    }

    #[test]
    fn putting_a_screen_back_names_the_window_to_close() {
        let mut windows = Windows::default();
        let id = Id::unique();
        windows.pop_out(screen("alice"), id);
        assert_eq!(windows.put_back(&screen("alice")), Some(id));
        assert_eq!(windows.put_back(&screen("alice")), None);
    }

    #[test]
    fn a_window_closes_when_its_share_ends_and_the_others_stay() {
        let mut windows = Windows::default();
        let (alice, bob) = (Id::unique(), Id::unique());
        windows.pop_out(screen("alice"), alice);
        windows.pop_out(screen("bob"), bob);
        let gone = windows.retain_live(|target| target == &screen("bob"));
        assert_eq!(gone, [alice]);
        assert!(windows.is_popped(&screen("bob")));
        assert!(!windows.is_popped(&screen("alice")));
    }

    #[test]
    fn the_call_ending_closes_every_window() {
        let mut windows = Windows::default();
        let (alice, bob) = (Id::unique(), Id::unique());
        windows.pop_out(screen("alice"), alice);
        windows.pop_out(screen("bob"), bob);
        assert_eq!(windows.clear(), [alice, bob]);
        assert!(!windows.is_popped(&screen("alice")));
        assert!(windows.clear().is_empty());
    }

    #[test]
    fn a_window_opens_as_large_as_fits_in_the_pictures_shape() {
        assert_eq!(open_size(1920, 1080), (1280.0, 720.0));
        assert_eq!(open_size(1080, 1920), (450.0, 800.0));
        assert_eq!(open_size(0, 0), (1280.0, 720.0));
    }

    #[test]
    fn the_title_names_the_sharer_or_says_it_is_yours() {
        assert_eq!(window_title(Some("alice")), "alice's screen \u{b7} Photon");
        assert_eq!(window_title(None), "Your screen \u{b7} Photon");
    }
}
