//! A call's last report wakes an idle UI, and the woken frame reads that report. A reactive
//! front end draws only when woken, so a leave that published without a wake, or woke before
//! the new state was readable, would leave the microphone shown live until some other event.
//! Its own test binary: the wake hook is process-wide.

use std::sync::{Arc, Mutex, PoisonError};

use photon_core::CallShared;
use photon_core::call::controls::ControlsStatus;
use photon_core::call::state::CallState;
use photon_core::call::status::{CallDetail, CallStatus};

fn connected() -> CallDetail {
    CallDetail {
        call: CallStatus {
            room_id: Some("!call:example.test".to_owned()),
            state: CallState::Connected,
            participants: 1,
        },
        controls: ControlsStatus {
            microphone_live: true,
            camera_live: true,
            ..ControlsStatus::default()
        },
        ..CallDetail::default()
    }
}

#[test]
fn leaving_wakes_the_ui_and_the_woken_frame_sees_the_microphone_off() {
    let shared = Arc::new(CallShared::new());
    shared.publish_detail(connected());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (hook_shared, hook_seen) = (Arc::clone(&shared), Arc::clone(&seen));
    elementium_platform::ui_wake::install(move || {
        let (_, detail) = hook_shared.detail();
        hook_seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((detail.call.state, detail.controls.microphone_live));
    });

    shared.publish_detail(CallDetail::default());
    elementium_platform::ui_wake::uninstall();

    let seen = seen.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert_eq!(
        seen.last(),
        Some(&(CallState::Idle, false)),
        "the leave must wake the UI after its state is readable; wakes saw {seen:?}"
    );
}
