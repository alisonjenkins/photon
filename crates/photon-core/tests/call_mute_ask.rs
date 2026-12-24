//! Asking somebody to mute in the running call over the fakes, and being asked (spec 021 B9).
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

fn asks() -> ReceivedToDevice {
    ReceivedToDevice {
        event_type: PeerWord::AsksToMute.event_type(),
        user_id: PEER.to_owned(),
        device_id: peer().device_id,
        content: PeerWord::AsksToMute.content(ROOM, true),
    }
}

#[test]
fn the_person_asked_gets_the_word_each_time() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.members.others == [peer()]));
    let asked = || {
        let mut sent = harness.sent();
        sent.retain(|message| message.event_type == PeerWord::AsksToMute.event_type());
        sent
    };
    for times in 1..=2 {
        call.send(CallControlRequest::AskToMute {
            user_id: PEER.to_owned(),
        });
        assert!(wait_for(|| asked().len() == times), "ask {times} did not go out");
    }
    assert_eq!(asked()[0].device_id, "PEERDEVICE");
}

#[test]
fn an_ask_shows_until_it_is_dismissed_or_followed_and_mutes_nobody() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.members.others == [peer()] && d.controls.microphone_live));
    assert!(harness.deliver(asks()));
    assert!(call.run_until(|d| d.mute_asks == [PEER]));
    assert!(call.detail().controls.microphone_live, "muted from afar");

    call.send(CallControlRequest::SetMuted(true));
    assert!(call.run_until(|d| !d.controls.microphone_live && d.mute_asks.is_empty()));
    call.send(CallControlRequest::SetMuted(false));
    assert!(call.run_until(|d| d.controls.microphone_live));
    assert!(harness.deliver(asks()));
    assert!(call.run_until(|d| d.mute_asks == [PEER]));

    call.send(CallControlRequest::DismissMuteAsks);
    assert!(call.run_until(|d| d.mute_asks.is_empty()));
    assert!(call.detail().controls.microphone_live);
}
