//! The order the user put the stage's tiles in (spec 021 B12).
//!
//! A tile keeps its place while its person turns their camera on or off, or leaves and comes
//! back. Whoever the user never moved past comes after the tiles that have a place.

use std::cell::RefCell;

use iced::widget::{row, text};
use iced::{Element, Widget as _};
use photon_api::frames::VideoTrack;
use photon_api::UserId;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::stage::{Slot, StageMsg};

/// Puts a tile one place nearer the start.
pub const EARLIER: &str = "Move earlier";
/// Puts a tile one place nearer the end.
pub const LATER: &str = "Move later";

/// Which way a tile moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Earlier,
    Later,
}

/// What has a place: a person, by face or by name, or the screen they share.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Place {
    user: UserId,
    screen: bool,
}

impl Place {
    fn of(slot: &Slot) -> Self {
        Self {
            user: slot.user().clone(),
            screen: matches!(slot, Slot::Video(target) if target.track == VideoTrack::Screen),
        }
    }
}

/// The places the user gave the tiles.
#[derive(Debug, Default)]
pub struct TileOrder {
    /// Empty until the user moves a tile.
    chosen: Vec<Place>,
    /// The tiles as they were last arranged. Behind a cell because drawing arranges them.
    drawn: RefCell<Vec<Place>>,
}

impl TileOrder {
    /// Put `slots` in the user's order.
    pub fn arrange(&self, slots: &mut [Slot]) {
        if !self.chosen.is_empty() {
            slots.sort_by_cached_key(|slot| {
                let place = Place::of(slot);
                let at = self.chosen.iter().position(|chosen| *chosen == place);
                at.unwrap_or(usize::MAX)
            });
        }
        self.drawn.replace(slots.iter().map(Place::of).collect());
    }

    /// Where the tile of `slot` is, and where `step` takes it, if there is a place there.
    fn swap(&self, slot: &Slot, step: Step) -> Option<(usize, usize)> {
        let place = Place::of(slot);
        let drawn = self.drawn.borrow();
        let from = drawn.iter().position(|other| *other == place)?;
        let to = match step {
            Step::Earlier => from.checked_sub(1)?,
            Step::Later => from.checked_add(1)?,
        };
        (to < drawn.len()).then_some((from, to))
    }

    /// Swap the tile of `slot` with the one beside it.
    pub fn step(&mut self, slot: &Slot, step: Step) {
        let Some((from, to)) = self.swap(slot, step) else {
            return;
        };
        let drawn = self.drawn.get_mut();
        drawn.swap(from, to);
        // Someone who is away for now goes on having a place, after those who are here.
        let away = self.chosen.iter().filter(|place| !drawn.contains(place));
        self.chosen = drawn.iter().chain(away).cloned().collect();
    }

    /// The tile card's buttons that move `slot`, each while there is somewhere to go.
    pub fn buttons<'a>(&self, slot: &Slot) -> Option<Element<'a, StageMsg>> {
        let steps = [(tr(EARLIER), Step::Earlier), (tr(LATER), Step::Later)];
        let mut buttons = steps
            .into_iter()
            .filter(|(_, step)| self.swap(slot, *step).is_some())
            .map(|(words, step)| {
                focusable_button(
                    text(words).size(look::size::SMALL),
                    StageMsg::Move(slot.clone(), step),
                )
                .padding([4, 8])
                .style(look::ghost)
                .boxed()
            })
            .peekable();
        buttons.peek()?;
        Some(row(buttons).spacing(4).boxed())
    }
}

#[cfg(test)]
mod tests {
    use photon_api::frames::FrameTarget;
    use photon_api::ids::DeviceId;

    use super::*;

    fn user(name: &str) -> UserId {
        UserId::new(format!("@{name}:example.org"))
    }

    fn person(name: &str) -> Slot {
        Slot::Person(user(name))
    }

    fn video(name: &str, track: VideoTrack) -> Slot {
        Slot::Video(FrameTarget {
            user: user(name),
            device: DeviceId::new("D"),
            track,
        })
    }

    fn arranged<const N: usize>(order: &TileOrder, mut slots: [Slot; N]) -> [Slot; N] {
        order.arrange(&mut slots);
        slots
    }

    #[test]
    fn a_moved_tile_keeps_its_place_as_people_come_and_go() {
        let (ana, bob, cat) = (person("ana"), person("bob"), person("cat"));
        let mut order = TileOrder::default();
        let all = || [ana.clone(), bob.clone(), cat.clone()];
        assert_eq!(arranged(&order, all()), all());
        order.step(&cat, Step::Earlier);
        assert_eq!(
            arranged(&order, all()),
            [ana.clone(), cat.clone(), bob.clone()]
        );
        // Turning a camera on is no reason to move; a screen has a place of its own.
        let with_video = [
            video("cat", VideoTrack::Screen),
            video("cat", VideoTrack::Camera),
            ana.clone(),
            bob.clone(),
        ];
        assert_eq!(
            arranged(&order, with_video),
            [
                ana.clone(),
                video("cat", VideoTrack::Camera),
                bob.clone(),
                video("cat", VideoTrack::Screen),
            ]
        );
        // Cat is away while Bob moves, and is back after those who were here.
        let _ = arranged(&order, [ana.clone(), bob.clone()]);
        order.step(&bob, Step::Earlier);
        assert_eq!(arranged(&order, all()), [bob, ana, cat]);
    }

    #[test]
    fn the_first_and_last_tiles_have_one_way_to_go() {
        let (ana, bob) = (person("ana"), person("bob"));
        let mut order = TileOrder::default();
        let _ = arranged(&order, [ana.clone(), bob.clone()]);
        assert!(order.swap(&ana, Step::Earlier).is_none());
        assert!(order.swap(&ana, Step::Later).is_some());
        assert!(order.swap(&bob, Step::Later).is_none());
        order.step(&ana, Step::Earlier);
        assert_eq!(
            arranged(&order, [ana.clone(), bob.clone()]),
            [ana.clone(), bob]
        );
        let _ = arranged(&order, [ana.clone()]);
        assert!(order.buttons(&ana).is_none(), "one tile has nowhere to go");
    }
}
