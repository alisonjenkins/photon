//! Toggling a reaction through the core's `TimelineApi`: what reaches the client port, and
//! how a failure comes back.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use elementium_client::fake::Operation;
use photon_api::EventId;
use photon_api::session::{Session, SignedIn};
use photon_api::timeline::{TimelineApi, TimelineError};
use photon_core::FakeCore;
use photon_core::client_port::RoomsPort;
use support::{
    block_on, fake_client, fake_core, fresh_signed_in, message_from_other, room_summary,
};

const ROOM: &str = "!room:example.org";

fn open_room() -> (
    FakeCore,
    elementium_client::fake::FakeClient,
    Session<SignedIn>,
) {
    let client = fake_client();
    let _ = client
        .clone()
        .with_room(room_summary(ROOM), vec![message_from_other("1", "hello")]);
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    block_on(core.port().open_room(ROOM.to_owned())).expect("the room opens");
    core.show_room(Some(ROOM));
    core.pump();
    (core, client, session)
}

fn chips(core: &FakeCore) -> Vec<(String, bool)> {
    let vm = core.timeline().snapshot();
    vm.rows
        .first()
        .expect("one row")
        .reactions
        .iter()
        .map(|chip| (chip.key.to_string(), chip.mine))
        .collect()
}

#[test]
fn a_toggled_reaction_reaches_the_port_with_the_event_and_key_and_toggles_back() {
    let (core, _, session) = open_room();
    let event = core.parse_event_id("$1").expect("an event id");

    block_on(core.react(&session, &event, "🎉")).expect("the reaction is sent");
    core.pump();
    assert_eq!(chips(&core), [("🎉".to_owned(), true)]);

    block_on(core.react(&session, &event, "🎉")).expect("the reaction is taken back");
    core.pump();
    assert_eq!(chips(&core), []);
}

#[test]
fn a_reaction_with_no_room_open_is_refused() {
    let client = fake_client();
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);

    let result = block_on(core.react(&session, &EventId::new("$1"), "🎉"));

    assert_eq!(result, Err(TimelineError::NoRoomOpen));
}

#[test]
fn a_failed_reaction_says_which_operation_failed() {
    let (core, client, session) = open_room();
    client.fail_next(Operation::React, "boom");

    let result = block_on(core.react(&session, &EventId::new("$1"), "🎉"));

    assert_eq!(
        result,
        Err(TimelineError::Failed {
            operation: "Reacting to the message"
        })
    );
}
