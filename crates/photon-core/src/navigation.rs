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
    NavVm, NavigationApi, RailEntry, RailItem, RoomFilter, RoomSection, RoomSort, RoomStep,
    SwitcherRow, SwitcherVm, Visit,
};
use photon_api::people::{FoundPerson, PeopleVm};
use photon_api::rooms::{RoomKind, RoomOpenState, RoomRow};
use photon_api::space_folders::RailRow;
use photon_api::space_folders::SpaceFolder;
use photon_api::space_folders::rail_rows;
use photon_api::strings::MessageId;
use photon_text::tr;

use crate::Core;
use crate::rail::{
    Inside, add_favourites, every_chat, filtered_rooms, in_order, is_space, rail_entries,
    rail_moved, rail_title, rail_unread, visible_rooms,
};
use crate::room_habits::Likely;
use crate::room_label::can_be_marked;
use crate::room_search::{FoundRoom, found_rooms};
use crate::room_step::step_room;
use crate::rooms::Arrangement;
use crate::sections::sections_of;
use crate::room_switcher::switcher_label;

/// The rail and the slice of `rows` it shows under `shown`. A `shown` no longer on the rail
/// falls back to Home first. `kept`, the open room, stays listed though `filter` leaves it out.
pub fn nav_of(
    rows: &[RoomRow],
    shown: &mut RailEntry,
    how: &Arrangement,
    open: Option<&RoomId>,
    kept: Option<&RoomId>,
    loaded: bool,
) -> NavVm {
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
    let mut listed = filtered_rooms(rows, shown, how.filter, kept);
    if how.favourites_everywhere && how.filter == RoomFilter::All && *shown != RailEntry::People {
        add_favourites(&mut listed, rows);
    }
    let inside = Inside::of(rows, shown);
    in_order(&mut listed, &inside, how.sort);
    let sections = sections_of(rows, &listed, &inside, how, open).into();
    let unread = listed.iter().any(|row| can_be_marked(row));
    let visible: Arc<[RoomId]> = listed.into_iter().map(|row| row.id.clone()).collect();
    NavVm {
        title: rail_title(rows, shown).into(),
        empty: empty_text(rows, shown, how.filter, loaded, visible.is_empty()),
        shown: shown.clone(),
        filter: how.filter,
        sort: how.sort,
        favourites_everywhere: how.favourites_everywhere,
        rail,
        rail_hidden: false,
        visible,
        sections,
        unread,
    }
}

/// The list while the rail is hidden: every chat the filter lets through, and the `kept` one.
pub fn nav_without_rail(
    rows: &[RoomRow],
    how: &Arrangement,
    open: Option<&RoomId>,
    kept: Option<&RoomId>,
    loaded: bool,
) -> NavVm {
    let mut listed = every_chat(rows, how.filter, kept);
    // No space shows, so no room is in one inside it.
    let inside = Inside::default();
    in_order(&mut listed, &inside, how.sort);
    let sections = sections_of(rows, &listed, &inside, how, open).into();
    let unread = listed.iter().any(|row| can_be_marked(row));
    let visible: Arc<[RoomId]> = listed.into_iter().map(|row| row.id.clone()).collect();
    let empty = match how.filter {
        _ if !loaded => Some(MessageId::LoadingRooms),
        _ if !visible.is_empty() => None,
        RoomFilter::All => Some(MessageId::NoRooms),
        _ => Some(MessageId::NoRoomsInFilter),
    };
    NavVm {
        rail_hidden: true,
        favourites_everywhere: how.favourites_everywhere,
        title: Arc::from(tr!("Rooms")),
        filter: how.filter,
        sort: how.sort,
        visible,
        sections,
        unread,
        empty,
        ..NavVm::default()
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
    filter: RoomFilter,
    loaded: bool,
    nothing_shown: bool,
) -> Option<MessageId> {
    if !loaded {
        return Some(MessageId::LoadingRooms);
    }
    if !nothing_shown {
        return None;
    }
    if !matches!(filter, RoomFilter::All) {
        return Some(MessageId::NoRoomsInFilter);
    }
    Some(match shown {
        RailEntry::People => MessageId::NoDirectMessages,
        RailEntry::Home if rows.is_empty() => MessageId::NoRooms,
        RailEntry::Home => MessageId::EveryRoomInASpace,
        RailEntry::Space(_) => MessageId::NoRoomsInSpace,
    })
}

/// The spaces of `rail` that hold `room`, itself or through a subspace.
pub fn spaces_of(rows: &[RoomRow], rail: &[RailItem], room: &RoomId) -> Vec<RailItem> {
    let holds = |item: &&RailItem| {
        matches!(item.entry, RailEntry::Space(_))
            && visible_rooms(rows, &item.entry)
                .iter()
                .any(|row| row.id == *room)
    };
    rail.iter().filter(holds).cloned().collect()
}

/// The entry to show after a move along the rail of `nav`, whose `folders` keep their spaces
/// together.
fn moved(nav: &NavVm, folders: &[SpaceFolder], down: bool) -> RailEntry {
    let rows = rail_rows(&nav.rail, folders);
    let entries: Vec<RailEntry> = rows
        .iter()
        .flat_map(|row| match row {
            RailRow::Entry(item) => std::slice::from_ref(item),
            RailRow::Folder { spaces, .. } => spaces.as_slice(),
        })
        .map(|item| item.entry.clone())
        .collect();
    rail_moved(&entries, &nav.shown, down)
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

/// The room `step` leads to from `open`, among the `listed` ones, or for the next mention among
/// every chat.
pub fn stepped(
    rows: &[RoomRow],
    listed: &[RoomId],
    open: Option<&RoomId>,
    step: RoomStep,
) -> Option<RoomId> {
    if step == RoomStep::NextMention {
        let chats: Vec<&RoomRow> = rows.iter().filter(|row| !is_space(row)).collect();
        return step_room(&chats, open.map(RoomId::as_str), step).map(|row| row.id.clone());
    }
    let visible: Vec<&RoomRow> = listed
        .iter()
        .filter_map(|id| rows.iter().find(|row| row.id == *id))
        .collect();
    step_room(&visible, open.map(RoomId::as_str), step).map(|row| row.id.clone())
}

/// The room of a call that is joining, up or reconnecting.
const fn held_call_room(call: &CallVm) -> Option<&RoomId> {
    if matches!(call.status, CallStatus::Idle | CallStatus::Leaving) {
        return None;
    }
    call.room.as_ref()
}

/// The people of `search` for the switcher to list under the direct chats in `rows`, when it is
/// the search for `query`.
///
/// A row does not say whom its chat is with, so someone is left out only when a chat found has
/// both their name and their picture. Anyone else picked still opens the chat they already have.
fn people_found(rows: &[FoundRoom<'_>], query: &str, search: &PeopleVm) -> Vec<FoundPerson> {
    if *search.query != *query.trim() {
        return Vec::new();
    }
    let has_a_chat = |person: &FoundPerson| {
        rows.iter().any(|found| {
            found.row.kind == RoomKind::Direct
                && found.row.name == person.name
                && person.avatar.is_some()
                && found.row.avatar == person.avatar
        })
    };
    search
        .people
        .iter()
        .filter(|person| !has_a_chat(person))
        .cloned()
        .collect()
}

/// The rooms and direct chats `query` finds, marked where the call is, the people `search`
/// found for it, and the row to start on, the first. A blank query lists every room, the
/// `likely` ones first.
pub fn switcher_of(
    rows: &[RoomRow],
    query: &str,
    call: &CallVm,
    search: &PeopleVm,
    mut likely: Likely,
) -> SwitcherVm {
    let call_room = held_call_room(call);
    likely.call = call_room.cloned();
    let found = found_rooms(rows, query, |row| likely.place(row));
    let first = found.first().map(|found| found.row.id.clone());
    let people = people_found(&found, query, search);
    let same_text = *search.query == *query.trim();
    let address = crate::join::parse(query).is_some();
    SwitcherVm {
        first_person: search
            .only_match()
            .filter(|user| found.is_empty() && people.iter().any(|person| &person.user == *user))
            .cloned(),
        note: search.status().filter(|_| {
            !address && same_text && (found.is_empty() || search.searching || search.failed)
        }),
        people,
        address,
        rows: found
            .into_iter()
            .map(|FoundRoom { row, space }| SwitcherRow {
                room: row.id.clone(),
                label: switcher_label(row, call_room.map(RoomId::as_str)).into(),
                avatar: row.avatar.clone(),
                space: space.cloned(),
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

    fn filter_rooms(&self, filter: RoomFilter) {
        tracing::debug!(?filter, "room filter");
        self.rooms.filter(filter);
        self.keep_filter(filter);
    }

    fn sort_rooms(&self, sort: RoomSort) {
        tracing::debug!(?sort, "room list order");
        self.rooms.sort(sort);
        self.keep_sort(sort);
    }

    fn show_favourites_everywhere(&self, everywhere: bool) {
        tracing::debug!(everywhere, "favourites in every list");
        self.rooms.favourites_everywhere(everywhere);
        self.keep_favourites_everywhere(everywhere);
    }

    fn fold_section(&self, section: RoomSection, folded: bool) {
        tracing::debug!(?section, folded, "room list section");
        let all_folded = self.rooms.fold(section, folded);
        self.keep_folded(&all_folded);
    }

    fn hide_rail(&self, hidden: bool) {
        tracing::debug!(hidden, "spaces rail");
        self.rooms.hide_rail(hidden);
        self.keep_rail_hidden(hidden);
    }

    fn move_rail(&self, down: bool) {
        let nav = self.navigation().snapshot();
        let folders = self.space_folders.vm().snapshot();
        self.rooms.show_rail_entry(moved(&nav, &folders, down));
    }

    fn spaces_of(&self, room: &RoomId) -> Vec<RailItem> {
        self.rooms.spaces_of(room)
    }

    fn step_room(&self, step: RoomStep) -> Option<RoomId> {
        let room = self.rooms.step_room(step);
        tracing::debug!(?step, found = room.is_some(), "room step");
        room
    }

    fn visit_room(&self, visit: Visit) -> Option<RoomId> {
        let room = self.rooms.visit_room(visit);
        tracing::debug!(?visit, found = room.is_some(), "room visit");
        room
    }

    fn switcher(&self, query: &str) -> SwitcherVm {
        let call = self.calls.vm().snapshot();
        self.rooms
            .switcher(query, &call, &self.people.vm().snapshot(), self.likely())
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

    /// A search for people that has not run.
    fn nobody() -> PeopleVm {
        PeopleVm::default()
    }

    #[test]
    fn a_shown_space_that_left_the_rail_falls_back_to_home() {
        let mut shown = RailEntry::Space(RoomId::new("!gone"));
        let nav = nav_of(&rows(), &mut shown, &Arrangement::default(), None, None, true);
        assert_eq!(shown, RailEntry::Home);
        assert_eq!(nav.shown, RailEntry::Home);
        assert_eq!(&*nav.visible, [RoomId::new("!lone")]);
    }

    #[test]
    fn a_shown_space_still_on_the_rail_stays() {
        let mut shown = work();
        let nav = nav_of(&rows(), &mut shown, &Arrangement::default(), None, None, true);
        assert_eq!(nav.shown, work());
        assert_eq!(&*nav.visible, [RoomId::new("!team")]);
        assert_eq!(&*nav.title, "work");
        assert_eq!(nav.empty, None);
    }

    #[test]
    fn a_space_icon_carries_the_spaces_picture() {
        let mut rows = rows();
        rows[1].avatar = Some("mxc://example.org/work".into());
        let nav = nav_of(&rows, &mut RailEntry::Home, &Arrangement::default(), None, None, true);
        let avatars: Vec<Option<&str>> =
            nav.rail.iter().map(|item| item.avatar.as_deref()).collect();
        assert_eq!(avatars, [None, None, Some("mxc://example.org/work")]);
    }

    #[test]
    fn a_badge_follows_the_rows() {
        let mut rows = rows();
        rows[0].unread = UnreadBadge::Count(3);
        let nav = nav_of(&rows, &mut RailEntry::Home, &Arrangement::default(), None, None, true);
        assert_eq!(nav.rail[1].unread.count, 3);
        assert!(nav.rail[1].unread.unread);
    }

    #[test]
    fn the_empty_text_waits_for_the_list() {
        assert_eq!(
            nav_of(&[], &mut RailEntry::Home, &Arrangement::default(), None, None, false).empty,
            Some(MessageId::LoadingRooms)
        );
        assert_eq!(
            nav_of(&rows(), &mut RailEntry::Home, &Arrangement::default(), None, None, false).empty,
            Some(MessageId::LoadingRooms)
        );
        assert_eq!(
            nav_of(&[], &mut RailEntry::Home, &Arrangement::default(), None, None, true).empty,
            Some(MessageId::NoRooms)
        );
    }

    #[test]
    fn a_step_from_the_open_room_stays_among_the_listed() {
        let rows = rows();
        let lone = RoomId::new("!lone");
        assert_eq!(
            stepped(&rows, &[RoomId::new("!team")], Some(&lone), RoomStep::Next),
            Some(RoomId::new("!team"))
        );
        assert_eq!(
            stepped(&rows, std::slice::from_ref(&lone), Some(&lone), RoomStep::Next),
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
        let switcher = switcher_of(&rows, "", &call, &nobody(), Likely::default());
        assert_eq!(switcher.first, Some(RoomId::new("!team")));
        let labels: Vec<&str> = switcher.rows.iter().map(|row| &*row.label).collect();
        assert_eq!(labels, ["team  (in call)", "lone", "ana"]);
    }

    #[test]
    fn a_call_on_its_way_out_marks_nothing() {
        let rows = rows();
        for status in [CallStatus::Idle, CallStatus::Leaving] {
            let switcher = switcher_of(&rows, "", &call_in("!team", status), &nobody(), Likely::default());
            assert_eq!(switcher.first, Some(RoomId::new("!lone")));
            assert_eq!(&*switcher.rows[1].label, "team");
        }
        for status in [
            CallStatus::Joining,
            CallStatus::Reconnecting { attempt: 1 },
            CallStatus::Failed(CallFailure::Busy),
        ] {
            let switcher = switcher_of(&rows, "", &call_in("!team", status), &nobody(), Likely::default());
            assert_eq!(&*switcher.rows[0].label, "team  (in call)");
        }
    }

    /// `room` is on screen.
    fn in_room(room: &str) -> Likely {
        let mut likely = Likely::default();
        likely.open = Some(RoomId::new(room));
        likely
    }

    #[test]
    fn the_open_room_goes_last_and_the_calls_room_stays_in_its_place() {
        let rows = rows();
        let call = call_in("!team", CallStatus::Connected);
        let switcher = switcher_of(&rows, "", &call, &nobody(), in_room("!lone"));
        let labels: Vec<&str> = switcher.rows.iter().map(|row| &*row.label).collect();
        assert_eq!(labels, ["team  (in call)", "ana", "lone"]);
        assert_eq!(switcher.first, Some(RoomId::new("!team")));
        let none = switcher_of(&[], "", &call, &nobody(), Likely::default());
        assert_eq!(none.first, None);
    }

    #[test]
    fn typing_starts_on_the_best_match_even_if_it_is_open() {
        let rows = rows();
        let call = call_in("!lone", CallStatus::Connected);
        let found = switcher_of(&rows, "an", &call, &nobody(), in_room("!lone"));
        assert_eq!(found.first, Some(RoomId::new("!ana")));
        assert_eq!(found.rows.len(), 1);
        let found = switcher_of(&rows, "lone", &call, &nobody(), in_room("!lone"));
        assert_eq!(found.first, Some(RoomId::new("!lone")));
    }

    #[test]
    fn a_row_names_its_space_and_carries_its_picture() {
        let mut rows = rows();
        rows[2].avatar = Some("mxc://example.org/team".into());
        let listed = switcher_of(&rows, "", &CallVm::default(), &nobody(), Likely::default());
        let spaces: Vec<Option<&str>> =
            listed.rows.iter().map(|row| row.space.as_deref()).collect();
        assert_eq!(spaces, [None, Some("work"), None]);
        assert_eq!(
            listed.rows[1].avatar.as_deref(),
            Some("mxc://example.org/team")
        );
    }

    fn person(id: &str, name: &str, avatar: Option<&str>) -> FoundPerson {
        FoundPerson {
            user: photon_api::UserId::new(id),
            name: name.into(),
            avatar: avatar.map(Into::into),
        }
    }

    fn search(query: &str, people: Vec<FoundPerson>) -> PeopleVm {
        PeopleVm {
            query: query.into(),
            people: people.into(),
            ..PeopleVm::default()
        }
    }

    fn typed(rows: &[RoomRow], query: &str, search: &PeopleVm) -> SwitcherVm {
        switcher_of(rows, query, &CallVm::default(), search, Likely::default())
    }

    #[test]
    fn a_rooms_address_or_link_is_offered_to_look_up() {
        let nobody = PeopleVm::default();
        for text in [
            "#new:example.org",
            " https://matrix.to/#/#new:example.org ",
            "matrix:r/new:example.org",
        ] {
            let found = typed(&rows(), text, &search(text.trim(), Vec::new()));
            assert!(found.address, "{text}");
            assert_eq!(found.note, None, "a room is not a person: {text}");
        }
        for text in ["", "new", "#new", "@zoe:example.org", "https://example.org"] {
            assert!(!typed(&rows(), text, &nobody).address, "{text}");
        }
    }

    #[test]
    fn people_are_listed_only_for_the_text_they_were_searched_by() {
        let found = search("zo", vec![person("@zoe:x", "Zoe", None)]);
        assert_eq!(typed(&rows(), " zo ", &found).people.len(), 1);
        assert!(typed(&rows(), "zoe", &found).people.is_empty());
        assert_eq!(typed(&rows(), "zoe", &found).note, None);
    }

    #[test]
    fn a_person_is_suggested_only_with_no_room_and_no_doubt() {
        let zoe = person("@zoe:x", "Zoe", None);
        let one = search("zo", vec![zoe.clone()]);
        let listed = typed(&rows(), "zo", &one);
        assert_eq!(listed.first, None);
        assert_eq!(listed.first_person, Some(zoe.user.clone()));

        let two = search("zo", vec![zoe, person("@zora:x", "Zora", None)]);
        assert_eq!(typed(&rows(), "zo", &two).first_person, None);

        let ana = search("ana", vec![person("@anabel:x", "Anabel", None)]);
        let listed = typed(&rows(), "ana", &ana);
        assert_eq!(listed.first, Some(RoomId::new("!ana")));
        assert_eq!(listed.first_person, None, "the chat comes first");
    }

    #[test]
    fn someone_whose_chat_is_listed_is_not_listed_twice() {
        let mut rows = rows();
        rows[3].avatar = Some("mxc://x/ana".into());
        let found = search(
            "ana",
            vec![
                person("@ana:x", "ana", Some("mxc://x/ana")),
                person("@ana:elsewhere", "ana", None),
            ],
        );
        let listed = typed(&rows, "ana", &found);
        let ids: Vec<&str> = listed.people.iter().map(|p| p.user.as_str()).collect();
        assert_eq!(ids, ["@ana:elsewhere"], "another ana is still offered");
    }

    #[test]
    fn the_note_stays_quiet_when_a_room_was_found_and_nobody_else() {
        let none = search("team", Vec::new());
        assert_eq!(typed(&rows(), "team", &none).note, None);
        let none = search("zzz", Vec::new());
        assert!(typed(&rows(), "zzz", &none).note.is_some());
        let searching = PeopleVm {
            searching: true,
            ..search("team", Vec::new())
        };
        assert!(typed(&rows(), "team", &searching).note.is_some());
    }
}
