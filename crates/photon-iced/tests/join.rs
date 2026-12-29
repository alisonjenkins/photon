//! Joining a room by its address or a link in the iced window (spec 021 T045), over the real
//! core and its in-memory back-end.
#![allow(clippy::panic)]

mod support;

use std::sync::Arc;

use photon_client::{FoundRoom, JoinRequests, RoomEntry};
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::join::JoinMsg;
use photon_iced::shell::{Message, Shell};
use photon_iced::timeline::TimelineMsg;
use support::{click, client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";
const ALIAS: &str = "#games:other.org";

fn signed_in() -> Shell<FakeCore> {
    beside(RoomEntry::Open, JoinRequests::Closed)
}

/// Signed in, with a room at [`ALIAS`] that lets people in like this.
fn beside(entry: RoomEntry, requests: JoinRequests) -> Shell<FakeCore> {
    let client = client()
        .with_room(room(GENERAL, "General"), Vec::new())
        .with_room_elsewhere(
            ALIAS,
            FoundRoom {
                room_id: "!games:other.org".to_owned(),
                name: Some("Games".to_owned()),
                topic: Some("Friday night".to_owned()),
                avatar: None,
                people: 12,
                space: false,
                entry,
                requests,
                joined: false,
            },
        );
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    shell
}

fn type_address(shell: &mut Shell<FakeCore>, address: &str) {
    send(shell, Message::Join(JoinMsg::Address(address.to_owned())));
}

#[test]
fn a_room_is_looked_up_joined_and_opened() {
    let mut shell = signed_in();
    support::add_room(&mut shell, "Join room");
    type_address(&mut shell, ALIAS);
    click(&mut shell, "Look up");
    assert!(shows(&shell, "Friday night") && shows(&shell, "Room, 12 people"));

    click(&mut shell, "Join");
    assert!(!shows(&shell, "Join a room"), "the card stayed open");
    assert!(shows(&shell, "Games"), "the room is not in the list");
    let open = shell.gui().open_room_id();
    assert_eq!(
        open.map(photon_api::RoomId::as_str),
        Some("!games:other.org")
    );
}

#[test]
fn a_link_to_a_room_elsewhere_opens_the_card_on_it() {
    let mut shell = signed_in();
    let link = Arc::from("https://matrix.to/#/%23games%3Aother.org");
    send(&mut shell, Message::Timeline(TimelineMsg::OpenLink(link)));
    assert!(shows(&shell, "Join a room") && shows(&shell, "Friday night"));
}

#[test]
fn a_wrong_address_is_explained_and_escape_closes_the_card() {
    let mut shell = signed_in();
    support::add_room(&mut shell, "Join room");
    type_address(&mut shell, "games");
    click(&mut shell, "Look up");
    assert!(shows(
        &shell,
        "That is not a room address. It looks like #name:example.org, or a link to a room."
    ));
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, "Join a room"));
    // The next card starts empty.
    support::add_room(&mut shell, "Join room");
    assert!(shows(&shell, "Join a room") && !shows(&shell, "games"));
}

#[test]
fn a_room_that_takes_requests_is_asked_from_the_card() {
    let mut shell = beside(RoomEntry::InviteOnly, JoinRequests::Open);
    support::add_room(&mut shell, "Join room");
    type_address(&mut shell, ALIAS);
    click(&mut shell, "Look up");
    assert!(!shows(&shell, "Join"), "it needs an invite");
    let reason = JoinMsg::Reason("I play chess".to_owned());
    send(&mut shell, Message::Join(reason));
    click(&mut shell, "Ask to join");
    assert!(shows(
        &shell,
        "You asked to join. If you are let in, an invite shows in your room list."
    ));
    click(&mut shell, "Take back the request");
    assert!(shows(&shell, "Ask to join"));
}
