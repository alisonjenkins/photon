//! What is pinned in the room on screen, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::pins::PinnedVm;
use photon_api::pins::PinsApi;
use photon_api::pins::UNREADABLE_PIN;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_api::timeline::TrustIssue;
use photon_client::Decryption;
use photon_client::ItemBody;
use photon_client::RoomPowers;
use photon_client::RoomSummary;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use support::block_on;
use support::fake_client;
use support::message_from_other;
use support::room_summary;
use support::signed_in_core;

const GAMES: &str = "!games:example.org";
const PLANS: &str = "!plans:example.org";

fn signed_in() -> (FakeCore, Session<SignedIn>, FakeClient) {
    let games = RoomSummary {
        powers: RoomPowers {
            edit_room: true,
            ..RoomPowers::default()
        },
        ..room_summary(GAMES)
    };
    let client = fake_client()
        .with_room(
            games,
            vec![message_from_other("rules", "House rules\nBe kind")],
        )
        .with_room(room_summary(PLANS), Vec::new());
    let (core, session) = signed_in_core(&client);
    block_on(client.set_pinned(GAMES, "$rules", true)).expect("pinned");
    (core, session, client)
}

/// Run what following `room` starts; whether to follow on.
fn follow(core: &FakeCore, session: &Session<SignedIn>, room: &str) -> bool {
    let next = core.follow_pins(session, &RoomId::new(room));
    block_on(next.expect("the room is not followed yet"))
}

fn pinned(core: &FakeCore) -> PinnedVm {
    let vm = core.pinned().snapshot();
    vm.as_ref().clone().unwrap_or_else(|| panic!("not read"))
}

#[test]
fn the_newest_pin_comes_first_on_one_line_and_an_unreadable_one_says_so() {
    let (core, session, client) = signed_in();
    block_on(client.set_pinned(GAMES, "$gone", true)).expect("pinned");
    assert!(follow(&core, &session, GAMES));

    let vm = pinned(&core);
    assert!(vm.may_pin);
    let texts: Vec<&str> = vm.messages.iter().map(|pin| &*pin.text).collect();
    assert_eq!(texts, [UNREADABLE_PIN, "House rules..."]);
    let senders: Vec<bool> = vm.messages.iter().map(|pin| pin.sender.is_some()).collect();
    assert_eq!(senders, [false, true]);
    assert!(vm.is_pinned(&EventId::new("$rules")) && !vm.is_pinned(&EventId::new("$other")));
}

#[test]
fn a_change_to_the_pins_arrives_once_followed_on() {
    let (core, session, client) = signed_in();
    assert!(follow(&core, &session, GAMES));
    block_on(client.set_pinned(GAMES, "$rules", false)).expect("unpinned");
    let room = RoomId::new(GAMES);
    let next = core.follow_pins(&session, &room).expect("followed on");
    assert!(
        core.follow_pins(&session, &room).is_none(),
        "the room is followed twice"
    );
    assert!(block_on(next));
    assert!(pinned(&core).messages.is_empty());
}

#[test]
fn following_another_room_drops_the_answer_for_the_one_before() {
    let (core, session, _) = signed_in();
    let games = core
        .follow_pins(&session, &RoomId::new(GAMES))
        .expect("followed");
    assert!(follow(&core, &session, PLANS));
    assert!(!block_on(games), "the room before is followed on");
    assert_eq!(pinned(&core).room.as_str(), PLANS);
}

#[test]
fn pinning_needs_the_power_and_says_when_it_failed() {
    let (core, session, client) = signed_in();
    let event = EventId::new("$rules");
    assert!(
        core.set_pinned(&session, &event, true).is_none(),
        "pinned before the room was read"
    );
    assert!(follow(&core, &session, PLANS));
    assert!(core.set_pinned(&session, &event, true).is_none());

    assert!(follow(&core, &session, GAMES));
    client.fail_next(Operation::SetPinned, "no");
    let unpin = || {
        let changing = core.set_pinned(&session, &event, false);
        block_on(changing.expect("may pin"))
    };
    assert!(!unpin());
    assert!(unpin());
    assert!(follow(&core, &session, GAMES));
    assert!(pinned(&core).messages.is_empty());
}

#[test]
fn signing_out_forgets_the_pins() {
    let (core, session, _) = signed_in();
    assert!(follow(&core, &session, GAMES));
    let _ = block_on(core.sign_out(session));
    assert!(core.pinned().snapshot().is_none());
}

#[test]
fn a_pin_sent_in_the_clear_is_marked_as_the_chat_marks_it() {
    let mut clear = message_from_other("clear", "No secrets");
    if let ItemBody::Event(event) = &mut clear.body {
        event.decryption = Decryption::SentInClear;
    }
    let items = vec![message_from_other("rules", "House rules"), clear];
    let client = fake_client().with_room(room_summary(GAMES), items);
    let (core, session) = signed_in_core(&client);
    for event in ["$rules", "$clear"] {
        block_on(client.set_pinned(GAMES, event, true)).expect("pinned");
    }
    assert!(follow(&core, &session, GAMES));
    let marks: Vec<_> = pinned(&core).messages.iter().map(|pin| pin.trust).collect();
    assert_eq!(marks, [Some(TrustIssue::NotEncrypted), None]);
}
