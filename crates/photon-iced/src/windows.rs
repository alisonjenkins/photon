//! Which watched screens and cameras are popped out into windows of their own (spec 017,
//! row 78, and spec 021 C10).
//!
//! [`Windows`] is the shell's bookkeeping, with no window in it: the OS windows are opened
//! and closed by the tasks the shell builds, and this records which window shows which screen,
//! so every rule about when one opens and closes can be tested without a display.
//!
//! A popped-out screen stays watched, and its picture keeps arriving, but the main window's
//! stage swaps its tile for a placeholder. The window goes when the user closes it, puts the
//! screen back, the share ends or the call does.

use iced::time::{Duration, Instant};
use iced::window::Id;
use photon_api::frames::{FrameTarget, VideoTrack};
use photon_api::watch_calm::calm;
use photon_text::tr;

/// The largest a pop-out opens, in logical pixels; the screen's shape decides which side
/// reaches it.
const OPEN_WIDTH: f32 = 1280.0;
const OPEN_HEIGHT: f32 = 800.0;

/// The same for a camera: a face to keep beside other work, not a screen to read.
const CAMERA_WIDTH: f32 = 480.0;
const CAMERA_HEIGHT: f32 = 360.0;

/// The size a pop-out of `track` opens at for a picture of `width` by `height`: as large as
/// fits its largest size in the picture's shape.
#[must_use]
pub fn open_size(track: VideoTrack, width: u32, height: u32) -> (f32, f32) {
    let (most_wide, most_high) = match track {
        VideoTrack::Camera => (CAMERA_WIDTH, CAMERA_HEIGHT),
        VideoTrack::Screen => (OPEN_WIDTH, OPEN_HEIGHT),
    };
    #[allow(
        clippy::cast_precision_loss,
        clippy::as_conversions,
        reason = "a picture side is far below 2^24"
    )]
    let aspect = width as f32 / height as f32;
    let aspect = if aspect.is_finite() && aspect > 0.0 {
        aspect
    } else {
        16.0 / 9.0
    };
    let size = if aspect >= most_wide / most_high {
        (most_wide, most_wide / aspect)
    } else {
        (most_high * aspect, most_high)
    };
    (size.0.round().max(1.0), size.1.round().max(1.0))
}

/// The title of a pop-out of `track`, from the name of whose it is, or `None` for this user's
/// own.
#[must_use]
pub fn window_title(track: VideoTrack, name: Option<&str>) -> String {
    let what = match (track, name) {
        (VideoTrack::Camera, None) => tr!("Your camera").to_owned(),
        (VideoTrack::Screen, None) => tr!("Your screen").to_owned(),
        (VideoTrack::Camera, Some(name)) => tr!("{name}'s camera", name = name),
        (VideoTrack::Screen, Some(name)) => tr!("{name}'s screen", name = name),
    };
    format!("{what} \u{b7} Photon")
}

/// How often a full screen window checks whether the mouse has rested long enough to hide.
pub const CALM_CHECK: Duration = Duration::from_millis(250);

/// One window's full screen state, and when its pointer last moved.
#[derive(Debug, Default, Clone, Copy)]
struct Look {
    fullscreen: bool,
    last_input: Option<Instant>,
}

impl Look {
    /// Full screen on or off. Turning it on counts as input, so the controls start in view.
    const fn set_fullscreen(&mut self, on: bool, now: Instant) {
        self.fullscreen = on;
        self.last_input = Some(now);
    }

    fn rested(self, now: Instant) -> Duration {
        self.last_input
            .map_or(Duration::ZERO, |at| now.saturating_duration_since(at))
    }

    /// Whether the controls and the pointer are hidden: full screen, and the mouse at rest.
    fn calm(self, now: Instant) -> bool {
        calm(self.fullscreen, self.rested(now)).0
    }
}

#[derive(Debug)]
struct Popped {
    target: FrameTarget,
    id: Id,
    look: Look,
}

/// The windows that ended with a share or a call.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Ended {
    /// The pop-outs to close.
    pub close: Vec<Id>,
    /// The main window, when it was full screen on a share that is gone: back to windowed.
    pub leave_fullscreen: Option<Id>,
}

/// The windows the shell has opened for screens, in the order they were popped out, and the
/// main window's id and full screen state.
#[derive(Debug, Default)]
pub struct Windows {
    main: Option<(Id, Look)>,
    /// The screen the main window fills while it is full screen.
    main_screen: Option<FrameTarget>,
    popped: Vec<Popped>,
    /// The small window with the whole call in it, while it is open.
    call: Option<Id>,
    /// Whether that window is still held at the size it opened at.
    call_held: bool,
    /// The last time the shell was told of: calm is judged against it, so drawing needs no clock.
    now: Option<Instant>,
}

impl Windows {
    /// Records that `id` is the main window.
    pub fn set_main(&mut self, id: Id) {
        self.main = Some((id, Look::default()));
        self.main_screen = None;
    }

    /// Records that there is no main window.
    pub fn clear_main(&mut self) {
        self.main = None;
        self.main_screen = None;
    }

    /// The main window, once it is open.
    #[must_use]
    pub fn main(&self) -> Option<Id> {
        self.main.map(|(id, _)| id)
    }

    /// The small window with the whole call in it, while it is open.
    #[must_use]
    pub const fn call(&self) -> Option<Id> {
        self.call
    }

    /// Records that window `id` shows the call.
    pub const fn open_call(&mut self, id: Id) {
        self.call = Some(id);
        self.call_held = true;
    }

    /// Whether the call's small window is open and still held at the size it opened at.
    #[must_use]
    pub const fn call_held(&self) -> bool {
        self.call.is_some() && self.call_held
    }

    /// Window `id` is on screen: whether it is the call's, held at one size until now.
    pub fn free_call(&mut self, id: Id) -> bool {
        self.call == Some(id) && std::mem::take(&mut self.call_held)
    }

    /// Takes the call's small window away: the id to close, if it was open.
    pub const fn close_call(&mut self) -> Option<Id> {
        self.call.take()
    }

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

    /// The screen window `id` shows: a pop-out's own, or what the main window fills while it
    /// is full screen. `None` for the main window the rest of the time.
    #[must_use]
    pub fn shown_in(&self, id: Id) -> Option<&FrameTarget> {
        if let Some(popped) = self.popped.iter().find(|popped| popped.id == id) {
            return Some(&popped.target);
        }
        self.main_screen
            .as_ref()
            .filter(|_| self.main() == Some(id))
    }

    /// The screen pop-out `id` shows, or `None` when `id` is not a pop-out.
    #[must_use]
    pub fn target_of(&self, id: Id) -> Option<&FrameTarget> {
        self.popped
            .iter()
            .find(|popped| popped.id == id)
            .map(|popped| &popped.target)
    }

    /// Whether `id` is one of the pop-outs.
    #[must_use]
    pub fn is_pop_out(&self, id: Id) -> bool {
        self.popped.iter().any(|popped| popped.id == id)
    }

    /// Records that window `id` shows `target`. False, and nothing recorded, when `target`
    /// already has a window.
    pub fn pop_out(&mut self, target: FrameTarget, id: Id) -> bool {
        if self.is_popped(&target) {
            return false;
        }
        self.popped.push(Popped {
            target,
            id,
            look: Look::default(),
        });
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

    /// Forgets every window whose screen is no longer `live`, and ends the main window's
    /// full screen when its screen is not.
    pub fn retain_live(&mut self, live: impl Fn(&FrameTarget) -> bool) -> Ended {
        let mut ended = Ended::default();
        self.popped.retain(|popped| {
            let keep = live(&popped.target);
            if !keep {
                ended.close.push(popped.id);
            }
            keep
        });
        if self
            .main_screen
            .as_ref()
            .is_some_and(|screen| !live(screen))
        {
            ended.leave_fullscreen = self.end_main_fullscreen();
        }
        ended
    }

    /// Forgets every window and ends the main window's full screen.
    pub fn clear(&mut self) -> Ended {
        Ended {
            close: self
                .popped
                .drain(..)
                .map(|popped| popped.id)
                .chain(self.call.take())
                .collect(),
            leave_fullscreen: self.end_main_fullscreen(),
        }
    }

    /// Ends the main window's full screen: its id, if it was in it.
    pub fn end_main_fullscreen(&mut self) -> Option<Id> {
        self.main_screen = None;
        match &mut self.main {
            Some((id, look)) if look.fullscreen => {
                look.fullscreen = false;
                Some(*id)
            }
            _ => None,
        }
    }

    fn look_mut(&mut self, id: Id) -> Option<&mut Look> {
        if let Some((main, look)) = &mut self.main
            && *main == id
        {
            return Some(look);
        }
        self.popped
            .iter_mut()
            .find(|popped| popped.id == id)
            .map(|popped| &mut popped.look)
    }

    fn looks(&self) -> impl Iterator<Item = (Id, Look)> {
        self.main
            .into_iter()
            .chain(self.popped.iter().map(|popped| (popped.id, popped.look)))
    }

    /// Whether window `id` is full screen.
    #[must_use]
    pub fn is_fullscreen(&self, id: Id) -> bool {
        self.looks()
            .any(|(window, look)| window == id && look.fullscreen)
    }

    /// Whether any window is full screen.
    #[must_use]
    pub fn any_fullscreen(&self) -> bool {
        self.looks().any(|(_, look)| look.fullscreen)
    }

    /// Flips the window showing `target` in or out of full screen: the window and whether it
    /// is now full screen. A screen without a pop-out is shown by the main window, which then
    /// fills with it. `None` when the main window is not open.
    pub fn toggle_fullscreen(&mut self, target: &FrameTarget, now: Instant) -> Option<(Id, bool)> {
        self.now = Some(now);
        let id = match self.id_of(target) {
            Some(id) => id,
            None => self.main()?,
        };
        let on = !self.is_fullscreen(id);
        if self.is_pop_out(id) {
            self.look_mut(id)?.set_fullscreen(on, now);
        } else if on {
            self.look_mut(id)?.set_fullscreen(true, now);
            self.main_screen = Some(target.clone());
        } else {
            self.end_main_fullscreen();
        }
        Some((id, on))
    }

    /// Takes window `id` out of full screen. False when it was not in it.
    pub fn leave_fullscreen(&mut self, id: Id, now: Instant) -> bool {
        if self.main() == Some(id) {
            return self.end_main_fullscreen().is_some();
        }
        match self.look_mut(id) {
            Some(look) if look.fullscreen => {
                look.set_fullscreen(false, now);
                true
            }
            _ => false,
        }
    }

    /// Records input in window `id` at `now`: its controls and pointer come back.
    pub fn input(&mut self, id: Id, now: Instant) {
        if let Some(look) = self.look_mut(id) {
            look.last_input = Some(now);
        }
        self.now = Some(now);
    }

    /// Moves the clock calm is judged by on to `now`.
    pub const fn advance(&mut self, now: Instant) {
        self.now = Some(now);
    }

    /// Whether window `id` is full screen with its mouse at rest, so it hides its controls
    /// and the pointer.
    #[must_use]
    pub fn is_calm(&self, id: Id) -> bool {
        let now = self.now.unwrap_or_else(Instant::now);
        self.looks()
            .any(|(window, look)| window == id && look.calm(now))
    }

    /// Whether some full screen window has yet to go calm, so the clock needs to tick.
    #[must_use]
    pub fn waiting_for_calm(&self) -> bool {
        let now = self.now.unwrap_or_else(Instant::now);
        self.looks()
            .any(|(_, look)| look.fullscreen && !look.calm(now))
    }
}

#[cfg(test)]
mod tests {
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
        let ended = windows.retain_live(|target| target == &screen("bob"));
        assert_eq!(ended.close, [alice]);
        assert!(windows.is_popped(&screen("bob")));
        assert!(!windows.is_popped(&screen("alice")));
    }

    #[test]
    fn the_call_ending_closes_every_window() {
        let mut windows = Windows::default();
        let (alice, bob) = (Id::unique(), Id::unique());
        windows.pop_out(screen("alice"), alice);
        windows.pop_out(screen("bob"), bob);
        assert_eq!(windows.clear().close, [alice, bob]);
        assert!(!windows.is_popped(&screen("alice")));
        assert_eq!(windows.clear(), Ended::default());
    }

    #[allow(clippy::arithmetic_side_effects, reason = "a test clock")]
    fn at(seconds: u64, base: Instant) -> Instant {
        base + Duration::from_secs(seconds)
    }

    #[test]
    fn a_pop_out_goes_full_screen_and_back_on_its_own() {
        let (mut windows, now, id) = (Windows::default(), Instant::now(), Id::unique());
        let mut windows = {
            windows.pop_out(screen("alice"), id);
            windows
        };
        assert_eq!(
            windows.toggle_fullscreen(&screen("alice"), now),
            Some((id, true))
        );
        assert!(windows.is_fullscreen(id));
        assert_eq!(
            windows.toggle_fullscreen(&screen("alice"), now),
            Some((id, false))
        );
        assert!(!windows.any_fullscreen());
    }

    #[test]
    fn a_screen_without_a_window_fills_the_main_window() {
        let (mut windows, now, main) = (Windows::default(), Instant::now(), Id::unique());
        windows.set_main(main);
        assert_eq!(windows.shown_in(main), None);

        assert_eq!(
            windows.toggle_fullscreen(&screen("alice"), now),
            Some((main, true))
        );
        assert_eq!(windows.shown_in(main), Some(&screen("alice")));

        assert_eq!(
            windows.toggle_fullscreen(&screen("alice"), now),
            Some((main, false))
        );
        assert_eq!(windows.shown_in(main), None);
    }

    #[test]
    fn full_screen_needs_an_open_main_window() {
        let mut windows = Windows::default();
        assert_eq!(
            windows.toggle_fullscreen(&screen("alice"), Instant::now()),
            None
        );
    }

    #[test]
    fn escape_leaves_full_screen_once() {
        let (mut windows, now, id) = (Windows::default(), Instant::now(), Id::unique());
        windows.pop_out(screen("alice"), id);
        windows.toggle_fullscreen(&screen("alice"), now);

        assert!(windows.leave_fullscreen(id, now));
        assert!(!windows.leave_fullscreen(id, now), "nothing left to leave");
        assert!(!windows.leave_fullscreen(Id::unique(), now));
    }

    #[test]
    fn the_main_window_leaves_full_screen_when_its_screen_ends_or_the_call_does() {
        let (mut windows, now, main) = (Windows::default(), Instant::now(), Id::unique());
        windows.set_main(main);
        windows.toggle_fullscreen(&screen("alice"), now);
        assert_eq!(windows.retain_live(|_| true), Ended::default());

        let ended = windows.retain_live(|target| target != &screen("alice"));
        assert_eq!(ended.leave_fullscreen, Some(main));
        assert!(!windows.is_fullscreen(main));

        windows.toggle_fullscreen(&screen("alice"), now);
        assert_eq!(windows.clear().leave_fullscreen, Some(main));
    }

    #[test]
    fn a_full_screen_window_goes_calm_when_the_mouse_rests_and_input_brings_it_back() {
        let (mut windows, now, id) = (Windows::default(), Instant::now(), Id::unique());
        windows.pop_out(screen("alice"), id);
        assert!(!windows.is_calm(id), "windowed never hides");

        windows.toggle_fullscreen(&screen("alice"), now);
        assert!(windows.waiting_for_calm());
        windows.advance(at(1, now));
        assert!(!windows.is_calm(id));
        windows.advance(at(3, now));
        assert!(windows.is_calm(id));
        assert!(!windows.waiting_for_calm());

        windows.input(id, at(4, now));
        assert!(!windows.is_calm(id));
        assert!(windows.waiting_for_calm());
    }

    #[test]
    fn a_window_opens_as_large_as_fits_in_the_pictures_shape() {
        assert_eq!(open_size(VideoTrack::Screen, 1920, 1080), (1280.0, 720.0));
        assert_eq!(open_size(VideoTrack::Screen, 1080, 1920), (450.0, 800.0));
        assert_eq!(open_size(VideoTrack::Screen, 0, 0), (1280.0, 720.0));
        assert_eq!(open_size(VideoTrack::Camera, 1280, 720), (480.0, 270.0));
    }

    #[test]
    fn the_title_names_the_sharer_or_says_it_is_yours() {
        let (camera, screen) = (VideoTrack::Camera, VideoTrack::Screen);
        assert_eq!(window_title(screen, Some("alice")), "alice's screen \u{b7} Photon");
        assert_eq!(window_title(screen, None), "Your screen \u{b7} Photon");
        assert_eq!(window_title(camera, Some("alice")), "alice's camera \u{b7} Photon");
    }
}
