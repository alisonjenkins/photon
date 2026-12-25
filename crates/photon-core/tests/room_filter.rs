//! Filtering the room list (spec 021 S11), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_api::navigation::{NavigationApi, RailEntry, RoomFilter, RoomSort, RoomStep};
use photon_api::rooms::RoomsApi;
use photon_client::fake::FakeClient;
use photon_client::{Membership, RoomKind, RoomMarks, RoomSummary, RoomTag, UnreadCounts};
use photon_core::FakeCore;
use photon_core::settings::{MemoryStorage, SettingsService, SettingsStorage};
use support::{block_on, fake_client, room_summary, signed_in_core};

const PLAIN: &str = "!plain:example.org";
const UNREAD: &str = "!unread:example.org";
const CLUB_ROOM: &str = "!club-room:example.org";
const BOB: &str = "!bob:example.org";
const INVITE: &str = "!invite:example.org";
const CLUB: &str = "!club:example.org";

fn with(unread: u64, highlights: u64, id: &str) -> RoomSummary {
    RoomSummary {
        unread: UnreadCounts {
            messages: unread,
            notifications: unread,
            highlights,
        },
        ..room_summary(id)
    }
}

fn rooms() -> FakeClient {
    let marks = RoomMarks {
        tag: RoomTag::Favourite,
        ..RoomMarks::default()
    };
    let club = RoomKind::Space {
        children: vec![CLUB_ROOM.to_owned()],
    };
    [
        RoomSummary {
            marks,
            ..with(1, 1, CLUB_ROOM)
        },
        room_summary(PLAIN),
        with(3, 0, UNREAD),
        RoomSummary {
            kind: RoomKind::Direct,
            ..room_summary(BOB)
        },
        RoomSummary {
            membership: Membership::Invited,
            ..room_summary(INVITE)
        },
        RoomSummary {
            kind: club,
            ..room_summary(CLUB)
        },
    ]
    .into_iter()
    .fold(fake_client(), |client, room| client.with_room(room, Vec::new()))
}

fn listed(core: &FakeCore) -> Vec<String> {
    let nav = core.navigation().snapshot();
    nav.visible.iter().map(ToString::to_string).collect()
}

fn started(client: &FakeClient) -> (FakeCore, photon_api::session::Session<photon_api::session::SignedIn>) {
    let (core, session) = signed_in_core(client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    (core, session)
}

#[test]
fn on_home_a_filter_looks_through_every_chat() {
    let (core, _) = started(&rooms());
    assert_eq!(listed(&core), [PLAIN, UNREAD, INVITE]);
    for (filter, expected) in [
        (RoomFilter::Unread, vec![CLUB_ROOM, UNREAD, INVITE]),
        (RoomFilter::People, vec![BOB]),
        (RoomFilter::Favourites, vec![CLUB_ROOM]),
        (RoomFilter::Mentions, vec![CLUB_ROOM, INVITE]),
        (RoomFilter::All, vec![PLAIN, UNREAD, INVITE]),
    ] {
        core.filter_rooms(filter);
        assert_eq!(listed(&core), expected, "{filter:?}");
        assert_eq!(core.navigation().snapshot().filter, filter);
    }
}

#[test]
fn in_a_space_a_filter_looks_through_that_space() {
    let (core, _) = started(&rooms());
    core.show_rail_entry(RailEntry::Space(RoomId::new(CLUB)));
    core.filter_rooms(RoomFilter::Unread);
    assert_eq!(listed(&core), [CLUB_ROOM]);
}

#[test]
fn a_step_goes_to_the_next_room_the_filter_shows() {
    let (core, _) = started(&rooms());
    core.filter_rooms(RoomFilter::Unread);
    assert_eq!(core.step_room(RoomStep::Next), Some(RoomId::new(CLUB_ROOM)));
}

#[test]
fn the_open_room_stays_under_unread_once_read_until_another_opens() {
    let client = rooms();
    let (core, session) = started(&client);
    core.filter_rooms(RoomFilter::Unread);
    block_on(core.open_room(&session, RoomId::new(UNREAD))).expect("it opens");
    block_on(client.mark_read(UNREAD, false)).expect("it is read");
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    assert!(listed(&core).contains(&UNREAD.to_owned()), "it left at once");

    block_on(core.open_room(&session, RoomId::new(PLAIN))).expect("it opens");
    block_on(client.mark_read(CLUB_ROOM, false)).expect("it is read");
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    assert_eq!(listed(&core), [INVITE]);
}

#[test]
fn the_filter_and_the_order_are_kept_for_the_next_launch() {
    let kept: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    let launch = || {
        let storage: Arc<dyn SettingsStorage> = Arc::clone(&kept);
        let settings = SettingsService::new(storage, Some("/kept".into()), || {});
        let (core, _) = photon_core::Core::new(photon_core::FakePort::new(fake_client()));
        core.with_settings(settings)
    };
    launch().filter_rooms(RoomFilter::Favourites);
    launch().sort_rooms(RoomSort::Name);
    let nav = launch().navigation().snapshot();
    assert_eq!(nav.filter, RoomFilter::Favourites);
    assert_eq!(nav.sort, RoomSort::Name);
}

#[test]
fn by_name_invites_and_favourites_still_come_first_and_low_priority_last() {
    let named = |id: &str, name: &str, tag: RoomTag| RoomSummary {
        display_name: name.to_owned(),
        marks: RoomMarks {
            tag,
            ..RoomMarks::default()
        },
        ..room_summary(id)
    };
    let client = [
        named("!low:example.org", "aardvark", RoomTag::LowPriority),
        named("!zoo:example.org", "Zoo", RoomTag::None),
        named("!bees:example.org", "bees", RoomTag::None),
        named("!ants:example.org", "Ants", RoomTag::None),
        named("!top:example.org", "Yaks", RoomTag::Favourite),
        RoomSummary {
            membership: Membership::Invited,
            ..named(INVITE, "Zebras", RoomTag::None)
        },
    ]
    .into_iter()
    .fold(fake_client(), |client, room| client.with_room(room, Vec::new()));
    let (core, _session) = started(&client);
    core.sort_rooms(RoomSort::Name);
    assert_eq!(
        listed(&core),
        [
            INVITE,
            "!top:example.org",
            "!ants:example.org",
            "!bees:example.org",
            "!zoo:example.org",
            "!low:example.org",
        ]
    );
    let first = core.step_room(RoomStep::Next).expect("a room to step to");
    assert_eq!(first.as_str(), INVITE, "stepping goes by another order");
}

#[test]
fn without_the_rail_the_list_shows_every_chat_until_it_is_back() {
    let (core, _) = started(&rooms());
    core.show_rail_entry(RailEntry::Space(RoomId::new(CLUB)));
    core.hide_rail(true);
    let nav = core.navigation().snapshot();
    assert!(nav.rail_hidden && nav.rail.is_empty());
    assert_eq!(listed(&core), [CLUB_ROOM, PLAIN, UNREAD, BOB, INVITE]);

    core.show_rail_entry(RailEntry::People);
    core.move_rail(true);
    assert_eq!(listed(&core).len(), 5, "a hidden rail does not move");
    core.filter_rooms(RoomFilter::People);
    assert_eq!(listed(&core), [BOB]);
    core.filter_rooms(RoomFilter::All);
    core.sort_rooms(RoomSort::Name);
    assert_eq!(listed(&core).first().map(String::as_str), Some(INVITE), "not by name");
    core.sort_rooms(RoomSort::Newest);

    core.hide_rail(false);
    let nav = core.navigation().snapshot();
    assert_eq!((nav.rail_hidden, &nav.shown), (false, &RailEntry::Home));
    assert_eq!(listed(&core), [PLAIN, UNREAD, INVITE]);
}

#[test]
fn without_the_rail_the_open_room_stays_under_unread_once_read() {
    let client = rooms();
    let (core, session) = started(&client);
    core.hide_rail(true);
    core.filter_rooms(RoomFilter::Unread);
    block_on(core.open_room(&session, RoomId::new(UNREAD))).expect("it opens");
    block_on(client.mark_read(UNREAD, false)).expect("it is read");
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    assert_eq!(listed(&core), [CLUB_ROOM, UNREAD, INVITE]);
}

#[test]
fn the_hidden_rail_and_the_filter_are_both_kept_for_the_next_launch() {
    let kept: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    let launch = || {
        let storage: Arc<dyn SettingsStorage> = Arc::clone(&kept);
        let settings = SettingsService::new(storage, Some("/kept".into()), || {});
        let (core, _) = photon_core::Core::new(photon_core::FakePort::new(fake_client()));
        core.with_settings(settings)
    };
    let core = launch();
    core.hide_rail(true);
    core.filter_rooms(RoomFilter::Unread);
    let nav = launch().navigation().snapshot();
    assert_eq!((nav.rail_hidden, nav.filter), (true, RoomFilter::Unread));
}

#[test]
fn the_next_mention_is_found_in_any_space_and_through_any_filter() {
    let (core, _) = started(&rooms());
    core.filter_rooms(RoomFilter::People);
    assert_eq!(
        core.step_room(RoomStep::NextMention),
        Some(RoomId::new(CLUB_ROOM))
    );
}
