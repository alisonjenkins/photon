//! The connected call publishes only when something changed: a quiet call keeps its revision,
//! and a peer who rejoins is subscribed again.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::{Call, run_for};

use std::time::Duration;

use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::state::CallState;

#[test]
fn a_quiet_connected_call_does_not_republish() {
    let harness = FakeCallHarness::with_default_peer();
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.call.participants == 1));
    run_for(Duration::from_secs(30));
    let (revision, _) = call.shared.detail();
    run_for(Duration::from_mins(1));
    let (later, _) = call.shared.detail();
    assert_eq!(
        later,
        revision,
        "nothing changed, yet the call published {} times",
        later.wrapping_sub(revision)
    );
    assert_eq!(call.detail().call.state, CallState::Connected);
}

#[test]
fn a_peer_who_rejoins_is_subscribed_again() {
    let harness = FakeCallHarness::with_default_peer();
    let call = Call::connected(&harness);
    assert!(call.run_until(|d| d.call.participants == 1));
    let subscribed = harness.subscribed();
    let before = subscribed.len();
    let (peer, _) = subscribed.first().cloned().expect("a peer is subscribed");
    harness.rejoin(&peer);
    assert!(
        call.run_until(|_| harness.subscribed().len() > before),
        "the rejoined peer was not subscribed again"
    );
}
