//! A call notices who comes and goes even when reading who is in it takes long, as it does with
//! many people on a busy computer.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

#[path = "support/call_harness.rs"]
mod call_harness;

use call_harness::Call;
use call_harness::wait_for;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_platform::call_media::ParticipantId;

#[test]
fn somebody_who_joins_is_noticed_when_the_reading_outlasts_the_turns_of_the_call() {
    let harness = FakeCallHarness::new(Vec::new());
    let _call = Call::connected(&harness);
    // The call's loop takes a turn at least once a second.
    harness.set_participants_read_ms(3_000);

    let joins = ParticipantId {
        user_id: "@joins:example.test".to_owned(),
        device_id: "JOINS".to_owned(),
    };
    harness.set_participants(vec![joins.clone()]);

    assert!(
        wait_for(|| harness.subscribed().iter().any(|(who, _)| *who == joins)),
        "nobody noticed who joined"
    );
}
