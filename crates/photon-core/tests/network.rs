//! The network-settle rule over a run of frames: a burst of changes settles once.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::arithmetic_side_effects, clippy::indexing_slicing)]

use std::time::Duration;

use photon_core::network::{NetworkSettle, SETTLE, Settle};

/// One frame of the app's clock.
const TICK: Duration = Duration::from_millis(250);

#[test]
fn a_burst_of_changes_settles_once_after_the_last_one() {
    let mut settle = NetworkSettle::default();
    let mut now = Duration::ZERO;
    let mut last_change = now;

    for _ in 0..3 {
        settle.changed(now);
        last_change = now;
        assert_ne!(settle.poll(now), Settle::Settled, "not while it is moving");
        now += TICK;
    }

    let mut settled_at = Vec::new();
    for _ in 0..(SETTLE.as_millis() / TICK.as_millis()) * 4 + 8 {
        if settle.poll(now) == Settle::Settled {
            settled_at.push(now);
        }
        now += TICK;
    }

    assert_eq!(settled_at.len(), 1, "one reconnect for the whole burst");
    assert!(
        settled_at[0] >= last_change + SETTLE,
        "waited the settle time after the last change"
    );
    assert_eq!(settle.poll(now), Settle::Idle);
}
