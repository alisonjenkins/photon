//! A call that cannot start reports `Failed` and stays that way until the user leaves; only then
//! does it return to `Idle`, keeping the room it was for.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use photon_core::CallShared;
use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::fail_until_left;
use photon_core::call::state::{CallError, CallState};

const ROOM: &str = "!room:example.org";

fn failed_to_reach_sfu() -> CallError {
    CallError::SfuUnreachable {
        reason: "no route to the test SFU".to_owned(),
    }
}

fn settle_until(runtime: &tokio::runtime::Runtime, done: impl Fn() -> bool) -> bool {
    runtime.block_on(async {
        for _ in 0..2000 {
            if done() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        false
    })
}

fn settle_for(runtime: &tokio::runtime::Runtime, wait: Duration) {
    runtime.block_on(async { tokio::time::sleep(wait).await });
}

#[test]
fn a_failed_call_stays_failed_until_the_user_leaves_then_goes_idle() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .expect("a runtime");
    let shared = Arc::new(CallShared::new());
    let (requests, receiver) = futures_channel::mpsc::unbounded();
    runtime.spawn(fail_until_left(
        ROOM.to_owned(),
        failed_to_reach_sfu(),
        receiver,
        Arc::clone(&shared),
    ));

    let failed =
        |state: &CallState| matches!(state, CallState::Failed(CallError::SfuUnreachable { .. }));
    assert!(
        settle_until(&runtime, || failed(&shared.detail().1.call.state)),
        "the failure was not reported: {:?}",
        shared.detail().1.call
    );

    requests
        .unbounded_send(CallControlRequest::SetMuted(true))
        .expect("the task listens");
    settle_for(&runtime, Duration::from_millis(50));
    let still = shared.detail().1.call;
    assert!(
        failed(&still.state),
        "a control other than leave ended the failure: {still:?}"
    );

    requests
        .unbounded_send(CallControlRequest::Leave)
        .expect("the task listens");
    assert!(
        settle_until(&runtime, || shared.detail().1.call.state == CallState::Idle),
        "leaving did not return to idle: {:?}",
        shared.detail().1.call
    );
    assert_eq!(shared.detail().1.call.room_id.as_deref(), Some(ROOM));
}
