//! The room menu over the fake client: what each line does to the room list (parity row R5).
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::RoomId;
use photon_api::navigation::NavigationApi;
use photon_api::navigation::RoomFilter;
use photon_api::room_menu::DropAt;
use photon_api::room_menu::OWN_SECTION_MAX_CHARS;
use photon_api::room_menu::RoomMenuApi;
use photon_api::room_menu::RoomMenuVm;
use photon_api::room_menu::RoomMove;
use photon_api::room_menu::RoomTag;
use photon_api::rooms::RoomsApi;
use photon_api::rooms::RoomsFailure;
use photon_api::rooms::UnreadBadge;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_client::Membership;
use photon_client::RoomSummary;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use support::{block_on, fake_client, room_summary, signed_in_core};

const GAMES: &str = "!games:example.org";
const PLANS: &str = "!plans:example.org";
const TEAM: &str = "!team:example.org";
const INVITE: &str = "!invite:example.org";

fn listed() -> (FakeCore, Session<SignedIn>, FakeClient) {
    let client = fake_client()
        .with_room(room_summary(GAMES), Vec::new())
        .with_room(room_summary(PLANS), Vec::new())
        .with_room(room_summary(TEAM), Vec::new())
        .with_room(
            RoomSummary {
                membership: Membership::Invited,
                ..room_summary(INVITE)
            },
            Vec::new(),
        );
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    (core, session, client)
}

fn order(core: &FakeCore) -> Vec<String> {
    let rows = core.room_list().snapshot();
    for (index, row) in rows.iter().enumerate() {
        assert_eq!(usize::try_from(row.order_key), Ok(index));
    }
    rows.iter()
        .map(|row| row.id.to_string())
        .filter(|id| id != INVITE)
        .collect()
}

fn menu(core: &FakeCore) -> Option<RoomMenuVm> {
    core.room_menu().snapshot().as_ref().clone()
}

fn tag(core: &FakeCore, session: &Session<SignedIn>, room: &str, tag: RoomTag) {
    core.open_room_menu(&RoomId::new(room));
    block_on(core.tag_room(session, tag).expect("it asks"));
}

fn badge(core: &FakeCore, room: &str) -> UnreadBadge {
    core.room_list()
        .snapshot()
        .iter()
        .find(|row| row.id.as_str() == room)
        .expect("the room is listed")
        .unread
}

#[test]
fn favourites_come_first_and_low_priority_last_before_a_sync_says_so() {
    let (core, session, _) = listed();
    assert_eq!(order(&core), [GAMES, PLANS, TEAM]);
    tag(&core, &session, TEAM, RoomTag::Favourite);
    tag(&core, &session, GAMES, RoomTag::LowPriority);
    assert_eq!(order(&core), [TEAM, PLANS, GAMES]);
    core.poll_room_list(&session);
    assert_eq!(order(&core), [TEAM, PLANS, GAMES], "after the sync");
    assert_eq!(
        menu(&core),
        None,
        "a request that worked left the menu open"
    );

    core.open_room_menu(&RoomId::new(TEAM));
    assert_eq!(menu(&core).map(|menu| menu.tag), Some(RoomTag::Favourite));
    tag(&core, &session, TEAM, RoomTag::None);
    tag(&core, &session, GAMES, RoomTag::None);
    assert_eq!(order(&core), [GAMES, PLANS, TEAM]);
}

#[test]
fn a_room_marked_unread_reads_as_unread_until_it_is_marked_read() {
    let (core, session, client) = listed();
    let plans = RoomId::new(PLANS);
    core.open_room_menu(&plans);
    assert_eq!(menu(&core).map(|menu| menu.unread), Some(false));
    block_on(core.mark_room_unread(&session).expect("it asks"));
    assert_eq!(badge(&core, PLANS), UnreadBadge::Dot);
    core.poll_room_list(&session);
    assert_eq!(badge(&core, PLANS), UnreadBadge::Dot);

    core.open_room_menu(&plans);
    assert_eq!(menu(&core).map(|menu| menu.unread), Some(true));
    block_on(core.mark_room_read(&session).expect("it asks"));
    assert_eq!(badge(&core, PLANS), UnreadBadge::None);
    assert_eq!(client.receipts_sent(PLANS), 1);
}

#[test]
fn a_notification_marks_its_room_read_without_a_menu() {
    let (core, session, client) = listed();
    let plans = RoomId::new(PLANS);
    core.open_room_menu(&plans);
    block_on(core.mark_room_unread(&session).expect("it asks"));
    core.open_room_menu(&RoomId::new(TEAM));

    block_on(core.mark_notified_read(&session, &plans).expect("it asks"));
    assert_eq!(badge(&core, PLANS), UnreadBadge::None);
    assert_eq!(client.receipts_sent(PLANS), 1);
    assert_eq!(client.receipts_sent(TEAM), 0);
    assert!(menu(&core).is_some(), "the menu of another room closed");

    let invite = RoomId::new(INVITE);
    assert!(core.mark_notified_read(&session, &invite).is_none());
}

#[test]
fn a_refused_mark_leaves_the_list_alone_and_says_so_on_the_menu() {
    let (core, session, client) = listed();
    client.fail_next(Operation::TagRoom, "down");
    tag(&core, &session, TEAM, RoomTag::Favourite);
    assert_eq!(order(&core), [GAMES, PLANS, TEAM]);
    let shown = menu(&core).expect("the menu stays");
    assert!(!shown.busy);
    assert_eq!(
        shown.failure,
        Some(RoomsFailure::Failed {
            operation: "Moving the room in the list"
        })
    );
}

#[test]
fn only_a_joined_room_has_a_menu() {
    let (core, session, _) = listed();
    core.open_room_menu(&RoomId::new(INVITE));
    core.open_room_menu(&RoomId::new("!nowhere:example.org"));
    assert_eq!(menu(&core), None);
    assert!(core.mark_room_unread(&session).is_none());
}

#[test]
fn signing_out_closes_the_menu() {
    let (core, session, _) = listed();
    core.open_room_menu(&RoomId::new(TEAM));
    drop(core.sign_out(session));
    assert_eq!(menu(&core), None);
}

#[test]
fn a_room_is_muted_and_unmuted() {
    let (core, session, client) = listed();
    let open = || {
        core.open_room_menu(&RoomId::new(TEAM));
        block_on(core.read_room_menu(&session).expect("it looks"));
        menu(&core).expect("the menu is open").muted
    };
    assert!(!open());
    block_on(core.mute_room(&session, true).expect("it asks"));
    assert_eq!(menu(&core), None);
    assert!(open(), "the room is not muted");

    client.fail_next(Operation::SetRoomNotify, "down");
    block_on(core.mute_room(&session, false).expect("it asks"));
    let shown = menu(&core).expect("the menu stays");
    assert!(shown.muted && shown.failure.is_some(), "{shown:?}");

    block_on(core.mute_room(&session, false).expect("it asks"));
    assert!(!open(), "the room is still muted");
}

#[test]
fn a_menu_whose_room_cannot_be_read_still_works() {
    let (core, session, client) = listed();
    client.fail_next(Operation::RoomDetails, "down");
    core.open_room_menu(&RoomId::new(TEAM));
    block_on(core.read_room_menu(&session).expect("it looks"));
    let shown = menu(&core).expect("the menu stays");
    assert!(!shown.muted && !shown.busy && shown.failure.is_none());
    core.close_room_menu();
    assert!(core.read_room_menu(&session).is_none());
}

#[test]
fn an_archived_room_is_only_in_the_archived_list_until_it_is_brought_back() {
    let (core, session, _) = listed();
    let shown = |filter| {
        core.filter_rooms(filter);
        let nav = core.navigation().snapshot();
        nav.visible.iter().map(ToString::to_string).collect::<Vec<_>>()
    };
    let archive = |archived| {
        core.open_room_menu(&RoomId::new(PLANS));
        block_on(core.archive_room(&session, archived).expect("it asks"));
    };
    archive(true);
    assert_eq!(shown(RoomFilter::All), [INVITE, GAMES, TEAM]);
    assert_eq!(shown(RoomFilter::Archived), [PLANS]);
    core.poll_room_list(&session);
    assert_eq!(shown(RoomFilter::Archived), [PLANS], "after the sync");

    core.open_room_menu(&RoomId::new(PLANS));
    assert_eq!(menu(&core).map(|menu| menu.archived), Some(true));
    archive(false);
    assert_eq!(shown(RoomFilter::All), [INVITE, GAMES, PLANS, TEAM]);
    assert_eq!(shown(RoomFilter::Archived), <[&str; 0]>::default());
}

/// The headings of the list, each with its rooms.
fn headings(core: &FakeCore) -> Vec<(String, Vec<String>)> {
    let nav = core.navigation().snapshot();
    nav.sections
        .iter()
        .map(|section| {
            let rooms = section.rooms.iter().map(ToString::to_string).collect();
            (section.title.to_string(), rooms)
        })
        .collect()
}

#[test]
fn rooms_go_under_headings_of_the_users_own_by_name() {
    let (core, session, _) = listed();
    let put = |room: &str, section: Option<&str>| {
        core.open_room_menu(&RoomId::new(room));
        block_on(core.set_own_section(&session, section).expect("it asks"));
    };
    let named = |name: &str, room: &str| (name.to_owned(), vec![room.to_owned()]);
    put(TEAM, Some(" Work "));
    put(PLANS, Some("home"));
    let expected = [
        named("Invites", INVITE),
        named("home", PLANS),
        named("Work", TEAM),
        named("Rooms", GAMES),
    ];
    assert_eq!(headings(&core), expected);
    core.poll_room_list(&session);
    assert_eq!(headings(&core), expected, "after the sync");

    core.open_room_menu(&RoomId::new(TEAM));
    let shown = menu(&core).expect("the menu is open");
    assert_eq!(shown.own_section.as_deref(), Some("Work"));
    let every: Vec<&str> = shown.own_sections.iter().map(|name| &**name).collect();
    assert_eq!(every, ["home", "Work"]);

    put(PLANS, None);
    let rooms = vec![GAMES.to_owned(), PLANS.to_owned()];
    assert_eq!(headings(&core).last(), Some(&("Rooms".to_owned(), rooms)));
}

#[test]
fn a_blank_or_overlong_heading_is_not_asked_for() {
    let (core, session, _) = listed();
    core.open_room_menu(&RoomId::new(TEAM));
    let longest = "é".repeat(OWN_SECTION_MAX_CHARS);
    let long = format!("{longest}é");
    for name in ["", "  ", &long] {
        assert!(core.set_own_section(&session, Some(name)).is_none());
    }
    assert!(core.set_own_section(&session, Some(&longest)).is_some());
}

#[test]
fn favourites_are_put_in_order_by_hand_and_stay_in_it() {
    let (core, session, client) = listed();
    let favourites = |rooms: [&str; 3]| {
        let rooms = rooms.map(ToOwned::to_owned).to_vec();
        ("Favourites".to_owned(), rooms)
    };
    for room in [GAMES, PLANS, TEAM] {
        tag(&core, &session, room, RoomTag::Favourite);
    }
    assert!(headings(&core).contains(&favourites([GAMES, PLANS, TEAM])));

    core.open_room_menu(&RoomId::new(TEAM));
    let shown = menu(&core).expect("the menu is open");
    assert!(shown.may_move_up && !shown.may_move_down);
    assert!(core.move_room(&session, RoomMove::Down).is_none());
    block_on(core.move_room(&session, RoomMove::Up).expect("it asks"));
    assert_eq!(menu(&core), None, "the menu stayed open");
    assert!(headings(&core).contains(&favourites([GAMES, TEAM, PLANS])));
    core.poll_room_list(&session);
    let after = headings(&core);
    assert!(after.contains(&favourites([GAMES, TEAM, PLANS])), "{after:?}");

    client.fail_next(Operation::TagRoom, "refused");
    core.open_room_menu(&RoomId::new(TEAM));
    block_on(core.move_room(&session, RoomMove::Up).expect("it asks"));
    assert!(menu(&core).is_some_and(|menu| menu.failure.is_some()));
    assert!(headings(&core).contains(&favourites([GAMES, TEAM, PLANS])));

    tag(&core, &session, TEAM, RoomTag::None);
    core.open_room_menu(&RoomId::new(TEAM));
    let shown = menu(&core).expect("the menu is open");
    assert!(!shown.may_move_up && !shown.may_move_down);
}

#[test]
fn a_favourite_is_dragged_to_its_place_with_no_menu_open() {
    let (core, session, client) = listed();
    for room in [GAMES, PLANS, TEAM] {
        tag(&core, &session, room, RoomTag::Favourite);
    }
    let favourites = |rooms: [&str; 3]| {
        let rooms = rooms.map(ToOwned::to_owned).to_vec();
        headings(&core).contains(&("Favourites".to_owned(), rooms))
    };
    let drag = |room: &str, onto: &str, at| {
        core.drop_room(&session, &RoomId::new(room), &RoomId::new(onto), at)
    };
    assert!(favourites([GAMES, PLANS, TEAM]));

    let first = drag(TEAM, GAMES, DropAt::Above).expect("it asks");
    assert!(drag(PLANS, GAMES, DropAt::Above).is_none(), "two drags at once");
    assert_eq!(block_on(first), Ok(()));
    core.poll_room_list(&session);
    assert!(favourites([TEAM, GAMES, PLANS]));
    assert!(drag(TEAM, GAMES, DropAt::Above).is_none(), "it is there");

    client.fail_next(Operation::TagRoom, "refused");
    let refused = drag(TEAM, PLANS, DropAt::Below).expect("it asks");
    assert!(block_on(refused).is_err());
    assert!(favourites([TEAM, GAMES, PLANS]));

    tag(&core, &session, PLANS, RoomTag::None);
    assert!(drag(TEAM, PLANS, DropAt::Below).is_none(), "another heading");
}
