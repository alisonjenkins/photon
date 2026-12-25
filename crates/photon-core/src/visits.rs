//! The rooms opened since sign-in, in order, so the user can go back and forward through them
//! as a browser does through pages.

use photon_api::RoomId;
use photon_api::navigation::Visit;

/// How many rooms are remembered. The oldest go first.
const KEPT: usize = 100;

/// The rooms opened, oldest first, and which of them is the one being looked at.
#[derive(Debug, Default)]
pub struct Visits {
    rooms: Vec<RoomId>,
    at: usize,
}

impl Visits {
    /// `room` was opened. A room [`Self::step`] led to keeps its place; any other goes after
    /// the one being looked at, and the rooms that were ahead of it are forgotten.
    pub fn opened(&mut self, room: &RoomId) {
        if self.rooms.get(self.at) == Some(room) {
            return;
        }
        self.rooms.truncate(self.at.saturating_add(1));
        self.rooms.push(room.clone());
        let over = self.rooms.len().saturating_sub(KEPT);
        self.rooms.drain(..over);
        self.at = self.rooms.len().saturating_sub(1);
    }

    /// Move to the nearest room `visit` leads to, passing over `open`, the room on screen, and
    /// the rooms `listed` turns down. `None`, without moving, when there is none that way.
    pub fn step(
        &mut self,
        visit: Visit,
        open: Option<&RoomId>,
        listed: impl Fn(&RoomId) -> bool,
    ) -> Option<RoomId> {
        let wanted = |(_, room): &(usize, &RoomId)| Some(*room) != open && listed(room);
        let rooms = self.rooms.iter().enumerate();
        let (at, room) = match visit {
            Visit::Back => rooms.take(self.at).rev().find(wanted),
            Visit::Forward => rooms.skip(self.at.saturating_add(1)).find(wanted),
        }?;
        let room = room.clone();
        self.at = at;
        Some(room)
    }

    /// The room looked at last, other than `open`.
    pub fn before(&self, open: Option<&RoomId>) -> Option<&RoomId> {
        let until_now = self.rooms.iter().take(self.at.saturating_add(1));
        until_now.rev().find(|room| Some(*room) != open)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visited(rooms: &[&str]) -> Visits {
        let mut visits = Visits::default();
        for room in rooms {
            visits.opened(&RoomId::new(*room));
        }
        visits
    }

    /// Step from `open` and open the room found, as a GUI does.
    fn go(visits: &mut Visits, visit: Visit, open: &str) -> Option<String> {
        let found = visits.step(visit, Some(&RoomId::new(open)), |_| true)?;
        visits.opened(&found);
        Some(found.to_string())
    }

    #[test]
    fn back_and_forward_walk_the_rooms_in_the_order_they_were_opened() {
        let mut visits = visited(&["a", "b", "c"]);
        assert_eq!(go(&mut visits, Visit::Back, "c").as_deref(), Some("b"));
        assert_eq!(go(&mut visits, Visit::Back, "b").as_deref(), Some("a"));
        assert_eq!(go(&mut visits, Visit::Back, "a"), None);
        assert_eq!(go(&mut visits, Visit::Forward, "a").as_deref(), Some("b"));
        assert_eq!(go(&mut visits, Visit::Forward, "b").as_deref(), Some("c"));
        assert_eq!(go(&mut visits, Visit::Forward, "c"), None);
    }

    #[test]
    fn opening_another_room_after_going_back_forgets_what_was_ahead() {
        let mut visits = visited(&["a", "b", "c"]);
        assert_eq!(go(&mut visits, Visit::Back, "c").as_deref(), Some("b"));
        visits.opened(&RoomId::new("d"));
        assert_eq!(go(&mut visits, Visit::Forward, "d"), None);
        assert_eq!(go(&mut visits, Visit::Back, "d").as_deref(), Some("b"));
    }

    #[test]
    fn opening_the_same_room_again_is_one_visit() {
        let mut visits = visited(&["a", "b", "b"]);
        assert_eq!(go(&mut visits, Visit::Back, "b").as_deref(), Some("a"));
    }

    #[test]
    fn a_room_that_is_gone_is_passed_over_and_so_is_the_open_one() {
        let mut visits = visited(&["a", "b", "gone", "b"]);
        let found = visits.step(Visit::Back, Some(&RoomId::new("b")), |room| {
            room.as_str() != "gone"
        });
        assert_eq!(found, Some(RoomId::new("a")));
    }

    #[test]
    fn with_no_room_open_back_leads_to_the_one_before() {
        let mut visits = visited(&["a", "left"]);
        let found = visits.step(Visit::Back, None, |room| room.as_str() != "left");
        assert_eq!(found, Some(RoomId::new("a")));
    }

    #[test]
    fn the_room_before_is_the_last_one_that_is_not_open() {
        let visits = visited(&["a", "b", "c"]);
        let before = |open: Option<&str>| {
            let open = open.map(RoomId::new);
            visits.before(open.as_ref()).map(ToString::to_string)
        };
        assert_eq!(before(Some("c")).as_deref(), Some("b"));
        assert_eq!(before(None).as_deref(), Some("c"));
        assert_eq!(Visits::default().before(None), None);
    }

    #[test]
    fn only_the_newest_rooms_are_kept() {
        let names: Vec<String> = (0..=KEPT).map(|at| at.to_string()).collect();
        let mut visits = visited(&names.iter().map(String::as_str).collect::<Vec<_>>());
        let mut open = KEPT.to_string();
        let mut steps = 0_usize;
        while let Some(room) = go(&mut visits, Visit::Back, &open) {
            open = room;
            steps = steps.saturating_add(1);
        }
        assert_eq!((open.as_str(), steps), ("1", KEPT.saturating_sub(1)));
    }
}
