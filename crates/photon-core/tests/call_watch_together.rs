//! Watching a video together in the running call over the fakes (spec 021 B23).
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::indexing_slicing)]

#[path = "support/call_harness.rs"]
mod call_harness;
use std::time::Duration;

use call_harness::{Call, ROOM, wait_for};

use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::watch_together::WatchRequest;
use photon_matrixrtc::to_device::ReceivedToDevice;
use photon_matrixrtc::watch_word::{Showing, WatchWord};
use photon_platform::call_media::ParticipantId;

const PEER: &str = "@peer:example.test";

fn peer() -> ParticipantId {
    ParticipantId {
        user_id: PEER.to_owned(),
        device_id: "PEERDEVICE".to_owned(),
    }
}

fn video() -> Showing {
    Showing {
        event_id: "$video".to_owned(),
        playing: false,
        at: Duration::ZERO,
    }
}

#[test]
fn a_video_shown_here_is_told_to_the_others_once() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.members.others == [peer()]));
    call.send(CallControlRequest::WatchTogether(WatchRequest::Show(video())));
    let words = || {
        let mut sent = harness.sent();
        sent.retain(|message| message.event_type == WatchWord::event_type());
        sent
    };
    assert!(wait_for(|| words().len() == 1), "the word did not go out");
    assert_eq!(words()[0].device_id, "PEERDEVICE");
    let word = WatchWord::read(&words()[0].content, ROOM).expect("it is well formed");
    assert_eq!(word.showing, Some(video()));
    assert!(call.run_until(|d| d.together.as_ref().is_some_and(|shown| shown.hosting)));
}

#[test]
fn a_video_somebody_shows_is_offered_until_they_stop() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.members.others == [peer()]));
    let says = |turn, showing| {
        assert!(harness.deliver(ReceivedToDevice {
            event_type: WatchWord::event_type(),
            user_id: PEER.to_owned(),
            device_id: peer().device_id,
            content: WatchWord {
                turn,
                showing,
                host: None,
            }
            .content(ROOM),
        }));
    };
    says(1, Some(video()));
    assert!(call.run_until(|d| d.together.is_some()));
    let shown = call.detail().together.expect("it is shown");
    assert_eq!(shown.host, PEER);
    assert!(!shown.joined);
    call.send(CallControlRequest::WatchTogether(WatchRequest::Join));
    assert!(call.run_until(|d| d.together.as_ref().is_some_and(|shown| shown.joined)));
    says(2, None);
    assert!(call.run_until(|d| d.together.is_none()));
}
