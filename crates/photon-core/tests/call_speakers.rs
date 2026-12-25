//! Who is speaking reaches the front end: the media's active speakers land in the call's
//! [`Speaking`] report while connected, follow changes, and clear when the call ends.
#![cfg(feature = "fake")]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::unwrap_used
)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::Call;
mod support;
use support::{fake_client, fake_core};

use std::sync::Arc;
use std::time::Duration;

use photon_api::settings::{Edit, SettingsApi as _};
use photon_platform::other_apps::{OtherApps, OthersLevel};

use photon_platform::call_media::ParticipantId;
use photon_core::call::controls::CallControlRequest;
use photon_core::call::members::Speaking;
use photon_core::call::owner::fake::FakeCallHarness;

fn peer() -> ParticipantId {
    ParticipantId {
        user_id: "@peer:example.test".to_owned(),
        device_id: "PEERDEVICE".to_owned(),
    }
}

#[test]
fn speakers_reach_the_app_follow_changes_and_clear_on_leave() {
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::connected(&harness);
    assert_eq!(call.detail().speaking, Speaking::default());

    harness.set_speakers(vec![peer()]);
    assert!(
        call.run_until(|d| d.speaking.user_is_speaking("@peer:example.test")),
        "the peer never showed as speaking"
    );

    harness.set_speakers(vec![harness.own()]);
    assert!(
        call.run_until(|d| {
            d.speaking.user_is_speaking(&harness.own().user_id)
                && !d.speaking.user_is_speaking("@peer:example.test")
        }),
        "speaking did not move to this device: {:?}",
        call.detail().speaking
    );

    call.send(CallControlRequest::Leave);
    assert!(
        call.run_until(|d| d.speaking.participants().is_empty()),
        "speakers stayed after leaving: {:?}",
        call.detail().speaking
    );
}

struct Silent;

impl OtherApps for Silent {
    fn set(&self, _: OthersLevel) {}
}

#[test]
fn the_first_word_is_told_at_once_while_other_apps_turn_down_for_it() {
    let core = fake_core(&fake_client());
    core.use_other_apps(Arc::new(Silent));
    let harness = FakeCallHarness::new(vec![peer()]);
    let call = Call::of(Arc::clone(core.calls()), Arc::new(harness.clone()));
    let told = |speaks: bool| {
        harness.set_speakers(if speaks { vec![peer()] } else { Vec::new() });
        call.run_until_elapsed(|d| d.speaking.user_is_speaking("@peer:example.test") == speaks)
            .expect("who speaks is told")
    };
    assert!(told(true) > Duration::from_millis(400), "nothing hurries by itself");
    told(false);

    core.edit_setting("calls", "lower-others", Edit::Choose(1))
        .expect("the calls page takes the edit");
    // The look that runs was set off before the choice.
    told(true);
    assert!(told(false) <= Duration::from_millis(210));
    assert!(told(true) <= Duration::from_millis(210));
}
