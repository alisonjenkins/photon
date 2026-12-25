//! Which rooms the user opens most, kept between launches on this computer, and the order it
//! gives the room switcher.

use std::collections::BTreeMap;

use photon_api::RoomId;
use photon_api::rooms::RoomRow;
use photon_api::rooms::UnreadBadge;
use serde::Deserialize;
use serde::Serialize;

use crate::Core;
use crate::navigation::open_room;
use crate::runtime::unix_now_ms;
use crate::settings::Setting;
use crate::settings::SettingsService;

/// How many rooms are remembered. The ones opened least go first.
const KEPT: usize = 200;
/// What one opening counts for. It halves every week, so it lasts eleven weeks.
const ONE_OPENING: u32 = 1024;
const WEEK_MS: u64 = 7 * 24 * 60 * 60 * 1000;

/// How often a room was opened, as it stood in `week`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Openings {
    score: u32,
    /// Weeks since the Unix epoch.
    week: u64,
}

impl Openings {
    /// What is left of the score in `week`.
    fn in_week(self, week: u64) -> u32 {
        // A clock set back makes nothing older.
        u32::try_from(week.saturating_sub(self.week))
            .ok()
            .and_then(|weeks| self.score.checked_shr(weeks))
            .unwrap_or_default()
    }
}

/// How often each room was opened, the last weeks counting most.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoomHabits {
    rooms: BTreeMap<String, Openings>,
}

impl Setting for RoomHabits {
    const KEY: &'static str = "room-habits";
}

impl RoomHabits {
    fn score(&self, room: &RoomId, week: u64) -> u32 {
        self.rooms
            .get(room.as_str())
            .map_or(0, |openings| openings.in_week(week))
    }

    fn opened(&mut self, room: &RoomId, week: u64) {
        let score = self.score(room, week).saturating_add(ONE_OPENING);
        self.rooms
            .insert(room.to_string(), Openings { score, week });
        self.rooms.retain(|_, openings| openings.in_week(week) > 0);
        while self.rooms.len() > KEPT {
            let least = self
                .rooms
                .iter()
                .filter(|(id, _)| *id != room.as_str())
                .min_by_key(|(_, openings)| openings.in_week(week))
                .map(|(id, _)| id.clone());
            let Some(least) = least else { return };
            self.rooms.remove(&least);
        }
    }
}

/// Forget the rooms: their account signed out.
pub fn forget(settings: &SettingsService) {
    // One that can't be written holds until Photon stops; the service logs why.
    let _ = settings.set(&RoomHabits::default());
}

fn this_week() -> u64 {
    unix_now_ms() / WEEK_MS
}

/// What the switcher puts first when two rooms match what was typed equally well.
#[derive(Debug, Clone, Default)]
pub struct Likely {
    /// The room on screen. It goes last, as the user is there already.
    pub open: Option<RoomId>,
    /// The room looked at before it.
    pub before: Option<RoomId>,
    /// The room of the call.
    pub call: Option<RoomId>,
    habits: RoomHabits,
    week: u64,
}

/// Where a room goes, first to last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// The call is there, and no room is open.
    Call,
    Mentioned,
    Unread,
    /// The one looked at before the open one.
    Before,
    /// By how often it is opened.
    Habit(std::cmp::Reverse<u32>),
    Archived,
    Open,
}

impl Likely {
    pub fn place(&self, row: &RoomRow) -> Place {
        let is = |room: &Option<RoomId>| room.as_ref() == Some(&row.id);
        if is(&self.open) {
            Place::Open
        } else if self.open.is_none() && is(&self.call) {
            Place::Call
        } else if row.mentions > 0 {
            Place::Mentioned
        } else if matches!(row.unread, UnreadBadge::Count(_)) {
            Place::Unread
        } else if is(&self.before) {
            Place::Before
        } else if row.archived {
            Place::Archived
        } else {
            Place::Habit(std::cmp::Reverse(self.habits.score(&row.id, self.week)))
        }
    }
}

impl<P> Core<P> {
    /// Count that `room` is being opened. Call it before it is: the open one does not count
    /// again.
    pub(crate) fn note_opening(&self, room: &RoomId) {
        if open_room(&self.rooms.vm().snapshot().open) == Some(room) {
            return;
        }
        let mut habits = self.settings.value::<RoomHabits>().unwrap_or_default();
        habits.opened(room, this_week());
        // One that can't be written holds until Photon stops; the service logs why.
        let _ = self.settings.set(&habits);
    }

    /// The habits as they stand now. The rooms service fills in the rest.
    pub(crate) fn likely(&self) -> Likely {
        Likely {
            habits: self.settings.value::<RoomHabits>().unwrap_or_default(),
            week: this_week(),
            ..Likely::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cmp::Reverse;

    use super::*;

    fn id(name: &str) -> RoomId {
        RoomId::new(name)
    }

    fn row(name: &str) -> RoomRow {
        RoomRow::new(id(name), name)
    }

    #[test]
    fn an_opening_counts_half_as_much_each_week() {
        let mut habits = RoomHabits::default();
        habits.opened(&id("!old"), 10);
        habits.opened(&id("!old"), 10);
        habits.opened(&id("!new"), 12);
        assert_eq!(habits.score(&id("!old"), 10), 2048);
        assert_eq!(habits.score(&id("!old"), 12), 512);
        assert_eq!(habits.score(&id("!new"), 12), 1024);
        assert_eq!(habits.score(&id("!never"), 12), 0);
        assert_eq!(habits.score(&id("!old"), 5000), 0);
        assert_eq!(habits.score(&id("!new"), 3), 1024, "the clock was set back");
    }

    #[test]
    fn rooms_not_opened_for_long_are_forgotten() {
        let mut habits = RoomHabits::default();
        habits.opened(&id("!old"), 10);
        habits.opened(&id("!new"), 21);
        assert_eq!(habits.rooms.len(), 1);
    }

    #[test]
    fn only_so_many_rooms_are_kept_and_the_newest_is_one_of_them() {
        let mut habits = RoomHabits::default();
        habits.opened(&id("!often"), 10);
        habits.opened(&id("!often"), 10);
        for n in 0..=KEPT {
            habits.opened(&id(&format!("!{n}")), 10);
        }
        assert_eq!(habits.rooms.len(), KEPT);
        assert_eq!(habits.score(&id("!often"), 10), 2048);
        assert_eq!(habits.score(&id(&format!("!{KEPT}")), 10), 1024);
    }

    #[test]
    fn what_waits_for_the_user_comes_before_what_they_open_most() {
        let mut likely = Likely {
            open: Some(id("!open")),
            before: Some(id("!before")),
            ..Likely::default()
        };
        likely.habits.opened(&id("!often"), 0);
        let mentioned = RoomRow {
            mentions: 1,
            ..row("!mentioned")
        };
        let unread = RoomRow {
            unread: UnreadBadge::Count(1),
            ..row("!unread")
        };
        let quiet = RoomRow {
            unread: UnreadBadge::Dot,
            ..row("!quiet")
        };
        let archived = RoomRow {
            archived: true,
            ..row("!archived")
        };
        let places = [
            mentioned,
            unread,
            row("!before"),
            row("!often"),
            quiet,
            archived,
            row("!open"),
        ]
        .map(|row| likely.place(&row));
        assert!(places.is_sorted(), "{places:?}");
        assert_eq!(
            places.get(4),
            Some(&Place::Habit(Reverse(0))),
            "news that does not notify is no reason to go first"
        );
    }

    #[test]
    fn the_calls_room_goes_first_only_with_no_room_open() {
        let mut likely = Likely {
            call: Some(id("!call")),
            ..Likely::default()
        };
        assert_eq!(likely.place(&row("!call")), Place::Call);
        likely.open = Some(id("!open"));
        assert_eq!(likely.place(&row("!call")), Place::Habit(Reverse(0)));
    }
}
