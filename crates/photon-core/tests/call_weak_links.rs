//! A poor or lost connection reaches the person's row while connected, clears once it is fine
//! again, and does not outlive the call.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::Call;

use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_platform::call_media::{LinkQuality, ParticipantId};

const PEER: &str = "@peer:example.test";

fn peer() -> ParticipantId {
    ParticipantId {
        user_id: PEER.to_owned(),
        device_id: "PEERDEVICE".to_owned(),
    }
}

#[test]
fn a_weak_connection_shows_follows_changes_and_clears_on_leave() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);
    assert_eq!(call.detail().weak_links.of_user(PEER), LinkQuality::Fine);

    for quality in [LinkQuality::Poor, LinkQuality::Lost, LinkQuality::Fine] {
        harness.set_weak_links(vec![(peer(), quality)]);
        assert!(
            call.run_until(|detail| detail.weak_links.of_user(PEER) == quality),
            "the peer never showed as {quality:?}"
        );
    }

    let own = harness.own();
    harness.set_weak_links(vec![(own.clone(), LinkQuality::Poor)]);
    assert!(
        call.run_until(|detail| detail.weak_links.of_user(&own.user_id) == LinkQuality::Poor),
        "this device's own weak connection never showed"
    );

    call.send(CallControlRequest::Leave);
    assert!(
        call.run_until(|detail| detail.weak_links.of_user(&own.user_id) == LinkQuality::Fine),
        "a weak connection outlived the call"
    );
}
