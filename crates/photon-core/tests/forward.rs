//! Forwarding a message of the open room to other rooms, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod support;

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::forward::ForwardApi;
use photon_api::forward::ForwardRoom;
use photon_api::forward::ForwardState;
use photon_api::forward::ForwardVm;
use photon_api::rooms::RoomsApi;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_api::timeline::TimelineApi;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::Membership;
use photon_client::RoomSummary;
use photon_client::TimelineItem;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use support::block_on;
use support::fake_client;
use support::message_from_other;
use support::signed_in_core;

const SECRET: &str = "!secret:example.org";
const OTHER: &str = "!other:example.org";
const PUBLIC: &str = "!public:example.org";
const INVITED: &str = "!invited:example.org";

fn room(id: &str, name: &str, encrypted: bool) -> RoomSummary {
    RoomSummary {
        encrypted,
        display_name: name.to_owned(),
        ..support::room_summary(id)
    }
}

/// `$lunch` from someone else, and `$gone`, which was deleted.
fn said() -> Vec<TimelineItem> {
    let mut gone = message_from_other("gone", "");
    if let ItemBody::Event(event) = &mut gone.body {
        event.content = ItemContent::Unsupported {
            event_type: "redacted".to_owned(),
        };
    }
    vec![message_from_other("lunch", "lunch?"), gone]
}

/// Signed in with the encrypted room open, which holds `$lunch` and a deleted `$gone`.
fn opened() -> (FakeCore, Session<SignedIn>, FakeClient) {
    let client = fake_client()
        .with_room(room(SECRET, "Secret", true), said())
        .with_room(room(OTHER, "Other", true), Vec::new())
        .with_room(room(PUBLIC, "Public", false), Vec::new())
        .with_room(
            RoomSummary {
                membership: Membership::Invited,
                ..room(INVITED, "Invited", true)
            },
            Vec::new(),
        );
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    block_on(core.open_room(&session, RoomId::new(SECRET))).expect("the room opens");
    core.show_room(Some(SECRET));
    core.pump();
    (core, session, client)
}

fn card(core: &FakeCore) -> ForwardVm {
    core.forwarding()
        .snapshot()
        .as_ref()
        .clone()
        .unwrap_or_else(|| panic!("the card is closed"))
}

fn offered(core: &FakeCore, room: &str) -> ForwardRoom {
    let card = card(core);
    let found = card.rooms.iter().find(|row| row.room.as_str() == room);
    found.cloned().unwrap_or_else(|| panic!("{room} is not offered"))
}

fn lunch() -> EventId {
    EventId::new("$lunch")
}

#[test]
fn the_card_offers_every_joined_room_and_says_which_would_lose_the_encryption() {
    let (core, ..) = opened();
    assert!(core.open_forward(&lunch()));
    assert_eq!(&*card(&core).preview, "lunch?");
    assert_eq!(card(&core).rooms.len(), 3, "an invite is offered");
    assert!(offered(&core, PUBLIC).loses_encryption);
    assert!(!offered(&core, OTHER).loses_encryption);
}

#[test]
fn typing_narrows_the_rooms() {
    let (core, ..) = opened();
    core.open_forward(&lunch());
    core.find_forward_rooms("pub");
    let names: Vec<_> = card(&core).rooms.iter().map(|row| row.name.to_string()).collect();
    assert_eq!(names, ["Public"]);
}

#[test]
fn a_message_goes_to_several_rooms_and_once_to_each() {
    let (core, session, client) = opened();
    core.open_forward(&lunch());
    for room in [OTHER, PUBLIC] {
        let room_id = RoomId::new(room);
        let sending = core.forward_to(&session, &room_id).expect("it is sent");
        assert_eq!(offered(&core, room).state, ForwardState::Sending);
        assert!(core.forward_to(&session, &room_id).is_none(), "sent twice");
        block_on(sending);
        assert_eq!(offered(&core, room).state, ForwardState::Sent);
        assert!(core.forward_to(&session, &room_id).is_none(), "sent again");
        let items = block_on(client.open_timeline(room)).expect("the room is there");
        let ItemBody::Event(event) = &items[0].body else {
            panic!("not an event");
        };
        assert_eq!(items.len(), 1);
        assert_eq!(event.content, ItemContent::Text { body: "lunch?".to_owned() });
        assert_eq!(event.in_reply_to, None);
    }
}

#[test]
fn a_send_that_fails_says_so_and_can_be_tried_again() {
    let (core, session, client) = opened();
    core.open_forward(&lunch());
    client.fail_next(Operation::Forward, "no");
    let other = RoomId::new(OTHER);
    block_on(core.forward_to(&session, &other).expect("it is sent"));
    assert_eq!(offered(&core, OTHER).state, ForwardState::Failed);
    block_on(core.forward_to(&session, &other).expect("it is sent again"));
    assert_eq!(offered(&core, OTHER).state, ForwardState::Sent);
}

#[test]
fn a_send_that_ends_after_the_card_closed_opens_nothing() {
    let (core, session, client) = opened();
    core.open_forward(&lunch());
    let sending = core.forward_to(&session, &RoomId::new(OTHER)).expect("it is sent");
    core.close_forward();
    block_on(sending);
    assert!(core.forwarding().snapshot().is_none());
    assert_eq!(block_on(client.open_timeline(OTHER)).expect("a room").len(), 1);
}

#[test]
fn a_deleted_or_unknown_message_is_not_forwarded() {
    let (core, ..) = opened();
    for event in ["$gone", "$nowhere"] {
        assert!(!core.open_forward(&EventId::new(event)), "{event}");
    }
    assert!(core.forwarding().snapshot().is_none());
}

#[test]
fn signing_out_closes_the_card() {
    let (core, session, _) = opened();
    core.open_forward(&lunch());
    drop(block_on(core.sign_out(session)));
    assert!(core.forwarding().snapshot().is_none());
}
