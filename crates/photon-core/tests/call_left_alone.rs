//! A direct call ends by itself once the other person left it, if the user wants that.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;
use std::time::Duration;

use futures_channel::mpsc::UnboundedReceiver;
use futures_util::StreamExt as _;
use photon_api::settings::Edit;
use photon_api::settings::SettingsApi as _;
use photon_core::FakeCore;
use photon_core::call::controls::CallControlRequest;
use photon_core::call::members::CallMembers;
use photon_core::call::owner::CallBuilder;
use photon_core::call::state::CallState;
use photon_core::call::status::CallDetail;
use photon_core::CallShared;
use photon_platform::BoxFuture;
use photon_platform::call_media::ParticipantId;
use support::{fake_client, fake_core};

/// A call that is up until it is asked to end.
struct UntilLeft;

impl CallBuilder for UntilLeft {
    fn run(
        &self,
        _room_id: String,
        mut requests: UnboundedReceiver<CallControlRequest>,
        status: Arc<CallShared>,
    ) -> BoxFuture<'static, ()> {
        Box::pin(async move {
            status.publish_detail(held(&[]));
            while let Some(request) = requests.next().await {
                if matches!(request, CallControlRequest::Leave) {
                    return;
                }
            }
        })
    }
}

fn held(others: &[&str]) -> CallDetail {
    let id = |user: &str| ParticipantId {
        user_id: user.to_owned(),
        device_id: "D".to_owned(),
    };
    let mut detail = CallDetail {
        members: CallMembers {
            own: Some(id("@me:x")),
            others: others.iter().map(|user| id(user)).collect(),
        },
        ..CallDetail::default()
    };
    detail.call.state = CallState::Connected;
    detail
}

/// Runs a call that bob joins and leaves, then lets `after` seconds pass. Returns whether the
/// call is still up.
async fn bob_leaves(core: &FakeCore, direct: bool, back: bool, after: u64) -> bool {
    core.calls().wire(
        Arc::new(UntilLeft),
        Arc::new(|task| {
            tokio::spawn(task);
        }),
    );
    core.calls().starts_in(direct);
    Arc::clone(core.calls())
        .join("!room:x".to_owned())
        .await
        .expect("the call connects");
    core.calls().publish_detail(held(&["@bob:x"]));
    core.calls().publish_detail(held(&[]));
    tokio::time::sleep(Duration::from_secs(5)).await;
    if back {
        core.calls().publish_detail(held(&["@bob:x"]));
    }
    tokio::time::sleep(Duration::from_secs(after)).await;
    !core.calls().can_start()
}

fn core(ends: bool) -> FakeCore {
    let core = fake_core(&fake_client());
    core.edit_setting("calls", "end-direct", Edit::Toggle(ends))
        .expect("the calls page takes the edit");
    core
}

#[tokio::test(start_paused = true)]
async fn a_direct_call_ends_once_the_other_person_stayed_away() {
    assert!(bob_leaves(&core(true), true, false, 5).await, "too soon");
    assert!(!bob_leaves(&core(true), true, false, 15).await);
}

#[tokio::test(start_paused = true)]
async fn one_who_comes_back_in_time_finds_the_call() {
    assert!(bob_leaves(&core(true), true, true, 60).await);
}

#[tokio::test(start_paused = true)]
async fn a_rooms_call_goes_on_and_so_does_one_with_the_switch_off() {
    assert!(bob_leaves(&core(true), false, false, 60).await);
    assert!(bob_leaves(&core(false), true, false, 60).await);
}
