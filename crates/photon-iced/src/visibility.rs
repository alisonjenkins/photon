//! Which video tiles can be seen, and how large.
//!
//! Told by drawing, because nothing else tells: iced has no event for a covered or minimised
//! window, and winit reports none on Wayland. A window the compositor does not show gets no
//! frame, so its tiles are not drawn; nor is a tile that settings or a full screen share has
//! taken the place of. Every picture that arrives asks for a redraw, so a tile whose pictures
//! have waited [`HIDDEN_AFTER`] without one being drawn cannot be seen.
//!
//! Once its camera is paused no picture arrives and nothing runs. The redraw asked for last is
//! still owed, and the compositor grants it when the window shows again: that draw finds the
//! tile hidden, and wakes the shell to have the camera sent once more. A compositor that
//! draws hidden windows now and then keeps their cameras coming, as if they were seen.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use iced::time::{Duration, Instant};
use photon_api::frames::{FrameTarget, TileSight};
use photon_platform::ui_wake;

/// How long pictures wait undrawn before their tile counts as hidden. Long enough that
/// switching to another workspace and straight back does not interrupt the picture.
pub const HIDDEN_AFTER: Duration = Duration::from_secs(2);

/// How many pictures the main window leaves undrawn before the size a tile has in the small
/// call window is the one that counts.
const ASIDE_AFTER: u8 = 30;

/// How each tile stands; cheap to clone, every clone is the same record. The renderer writes
/// what it draws and the shell what arrives.
#[derive(Debug, Clone, Default)]
pub struct TileSights(Arc<Mutex<Record>>);

#[derive(Debug, Default)]
struct Record {
    tiles: Vec<Tile>,
    /// What [`TileSights::changed`] last handed out.
    told: Vec<(FrameTarget, TileSight)>,
}

#[derive(Debug)]
struct Tile {
    target: FrameTarget,
    /// When the oldest picture not drawn yet arrived.
    waiting_since: Option<Instant>,
    hidden: bool,
    /// The size it was last drawn at, in physical pixels; `None` before the first time.
    drawn: Option<(u32, u32)>,
    /// How many pictures arrived since it was last drawn outside the small call window.
    aside: u8,
}

impl TileSights {
    fn lock(&self) -> MutexGuard<'_, Record> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A picture for `target` arrived at `now`, to be drawn.
    pub fn arrived(&self, target: &FrameTarget, now: Instant) {
        let mut record = self.lock();
        if let Some(tile) = record.tiles.iter_mut().find(|tile| &tile.target == target) {
            tile.waiting_since.get_or_insert(now);
            tile.aside = tile.aside.saturating_add(1);
        } else {
            record.tiles.push(Tile {
                target: target.clone(),
                waiting_since: Some(now),
                hidden: false,
                drawn: None,
                aside: 0,
            });
        }
    }

    /// `target`'s picture was drawn `width` by `height` physical pixels large.
    pub fn drawn(&self, target: &FrameTarget, width: u32, height: u32) {
        self.draw(target, |tile| {
            tile.drawn = Some((width, height));
            tile.aside = 0;
        });
    }

    /// `target`'s picture was drawn `width` by `height` in the small call window. That shows
    /// it is seen; its size counts only while no other window draws it, or a camera drawn
    /// large in the main window would be sent as small as it is here.
    pub fn drawn_aside(&self, target: &FrameTarget, width: u32, height: u32) {
        self.draw(target, |tile| {
            if tile.drawn.is_none() || tile.aside >= ASIDE_AFTER {
                tile.drawn = Some((width, height));
            }
        });
    }

    fn draw(&self, target: &FrameTarget, size: impl FnOnce(&mut Tile)) {
        let mut record = self.lock();
        let Some(tile) = record.tiles.iter_mut().find(|tile| &tile.target == target) else {
            return;
        };
        tile.waiting_since = None;
        size(tile);
        let back = std::mem::take(&mut tile.hidden);
        drop(record);
        if back {
            // No picture comes to wake the shell while the camera is paused.
            ui_wake::request();
        }
    }

    /// `target`'s track ended.
    pub fn forget(&self, target: &FrameTarget) {
        self.lock().tiles.retain(|tile| &tile.target != target);
    }

    /// How every tile stands at `now`, if that differs from the last answer. A tile that has
    /// neither been drawn nor waited long enough is left out.
    #[must_use]
    pub fn changed(&self, now: Instant) -> Option<Vec<(FrameTarget, TileSight)>> {
        let mut record = self.lock();
        let sights: Vec<_> = record
            .tiles
            .iter_mut()
            .filter_map(|tile| Some((tile.target.clone(), tile.sight(now)?)))
            .collect();
        if record.told == sights {
            return None;
        }
        record.told.clone_from(&sights);
        drop(record);
        Some(sights)
    }
}

impl Tile {
    fn sight(&mut self, now: Instant) -> Option<TileSight> {
        self.hidden |= self
            .waiting_since
            .is_some_and(|since| now.saturating_duration_since(since) >= HIDDEN_AFTER);
        if self.hidden {
            return Some(TileSight::Hidden);
        }
        self.drawn
            .map(|(width, height)| TileSight::Drawn { width, height })
    }
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    reason = "tests add small fixed times"
)]
mod tests {
    use photon_api::frames::VideoTrack;
    use photon_api::ids::{DeviceId, UserId};

    use super::*;

    fn tile(user: &str) -> FrameTarget {
        FrameTarget {
            user: UserId::new(user),
            device: DeviceId::new("D"),
            track: VideoTrack::Camera,
        }
    }

    const DRAWN: TileSight = TileSight::Drawn {
        width: 640,
        height: 360,
    };
    const ALMOST: Duration = HIDDEN_AFTER.saturating_sub(Duration::from_millis(1));

    #[test]
    fn a_drawn_tile_is_told_once_until_its_size_changes() {
        let sights = TileSights::default();
        let start = Instant::now();
        sights.arrived(&tile("@a:x"), start);
        assert_eq!(sights.changed(start), None, "not drawn yet, not hidden yet");
        sights.drawn(&tile("@a:x"), 640, 360);
        assert_eq!(sights.changed(start), Some(vec![(tile("@a:x"), DRAWN)]));
        sights.arrived(&tile("@a:x"), start);
        assert_eq!(sights.changed(start), None);
        sights.drawn(&tile("@a:x"), 320, 180);
        assert!(sights.changed(start).is_some());
    }

    #[test]
    fn a_tile_hides_once_its_pictures_waited_and_shows_when_next_drawn() {
        let sights = TileSights::default();
        let start = Instant::now();
        sights.arrived(&tile("@a:x"), start);
        sights.drawn(&tile("@a:x"), 640, 360);
        assert!(sights.changed(start).is_some());

        sights.arrived(&tile("@a:x"), start);
        // Later pictures do not start the wait again.
        sights.arrived(&tile("@a:x"), start + ALMOST);
        assert_eq!(sights.changed(start + ALMOST), None);
        assert_eq!(
            sights.changed(start + HIDDEN_AFTER),
            Some(vec![(tile("@a:x"), TileSight::Hidden)])
        );
        assert_eq!(sights.changed(start + HIDDEN_AFTER * 9), None);

        sights.drawn(&tile("@a:x"), 640, 360);
        assert_eq!(
            sights.changed(start + HIDDEN_AFTER * 9),
            Some(vec![(tile("@a:x"), DRAWN)])
        );
    }

    #[test]
    fn the_small_window_keeps_a_tile_seen_and_its_size_counts_once_it_is_alone() {
        let sights = TileSights::default();
        let start = Instant::now();
        let user = tile("@a:x");
        sights.arrived(&user, start);
        sights.drawn(&user, 640, 360);
        sights.drawn_aside(&user, 320, 180);
        assert_eq!(sights.changed(start), Some(vec![(user.clone(), DRAWN)]));

        for _ in 1..ASIDE_AFTER {
            sights.arrived(&user, start);
            sights.drawn_aside(&user, 320, 180);
        }
        assert_eq!(sights.changed(start + HIDDEN_AFTER), None);
        sights.arrived(&user, start);
        sights.drawn_aside(&user, 320, 180);
        let small = TileSight::Drawn { width: 320, height: 180 };
        assert_eq!(sights.changed(start), Some(vec![(user.clone(), small)]));

        sights.drawn(&user, 640, 360);
        assert_eq!(sights.changed(start), Some(vec![(user, DRAWN)]));
    }

    #[test]
    fn a_camera_that_sends_nothing_does_not_hide_its_tile() {
        let sights = TileSights::default();
        let start = Instant::now();
        sights.arrived(&tile("@a:x"), start);
        sights.drawn(&tile("@a:x"), 640, 360);
        assert!(sights.changed(start).is_some());
        assert_eq!(sights.changed(start + HIDDEN_AFTER * 9), None);
    }

    #[test]
    fn a_tile_never_drawn_hides_too_and_the_others_do_not() {
        let sights = TileSights::default();
        let start = Instant::now();
        sights.arrived(&tile("@a:x"), start);
        sights.arrived(&tile("@b:x"), start);
        sights.drawn(&tile("@b:x"), 640, 360);
        assert_eq!(
            sights.changed(start + HIDDEN_AFTER),
            Some(vec![
                (tile("@a:x"), TileSight::Hidden),
                (tile("@b:x"), DRAWN)
            ])
        );
    }

    #[test]
    fn an_ended_track_is_no_longer_told() {
        let sights = TileSights::default();
        let start = Instant::now();
        sights.arrived(&tile("@a:x"), start);
        assert!(sights.changed(start + HIDDEN_AFTER).is_some());
        sights.forget(&tile("@a:x"));
        assert_eq!(sights.changed(start + HIDDEN_AFTER), Some(Vec::new()));
        sights.drawn(&tile("@a:x"), 640, 360);
        assert_eq!(sights.changed(start + HIDDEN_AFTER), None);
    }
}
