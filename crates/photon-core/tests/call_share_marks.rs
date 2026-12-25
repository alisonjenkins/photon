//! Drawing on a shared screen, in the running call over the fakes: what the user draws goes to
//! every device in the call, and what the others draw shows for a while.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::{Call, ROOM, wait_for};

use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::share_marks::ShownMark;
use photon_matrixrtc::share_mark::ShareMark;
use photon_matrixrtc::to_device::ReceivedToDevice;
use photon_platform::call_media::ParticipantId;

const PEER: &str = "@peer:example.test";

fn device(user: &str, device: &str) -> ParticipantId {
    ParticipantId {
        user_id: user.to_owned(),
        device_id: device.to_owned(),
    }
}

fn mark() -> ShareMark {
    ShareMark {
        user_id: PEER.to_owned(),
        device_id: "PEERDEVICE".to_owned(),
        line: vec![(1_000, 2_000), (5_000, 5_000)],
    }
}

#[test]
fn a_line_goes_to_every_device_in_the_call_and_shows_here_too() {
    let others = vec![device(PEER, "PEERDEVICE"), device("@late:example.test", "LATE")];
    let harness = FakeCallHarness::new(others);
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.members.others.len() == 2));

    call.send(CallControlRequest::MarkShare(mark()));
    let sent = || {
        let mut sent = harness.sent();
        sent.retain(|message| message.event_type == ShareMark::event_type());
        sent
    };
    assert!(wait_for(|| sent().len() == 2), "not every device was told");
    let sent = sent();
    assert!(sent.iter().all(|message| ShareMark::read(&message.content) == Some(mark())));
    assert!(sent.iter().any(|message| message.device_id == "PEERDEVICE"));
    assert!(sent.iter().any(|message| message.device_id == "LATE"));

    let own = harness.own().user_id;
    let here = ShownMark { by: own, mark: mark() };
    assert!(call.run_until(|d| d.share_marks == [here.clone()]));
}

#[test]
fn a_line_somebody_drew_shows_until_it_fades() {
    let harness = FakeCallHarness::new(vec![device(PEER, "PEERDEVICE")]);
    let call = Call::connected(&harness);
    let says = |from: &str| ReceivedToDevice {
        event_type: ShareMark::event_type(),
        user_id: from.to_owned(),
        device_id: "PEERDEVICE".to_owned(),
        content: mark().content(ROOM),
    };
    assert!(harness.deliver(says("@stranger:example.test")));
    assert!(harness.deliver(says(PEER)));
    let theirs = ShownMark { by: PEER.to_owned(), mark: mark() };
    assert!(
        call.run_until(|d| d.share_marks == [theirs.clone()]),
        "got {:?}",
        call.detail().share_marks
    );

    harness.advance_clock(photon_core::call::share_marks::SHOWN_FOR);
    assert!(call.run_until(|d| d.share_marks.is_empty()), "the line never faded");
}
