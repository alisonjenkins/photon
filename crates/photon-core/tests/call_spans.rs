//! Constitution II for `CallApi`: each method runs in its own span, and nothing secret
//! reaches a span, an event or a `Debug` print.
//!
//! One test installs the global subscriber, so tracing's callsite cache cannot be filled by
//! a sibling test running with no subscriber.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_observability_test::LogCapture;
use photon_api::calls::CallApi;
use photon_api::ringing::CallKind;
use photon_api::{RoomId, UserId, Volume};
use photon_core::call::state::CallError;
use support::{SECRET, block_on, signed_in_call_core};

#[test]
fn every_method_runs_in_its_own_span_and_none_shows_the_session_secret() {
    let capture = LogCapture::new();
    capture.install_global();
    let (core, port, session) = signed_in_call_core();

    port.fail_next_call_join(CallError::JwtRefused {
        reason: "scripted".to_owned(),
    });
    let idle = block_on(core.join(&session, core.idle_call(), RoomId::new("!r:example.org"), CallKind::Video))
        .expect_err("the scripted join fails")
        .call;
    let joined = block_on(core.join(&session, idle, RoomId::new("!r:example.org"), CallKind::Video))
        .expect("the second join connects");
    core.set_microphone_muted(&joined, true);
    core.set_camera_on(&joined, true);
    core.set_participant_volume(&joined, &UserId::new("@bob:example.org"), Volume::new(40));
    let _idle = block_on(core.leave(joined));

    for name in [
        "call.join",
        "call.task",
        "call.leave",
        "call.set_microphone_muted",
        "call.set_camera_on",
        "call.set_participant_volume",
    ] {
        assert!(
            capture.find_span(name).is_some(),
            "no {name} span: {:?}",
            capture.spans()
        );
    }
    for event in capture.events() {
        assert!(!format!("{event:?}").contains(SECRET), "{event:?}");
    }
    for span in capture.spans() {
        assert!(!format!("{span:?}").contains(SECRET), "{span:?}");
    }
}
