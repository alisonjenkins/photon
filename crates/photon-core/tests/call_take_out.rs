//! Taking somebody out of the running call over the fakes, and being told to leave (spec 021 B9).
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::indexing_slicing)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::{Call, ROOM, wait_for};

use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_matrixrtc::peer_word::PeerWord;
use photon_matrixrtc::to_device::ReceivedToDevice;
use photon_platform::call_media::ParticipantId;

const PEER: &str = "@peer:example.test";

fn peer() -> ParticipantId {
    ParticipantId {
        user_id: PEER.to_owned(),
        device_id: "PEERDEVICE".to_owned(),
    }
}

#[test]
fn the_person_taken_out_gets_the_word() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.members.others == [peer()]));
    call.send(CallControlRequest::TakeOut {
        user_id: PEER.to_owned(),
    });
    let words = || {
        let mut sent = harness.sent();
        sent.retain(|message| message.event_type == PeerWord::TakesOut.event_type());
        sent
    };
    assert!(wait_for(|| words().len() == 1), "the word did not go out");
    assert_eq!(words()[0].device_id, "PEERDEVICE");
}

#[test]
fn the_call_says_who_told_it_to_leave_and_stays_until_that_is_judged() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.members.others == [peer()] && d.controls.microphone_live));
    assert!(harness.deliver(ReceivedToDevice {
        event_type: PeerWord::TakesOut.event_type(),
        user_id: PEER.to_owned(),
        device_id: peer().device_id,
        content: PeerWord::TakesOut.content(ROOM, true),
    }));
    assert!(call.run_until(|d| d.told_to_leave.as_deref() == Some(PEER)));
    assert!(call.detail().controls.microphone_live);
}
