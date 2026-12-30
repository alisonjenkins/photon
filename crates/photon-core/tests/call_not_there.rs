//! Somebody whose membership stands though they are not in the call: the call this device is in
//! notices, and the room list does not name them.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;
#[path = "support/call_harness.rs"]
mod call_harness;

use call_harness::{Call, ROOM, run_for};
use photon_api::rooms::RoomsApi;
use photon_client::fake::FakeClient;
use photon_client::{CallMember, RoomSummary};
use photon_core::Core;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::state::CallState;
use photon_core::call::status::{CallDetail, CallStatus};
use photon_platform::call_media::{MissingSfu, MissingSfuReason, ParticipantId};
use std::time::Duration;
use support::{SECRET, USER, block_on, fake_client, room_summary, signed_in};

const BOB: &str = "@bob:example.org";
const CAROL: &str = "@carol:example.org";

fn device(user: &str, device: &str) -> ParticipantId {
    ParticipantId {
        user_id: user.to_owned(),
        device_id: device.to_owned(),
    }
}

#[test]
fn a_call_tells_who_has_a_membership_but_is_not_in_it() {
    let (bob, carol) = (device(BOB, "B"), device(CAROL, "C"));
    let harness = FakeCallHarness::new(vec![bob.clone(), carol.clone()]);
    harness.set_off_sfu(vec![carol]);
    let call = Call::connected(&harness);
    run_for(Duration::from_secs(3));
    assert!(call.detail().not_there.is_empty(), "Carol may still come");
    assert!(call.run_until(|detail| detail.not_there == [CAROL]));
    harness.set_off_sfu(Vec::new());
    assert!(call.run_until(|detail| detail.not_there.is_empty()), "Carol came");
    harness.set_off_sfu(vec![bob]);
    assert!(call.run_until(|detail| detail.not_there.is_empty()));
    run_for(Duration::from_secs(5));
    assert!(call.run_until(|detail| detail.not_there == [BOB]), "Bob went away");
}

#[test]
fn somebody_there_on_another_device_is_there() {
    let (old, new) = (device(BOB, "OLD"), device(BOB, "NEW"));
    let harness = FakeCallHarness::new(vec![old.clone(), new]);
    harness.set_off_sfu(vec![old]);
    let call = Call::connected(&harness);
    run_for(Duration::from_secs(20));
    assert!(call.detail().not_there.is_empty());
}

#[test]
fn nobody_is_given_up_while_a_media_server_cannot_be_reached() {
    let carol = device(CAROL, "C");
    let harness = FakeCallHarness::new(vec![carol.clone()]);
    harness.set_off_sfu(vec![carol.clone()]);
    harness.set_missing_sfus(vec![MissingSfu {
        server_name: "away.test".to_owned(),
        reason: MissingSfuReason::Unreachable,
        participants: vec![carol],
    }]);
    let call = Call::connected(&harness);
    run_for(Duration::from_secs(20));
    assert!(call.detail().not_there.is_empty());
}

#[test]
fn the_room_list_leaves_them_out_while_this_device_is_in_the_call() {
    let member = |user: &str| CallMember {
        user_id: user.to_owned(),
        display_name: None,
        avatar: None,
    };
    let room = RoomSummary {
        call: vec![member(BOB), member(USER)],
        ..room_summary(ROOM)
    };
    let client: FakeClient = fake_client().with_room(room, Vec::new());
    let (core, entry) = Core::new(photon_core::FakePort::new(client));
    let session = signed_in(&core, entry, USER, SECRET);
    block_on(core.start_room_list(&session)).expect("the room list opens");
    let listed = || {
        core.poll_room_list(&session);
        let rows = core.room_list().snapshot();
        let row = rows.iter().find(|row| row.id.as_str() == ROOM).expect("listed");
        row.call.iter().map(|person| person.user.to_string()).collect::<Vec<_>>()
    };
    let in_state = |state| CallDetail {
        call: CallStatus {
            room_id: Some(ROOM.to_owned()),
            state,
            participants: 0,
        },
        not_there: vec![BOB.to_owned()],
        ..CallDetail::default()
    };
    assert_eq!(listed(), [BOB, USER]);
    core.calls().publish_detail(in_state(CallState::Connected));
    assert_eq!(listed(), [USER]);
    core.calls().publish_detail(in_state(CallState::Idle));
    assert_eq!(listed(), [BOB, USER], "nothing is known of them any more");
}
