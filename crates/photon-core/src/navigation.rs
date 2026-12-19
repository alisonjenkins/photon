//! Moving between rooms, served through `NavigationApi`: the rail's view of the list, the
//! next and previous room, and the room switcher's rows.
//!
//! The rooms service keeps which rail entry is shown and republishes [`NavVm`] whenever the
//! list changes, so the rail never shows a space that left it and its badges stay current.

use std::sync::Arc;

use photon_api::Observable;
use photon_api::RoomId;
use photon_api::calls::{CallStatus, CallVm};
use photon_api::navigation::{
    NavVm, NavigationApi, RailEntry, RailItem, RoomStep, SwitcherRow, SwitcherVm,
};
use photon_api::rooms::{RoomKind, RoomOpenState, RoomRow};
use photon_api::strings::MessageId;

use crate::Core;
use crate::rail::{rail_entries, rail_moved, rail_title, rail_unread, visible_rooms};
use crate::room_step::step_room;
use crate::room_switcher::switcher_label;

/// The rail and the slice of `rows` it shows under `shown`. A `shown` no longer on the rail
/// falls back to Home first.
pub fn nav_of(rows: &[RoomRow], shown: &mut RailEntry, loaded: bool) -> NavVm {
    let entries = rail_entries(rows);
    if !entries.contains(shown) {
        *shown = RailEntry::Home;
    }
    let rail: Arc<[RailItem]> = entries
        .into_iter()
        .map(|entry| RailItem {
            title: rail_title(rows, &entry).into(),
            avatar: space_avatar(rows, &entry),
            unread: rail_unread(rows, &entry),
            entry,
        })
        .collect();
    let visible: Arc<[RoomId]> = visible_rooms(rows, shown)
        .into_iter()
        .map(|row| row.id.clone())
        .collect();
    NavVm {
        title: rail_title(rows, shown).into(),
        empty: empty_text(rows, shown, loaded, visible.is_empty()),
        shown: shown.clone(),
        rail,
        visible,
    }
}

fn space_avatar(rows: &[RoomRow], entry: &RailEntry) -> Option<Arc<str>> {
    let RailEntry::Space(id) = entry else {
        return None;
    };
    rows.iter().find(|row| &row.id == id)?.avatar.clone()
}

/// What the list says in place of rows, or `None` when it has rows to show.
const fn empty_text(
    rows: &[RoomRow],
    shown: &RailEntry,
    loaded: bool,
    nothing_shown: bool,
) -> Option<MessageId> {
    if !loaded {
        return Some(MessageId::LoadingRooms);
    }
    if !nothing_shown {
        return None;
    }
    Some(match shown {
        RailEntry::People => MessageId::NoDirectMessages,
        RailEntry::Home if rows.is_empty() => MessageId::NoRooms,
        RailEntry::Home => MessageId::EveryRoomInASpace,
        RailEntry::Space(_) => MessageId::NoRoomsInSpace,
    })
}

/// The entry to show after a move from `shown`: one of `rows`' rail.
pub fn moved(rows: &[RoomRow], shown: &RailEntry, down: bool) -> RailEntry {
    rail_moved(&rail_entries(rows), shown, down)
}

/// Whether `entry` is on the rail of `rows`.
pub fn on_rail(rows: &[RoomRow], entry: &RailEntry) -> bool {
    rail_entries(rows).contains(entry)
}

/// The room on screen, open or on its way, refused or an invite.
pub const fn open_room(open: &RoomOpenState) -> Option<&RoomId> {
    match open {
        RoomOpenState::Idle => None,
        RoomOpenState::Opening { room }
        | RoomOpenState::Open { room }
        | RoomOpenState::Failed { room, .. }
        | RoomOpenState::Invited { room } => Some(room),
    }
}

/// The room `step` leads to from `open`, among the rooms `shown` holds.
pub fn stepped(
    rows: &[RoomRow],
    shown: &RailEntry,
    open: Option<&RoomId>,
    step: RoomStep,
) -> Option<RoomId> {
    let visible = visible_rooms(rows, shown);
    step_room(&visible, open.map(RoomId::as_str), step).map(|row| row.id.clone())
}

/// The room of a call that is joining, up or reconnecting.
const fn held_call_room(call: &CallVm) -> Option<&RoomId> {
    if matches!(call.status, CallStatus::Idle | CallStatus::Leaving) {
        return None;
    }
    call.room.as_ref()
}

/// Every room but the spaces, marked where the call is, and the row to start on.
pub fn switcher_of(rows: &[RoomRow], open: Option<&RoomId>, call: &CallVm) -> SwitcherVm {
    let call_room = held_call_room(call);
    let rooms: Vec<&RoomRow> = rows
        .iter()
        .filter(|row| !matches!(row.kind, RoomKind::Space { .. }))
        .collect();
    let listed = |id: &&RoomId| rooms.iter().any(|row| &row.id == *id);
    let first = open
        .filter(listed)
        .or_else(|| call_room.filter(listed))
        .or_else(|| rooms.first().map(|row| &row.id))
        .cloned();
    SwitcherVm {
        rows: rooms
            .into_iter()
            .map(|row| SwitcherRow {
                room: row.id.clone(),
                label: switcher_label(row, call_room.map(RoomId::as_str)).into(),
            })
            .collect(),
        first,
    }
}

impl<P> NavigationApi for Core<P> {
    fn navigation(&self) -> &Observable<NavVm> {
        self.rooms.nav()
    }

    fn show_rail_entry(&self, entry: RailEntry) {
        self.rooms.show_rail_entry(entry);
    }

    fn move_rail(&self, down: bool) {
        self.rooms.move_rail(down);
    }

    fn step_room(&self, step: RoomStep) -> Option<RoomId> {
        let room = self.rooms.step_room(step);
        tracing::debug!(?step, found = room.is_some(), "room step");
        room
    }

    fn switcher(&self) -> SwitcherVm {
        let call = self.calls.vm().snapshot();
        self.rooms.switcher(&call)
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use photon_api::calls::CallFailure;
    use photon_api::rooms::UnreadBadge;

    use super::*;

    fn room(id: &str, kind: RoomKind) -> RoomRow {
        RoomRow {
            kind,
            ..RoomRow::new(RoomId::new(id), id.trim_start_matches('!'))
        }
    }

    fn space(id: &str, children: &[&str]) -> RoomRow {
        let children = children.iter().map(|child| RoomId::new(*child)).collect();
        room(id, RoomKind::Space { children })
    }

    fn rows() -> Vec<RoomRow> {
        vec![
            room("!lone", RoomKind::Room),
            space("!work", &["!team"]),
            room("!team", RoomKind::Room),
            room("!ana", RoomKind::Direct),
        ]
    }

    fn work() -> RailEntry {
        RailEntry::Space(RoomId::new("!work"))
    }

    #[test]
    fn a_shown_space_that_left_the_rail_falls_back_to_home() {
        let mut shown = RailEntry::Space(RoomId::new("!gone"));
        let nav = nav_of(&rows(), &mut shown, true);
        assert_eq!(shown, RailEntry::Home);
        assert_eq!(nav.shown, RailEntry::Home);
        assert_eq!(&*nav.visible, [RoomId::new("!lone")]);
    }

    #[test]
    fn a_shown_space_still_on_the_rail_stays() {
        let mut shown = work();
        let nav = nav_of(&rows(), &mut shown, true);
        assert_eq!(nav.shown, work());
        assert_eq!(&*nav.visible, [RoomId::new("!team")]);
        assert_eq!(&*nav.title, "work");
        assert_eq!(nav.empty, None);
    }

    #[test]
    fn a_space_icon_carries_the_spaces_picture() {
        let mut rows = rows();
        rows[1].avatar = Some("mxc://example.org/work".into());
        let nav = nav_of(&rows, &mut RailEntry::Home, true);
        let avatars: Vec<Option<&str>> =
            nav.rail.iter().map(|item| item.avatar.as_deref()).collect();
        assert_eq!(avatars, [None, None, Some("mxc://example.org/work")]);
    }

    #[test]
    fn a_badge_follows_the_rows() {
        let mut rows = rows();
        rows[0].unread = UnreadBadge::Count(3);
        let nav = nav_of(&rows, &mut RailEntry::Home, true);
        assert_eq!(nav.rail[1].unread.count, 3);
        assert!(nav.rail[1].unread.unread);
    }

    #[test]
    fn the_empty_text_waits_for_the_list() {
        assert_eq!(
            nav_of(&[], &mut RailEntry::Home, false).empty,
            Some(MessageId::LoadingRooms)
        );
        assert_eq!(
            nav_of(&rows(), &mut RailEntry::Home, false).empty,
            Some(MessageId::LoadingRooms)
        );
        assert_eq!(
            nav_of(&[], &mut RailEntry::Home, true).empty,
            Some(MessageId::NoRooms)
        );
    }

    #[test]
    fn a_step_from_the_open_room_stays_in_the_shown_entry() {
        let rows = rows();
        let lone = RoomId::new("!lone");
        assert_eq!(
            stepped(&rows, &work(), Some(&lone), RoomStep::Next),
            Some(RoomId::new("!team"))
        );
        assert_eq!(
            stepped(&rows, &RailEntry::Home, Some(&lone), RoomStep::Next),
            None
        );
    }

    #[test]
    fn every_open_state_but_idle_names_its_room() {
        let room = RoomId::new("!a");
        let failed = RoomOpenState::Failed {
            room: room.clone(),
            failure: photon_api::rooms::RoomsFailure::NotSignedIn,
        };
        for state in [
            RoomOpenState::Opening { room: room.clone() },
            RoomOpenState::Open { room: room.clone() },
            failed,
            RoomOpenState::Invited { room: room.clone() },
        ] {
            assert_eq!(open_room(&state), Some(&room));
        }
        assert_eq!(open_room(&RoomOpenState::Idle), None);
    }

    fn call_in(room: &str, status: CallStatus) -> CallVm {
        CallVm {
            room: Some(RoomId::new(room)),
            status,
            ..CallVm::default()
        }
    }

    #[test]
    fn the_switcher_starts_on_the_calls_room_when_none_is_open() {
        let rows = rows();
        let call = call_in("!team", CallStatus::Connected);
        let switcher = switcher_of(&rows, None, &call);
        assert_eq!(switcher.first, Some(RoomId::new("!team")));
        let labels: Vec<&str> = switcher.rows.iter().map(|row| &*row.label).collect();
        assert_eq!(labels, ["lone", "team  (in call)", "ana"]);
    }

    #[test]
    fn a_call_on_its_way_out_marks_nothing() {
        let rows = rows();
        for status in [CallStatus::Idle, CallStatus::Leaving] {
            let switcher = switcher_of(&rows, None, &call_in("!team", status));
            assert_eq!(switcher.first, Some(RoomId::new("!lone")));
            assert_eq!(&*switcher.rows[1].label, "team");
        }
        for status in [
            CallStatus::Joining,
            CallStatus::Reconnecting { attempt: 1 },
            CallStatus::Failed(CallFailure::Busy),
        ] {
            let switcher = switcher_of(&rows, None, &call_in("!team", status));
            assert_eq!(&*switcher.rows[1].label, "team  (in call)");
        }
    }

    #[test]
    fn the_open_room_beats_the_calls_room_and_an_unlisted_one_is_skipped() {
        let rows = rows();
        let call = call_in("!team", CallStatus::Connected);
        let ana = RoomId::new("!ana");
        assert_eq!(switcher_of(&rows, Some(&ana), &call).first, Some(ana));
        let work = RoomId::new("!work");
        assert_eq!(
            switcher_of(&rows, Some(&work), &call).first,
            Some(RoomId::new("!team"))
        );
        assert_eq!(switcher_of(&[], None, &call).first, None);
    }
}
