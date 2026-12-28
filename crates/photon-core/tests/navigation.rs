//! Moving between rooms through `NavigationApi`, with no GUI and no network: the contract
//! suite over the fake port, then the rail's words. How the rail follows a changing list is
//! tested in `photon-core`'s `navigation` module.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

mod support;

use std::sync::{Mutex, PoisonError};

use photon_client::fake::FakeClient;
use photon_client::{Membership, RoomKind, RoomPowers, RoomSummary, UnreadCounts};
use photon_api::contract::navigation::{NavSeed, NavigationSubject, navigation_contract};
use photon_api::navigation::{NavigationApi, RailEntry};
use photon_api::rooms::RoomsApi;
use photon_api::session::{BoxFuture, Session, SignedIn, SignedOut};
use photon_api::strings::MessageId;
use photon_core::{Core, FakeCore, FakePort};
use support::{SECRET, USER, block_on, signed_in};

const SEED: NavSeed = NavSeed {
    lone: "!lone:example.org",
    space: "!work:example.org",
    team: "!team:example.org",
    subspace: "!sub:example.org",
    design: "!design:example.org",
    direct: "!ana:example.org",
};

fn summary(id: &str, name: &str, kind: RoomKind, notifying: u64, mentions: u64) -> RoomSummary {
    RoomSummary {
        powers: RoomPowers::default(),
        marks: photon_client::RoomMarks::default(),
        topic: None,
        versions: photon_client::RoomVersions::default(),
        public: false,
        call: Vec::new(),
        avatar: None,
        room_id: id.to_owned(),
        display_name: name.to_owned(),
        encrypted: true,
        call_intent: photon_client::CallIntent::Unspecified,
        unread: UnreadCounts {
            messages: 0,
            notifications: notifying,
            highlights: mentions,
        },
        membership: Membership::Joined,
        kind,
    }
}

fn space(id: &str, name: &str, children: &[&str]) -> RoomSummary {
    let children = children.iter().map(|child| (*child).to_owned()).collect();
    summary(id, name, RoomKind::Space { children }, 0, 0)
}

fn rooms() -> Vec<RoomSummary> {
    vec![
        summary(SEED.lone, "Lone", RoomKind::Room, 0, 0),
        space(SEED.space, "Work", &[SEED.team, SEED.subspace]),
        summary(SEED.team, "Team", RoomKind::Room, 2, 1),
        space(SEED.subspace, "Design space", &[SEED.design]),
        summary(SEED.design, "Design", RoomKind::Room, 4, 0),
        summary(SEED.direct, "Ana", RoomKind::Direct, 0, 0),
    ]
}

fn seeded(rooms: Vec<RoomSummary>) -> FakeClient {
    rooms.into_iter().fold(
        FakeClient::new().with_account(USER, SECRET),
        |client, room| client.with_room(room, vec![]),
    )
}

/// The core under the contract, with the entry token it has not handed out yet.
struct Subject(FakeCore, Mutex<Option<Session<SignedOut>>>);

impl NavigationSubject for Subject {
    type Core = FakeCore;

    fn core(&self) -> &FakeCore {
        &self.0
    }

    fn block_on<T>(&self, future: BoxFuture<T>) -> T {
        block_on(future)
    }

    fn signed_in(&self) -> Session<SignedIn> {
        let entry = self
            .1
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .expect("the contract signs in once per core");
        signed_in(&self.0, entry, USER, SECRET)
    }

    fn seed(&self) -> NavSeed {
        SEED
    }
}

#[test]
fn the_fake_core_passes_the_navigation_contract() {
    let result = navigation_contract(|| {
        let (core, entry) = Core::new(FakePort::new(seeded(rooms())));
        Subject(core, Mutex::new(Some(entry)))
    });
    assert!(
        result.is_ok(),
        "{}",
        result.err().map(|f| f.to_string()).unwrap_or_default()
    );
}

fn loaded(client: &FakeClient) -> (FakeCore, Session<SignedIn>) {
    let (core, entry) = Core::new(FakePort::new(client.clone()));
    let session = signed_in(&core, entry, USER, SECRET);
    block_on(core.start_room_list(&session)).expect("the list opens");
    poll_until(&core, &session, |core| core.rooms().snapshot().loaded);
    (core, session)
}

fn poll_until(core: &FakeCore, session: &Session<SignedIn>, done: impl Fn(&FakeCore) -> bool) {
    for _ in 0..1000 {
        core.poll_room_list(session);
        if done(core) {
            return;
        }
        std::thread::yield_now();
    }
    panic!("the list never got there");
}

fn id(core: &FakeCore, text: &str) -> photon_api::RoomId {
    core.parse_room_id(text).expect("a room id")
}

#[test]
fn before_the_list_loads_the_rail_says_it_is_loading() {
    let (core, _) = Core::new(FakePort::new(seeded(rooms())));
    let nav = core.navigation().snapshot();
    assert_eq!(nav.empty, Some(MessageId::LoadingRooms));
    assert_eq!(nav.shown, RailEntry::Home);
}

#[test]
fn the_rail_titles_name_people_home_and_the_space() {
    let (core, _session) = loaded(&seeded(rooms()));
    let nav = core.navigation().snapshot();
    let titles: Vec<&str> = nav.rail.iter().map(|item| &*item.title).collect();
    assert_eq!(titles, ["People", "Home", "Work"]);
    assert_eq!(&*nav.title, "Home");
    core.show_rail_entry(RailEntry::Space(id(&core, SEED.space)));
    assert_eq!(&*core.navigation().snapshot().title, "Work");
}

#[test]
fn a_room_names_every_top_level_space_it_is_in() {
    let mut rooms = rooms();
    rooms.push(space("!club:example.org", "Club", &[SEED.design]));
    let (core, _session) = loaded(&seeded(rooms));
    let spaces = |room: &str| -> Vec<String> {
        let spaces = core.spaces_of(&id(&core, room));
        spaces.iter().map(|item| item.title.to_string()).collect()
    };
    assert_eq!(spaces(SEED.team), ["Work"]);
    assert_eq!(spaces(SEED.design), ["Work", "Club"], "one through a subspace");
    assert!(spaces(SEED.lone).is_empty());
    assert!(spaces("!unknown:example.org").is_empty());
}

#[test]
fn an_entry_with_no_rooms_says_why() {
    let only_spaced = vec![
        space(SEED.space, "Work", &[SEED.team]),
        summary(SEED.team, "Team", RoomKind::Room, 0, 0),
        space(SEED.subspace, "Empty", &[]),
    ];
    let (core, _session) = loaded(&seeded(only_spaced));
    assert_eq!(
        core.navigation().snapshot().empty,
        Some(MessageId::EveryRoomInASpace)
    );
    core.show_rail_entry(RailEntry::People);
    assert_eq!(
        core.navigation().snapshot().empty,
        Some(MessageId::NoDirectMessages)
    );
    core.show_rail_entry(RailEntry::Space(id(&core, SEED.subspace)));
    assert_eq!(
        core.navigation().snapshot().empty,
        Some(MessageId::NoRoomsInSpace)
    );

    let (core, _session) = loaded(&seeded(Vec::new()));
    assert_eq!(core.navigation().snapshot().empty, Some(MessageId::NoRooms));
}

#[test]
fn the_switcher_labels_rooms_as_the_list_does() {
    let (core, _session) = loaded(&seeded(rooms()));
    let labels: Vec<String> = core
        .switcher("")
        .rows
        .iter()
        .map(|row| row.label.to_string())
        .collect();
    assert_eq!(labels[0], "Team  (2 unread, mentioned)");
}

#[test]
fn the_rooms_opened_most_come_first_until_the_account_signs_out() {
    let names = ["!a:example.org", "!b:example.org", "!c:example.org", "!d:example.org"];
    let quiet = names.map(|id| summary(id, id, RoomKind::Room, 0, 0));
    let (core, session) = loaded(&seeded(quiet.to_vec()));
    let [a, b, c, d] = names;
    let listed = || -> Vec<String> {
        let rows = core.switcher("").rows;
        rows.iter().map(|row| row.room.to_string()).collect()
    };
    let before = listed();
    for room in [d, b, d, c, a] {
        block_on(core.open_room(&session, id(&core, room))).expect("it opens");
    }

    // The one looked at before, the one opened twice, the one opened once, and the open one.
    assert_eq!(listed(), [c, d, b, a]);

    let _ = block_on(photon_api::session::SessionApi::sign_out(&core, session));
    let session = support::fresh_signed_in(&core);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    assert_eq!(listed(), before);
}

#[test]
fn signing_out_shows_home_again() {
    let (core, session) = loaded(&seeded(rooms()));
    core.show_rail_entry(RailEntry::People);
    let _ = block_on(photon_api::session::SessionApi::sign_out(&core, session));
    let nav = core.navigation().snapshot();
    assert_eq!(nav.shown, RailEntry::Home);
    assert_eq!(nav.empty, Some(MessageId::LoadingRooms));
}
