//! The error line the call controls hand to the UI, and what they forward to the media tap and
//! the screen share. Only the platform fakes are used: no microphone, camera or screen is opened.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::unwrap_used
)]

use photon_core::call::controls::error_chain;

#[derive(Debug, thiserror::Error)]
#[error("outer failure")]
struct Outer(#[source] Middle);

#[derive(Debug, thiserror::Error)]
#[error("middle failure")]
struct Middle(#[source] Inner);

#[derive(Debug, thiserror::Error)]
#[error("inner failure")]
struct Inner;

#[test]
fn an_error_with_causes_is_one_line_with_each_cause_after_it() {
    let error = Outer(Middle(Inner));

    assert_eq!(
        error_chain(&error),
        "outer failure: middle failure: inner failure"
    );
}

#[test]
fn an_error_without_a_cause_is_its_own_message() {
    assert_eq!(error_chain(&Inner), "inner failure");
}
