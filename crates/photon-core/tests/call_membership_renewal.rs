//! A call longer than its membership's lifetime renews the membership before it lapses, or the
//! others count this device gone after four hours. Driven by the call's own clock.
#![cfg(feature = "fake")]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::unwrap_used
)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::{Call, run_for};

use std::time::Duration;

use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::state::CallState;

/// What the fake call's membership is sent with: four hours.
const LIFETIME: Duration = Duration::from_hours(4);

#[test]
fn a_long_call_renews_its_membership_before_each_lapse() {
    let harness = FakeCallHarness::new(Vec::new());
    let call = Call::connected(&harness);

    // Four hours less twenty minutes.
    harness.advance_clock(Duration::from_mins(220));
    run_for(Duration::from_millis(1500));
    assert_eq!(harness.renewals(), 0, "renewed long before the lapse");

    harness.advance_clock(Duration::from_mins(19));
    assert!(
        call.run_until(|_| harness.renewals() == 1),
        "the membership was not renewed a minute before it lapses"
    );
    run_for(Duration::from_millis(1500));
    assert_eq!(harness.renewals(), 1, "renewed again with no new deadline");

    harness.advance_clock(LIFETIME);
    assert!(
        call.run_until(|_| harness.renewals() == 2),
        "the renewed membership was not renewed before its own lapse"
    );
    assert_eq!(call.detail().call.state, CallState::Connected);
}

#[test]
fn a_call_that_hears_something_all_the_time_still_renews_its_membership() {
    let harness = FakeCallHarness::new(Vec::new());
    let call = Call::connected(&harness);

    harness.advance_clock(LIFETIME);
    assert!(
        call.run_until(|_| {
            harness.say_words(b"nothing that Photon knows");
            harness.renewals() == 1
        }),
        "what others said put the renewal off"
    );
}
