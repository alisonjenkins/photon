//! Messages that will not decrypt: what the timeline says of them, and asking again for a key.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::collections::HashSet;

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::rooms::RoomsApi;
use photon_api::timeline::TimelineApi;
use photon_api::unreadable::KeyAnswer;
use photon_api::unreadable::Unlock;
use photon_api::unreadable::UnreadableApi;
use photon_client::UtdReason;
use photon_client::fake::Operation;
use photon_core::unreadable::unlock;
use photon_core::unreadable::words;
use support::block_on;
use support::fake_client;
use support::signed_in_core;

const ROOM: &str = "!room:example.org";

const EVERY: [UtdReason; 10] = [
    UtdReason::MissingKey,
    UtdReason::SentBeforeJoined,
    UtdReason::VerificationViolation,
    UtdReason::UnsignedDevice,
    UtdReason::UnknownDevice,
    UtdReason::HistoricalNoBackup,
    UtdReason::WithheldUnverifiedDevice,
    UtdReason::WithheldBySender,
    UtdReason::HistoricalUnverifiedDevice,
    UtdReason::Malformed,
];

#[test]
fn each_reason_has_its_own_words() {
    let said: HashSet<_> = EVERY.into_iter().map(words).collect();
    assert_eq!(said.len(), EVERY.len());
}

#[test]
fn a_button_shows_only_where_it_can_help() {
    assert_eq!(unlock(UtdReason::MissingKey), Some(Unlock::AskForKey));
    for verify in [
        UtdReason::HistoricalUnverifiedDevice,
        UtdReason::WithheldUnverifiedDevice,
    ] {
        assert_eq!(unlock(verify), Some(Unlock::OpenEncryption));
    }
    let helped = EVERY.into_iter().filter(|reason| unlock(*reason).is_some());
    assert_eq!(helped.count(), 3);
}

#[test]
fn asking_again_says_who_had_the_key() {
    let client = fake_client().with_room(support::room_summary(ROOM), Vec::new());
    let (core, session) = signed_in_core(&client);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    let event = EventId::new("$locked");
    assert!(
        core.ask_for_key(&session, &event).is_none(),
        "no room is open"
    );
    block_on(core.open_room(&session, RoomId::new(ROOM))).expect("the room opens");
    core.show_room(Some(ROOM));
    core.pump();
    let ask = || block_on(core.ask_for_key(&session, &event).expect("a room is open"));
    assert_eq!(ask(), KeyAnswer::Asked);
    client.fail_next(Operation::AskForKey, "down");
    assert_eq!(ask(), KeyAnswer::Failed);
    let _ = client.clone().with_keys_in_backup();
    assert_eq!(ask(), KeyAnswer::Found);
}
