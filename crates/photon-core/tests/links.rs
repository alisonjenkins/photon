//! Where `LinksApi::classify_link` sends a link, by what the room list says about the room it
//! names: into Photon for a joined room, out to the browser for anything else.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_client::fake::FakeClient;
use photon_client::{
    Membership as PortMembership, RoomKind as PortKind, RoomPowers, RoomSummary, UnreadCounts,
};
use photon_api::links::{LinkGo, LinksApi};
use photon_api::rooms::RoomsApi;
use photon_api::session::{Session, SignedIn};
use photon_api::timeline::TimelineApi;
use photon_core::client_port::RoomsPort;
use photon_core::FakeCore;
use support::{block_on, fake_client, message_from_other, signed_in_core};

const JOINED: &str = "!joined:example.org";
const INVITE: &str = "!invite:example.org";

fn summary(id: &str, membership: PortMembership) -> RoomSummary {
    RoomSummary {
        call: Vec::new(),
        avatar: None,
        room_id: id.to_owned(),
        display_name: id.to_owned(),
        encrypted: true,
        call_intent: photon_client::CallIntent::Unspecified,
        unread: UnreadCounts::default(),
        membership,
        kind: PortKind::Room,
        powers: RoomPowers::default(),
        marks: photon_client::RoomMarks::default(),
        topic: None,
        versions: photon_client::RoomVersions::default(),
        public: false,
    }
}

fn seeded() -> FakeClient {
    fake_client()
        .with_room(summary(JOINED, PortMembership::Joined), vec![])
        .with_room(summary(INVITE, PortMembership::Invited), vec![])
}

fn listed() -> (FakeCore, Session<SignedIn>) {
    let (core, session) = signed_in_core(&seeded());
    block_on(core.start_room_list(&session)).expect("the list opens");
    for _ in 0..1000 {
        core.poll_room_list(&session);
        if core.rooms().snapshot().loaded {
            return (core, session);
        }
        std::thread::yield_now();
    }
    panic!("the list never loaded");
}

#[test]
fn a_link_to_a_joined_room_opens_it_in_photon() {
    let (core, _session) = listed();

    let go = core.classify_link("https://matrix.to/#/!joined:example.org/$ev1");

    let Some(LinkGo::Room { room, event }) = go else {
        panic!("a joined room's link stays in Photon");
    };
    assert_eq!(room.as_str(), JOINED);
    assert_eq!(event.as_ref().map(photon_api::EventId::as_str), Some("$ev1"));
}

#[test]
fn a_link_to_a_room_not_joined_is_looked_up() {
    let (core, _session) = listed();

    for href in [
        "https://matrix.to/#/!invite:example.org",
        "https://matrix.to/#/!unknown:example.org",
        "https://matrix.to/#/%23alias%3Aexample.org",
    ] {
        let Some(LinkGo::Join(out)) = core.classify_link(href) else {
            panic!("{href} should be looked up");
        };
        assert_eq!(&*out, href);
    }
}

#[test]
fn an_unsafe_link_is_not_opened() {
    let (core, _session) = listed();

    assert!(core.classify_link("javascript:alert(1)").is_none());
}

#[test]
fn a_link_to_a_person_shows_who_they_are() {
    let (core, _session) = listed();

    for href in [
        "https://matrix.to/#/@ann:example.org",
        "https://matrix.to/#/%40ann%3Aexample.org",
        "matrix:u/ann:example.org?action=chat",
    ] {
        let Some(LinkGo::Person(user)) = core.classify_link(href) else {
            panic!("{href} should show a person");
        };
        assert_eq!(user.as_str(), "@ann:example.org");
    }
    let nobody = core.classify_link("matrix:u/");
    assert!(matches!(nobody, Some(LinkGo::Outside(_))));
}

/// What the links in the open room's messages read as, once each part of the core has polled.
fn link_names(core: &FakeCore) -> Vec<Option<String>> {
    core.pump();
    let rows = core.timeline().snapshot().rows.clone();
    rows.iter()
        .flat_map(|row| row.links.iter())
        .map(|link| link.name.as_ref().map(ToString::to_string))
        .collect()
}

#[test]
fn a_link_in_a_message_reads_as_the_room_it_opens() {
    let said = [
        "https://matrix.to/#/!joined:example.org",
        "https://matrix.to/#/!invite:example.org",
        "https://example.org/",
    ]
    .map(|link| message_from_other(link, link));
    let client = fake_client()
        .with_room(summary(JOINED, PortMembership::Joined), said.to_vec())
        .with_room(summary(INVITE, PortMembership::Invited), vec![]);
    let (core, session) = signed_in_core(&client);
    block_on(core.port().open_room(JOINED.to_owned())).expect("the room opens");
    core.show_room(Some(JOINED));
    assert_eq!(link_names(&core), [None, None, None], "named before the list is there");

    block_on(core.start_room_list(&session)).expect("the list opens");
    for _ in 0..1000 {
        core.poll_room_list(&session);
        if core.rooms().snapshot().loaded {
            break;
        }
        std::thread::yield_now();
    }
    let joined = Some("#!joined:example.org".to_owned());
    assert_eq!(link_names(&core), [joined, None, None]);
}

#[test]
fn a_copied_call_link_leads_to_the_call() {
    let (core, _session) = listed();
    let room = photon_api::RoomId::new(JOINED);
    let link = block_on(core.copy_call_link(&room)).expect("the link is made");
    assert_eq!(core.classify_link(&link), Some(LinkGo::Call(room)));
}
