//! Other apps are turned down while people in a call speak, once the user asked for it.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod support;

use std::sync::{Arc, Mutex};

use photon_api::settings::{Edit, SettingsApi as _};
use photon_core::FakeCore;
use photon_core::call::indicator::ShareIndicator;
use photon_core::call::members::{CallMembers, Speaking};
use photon_core::call::state::{CallError, CallState};
use photon_core::call::status::CallDetail;
use photon_platform::call_media::ParticipantId;
use photon_platform::other_apps::OthersLevel::{self, Full, LeftAlone, Lowered};
use photon_platform::other_apps::OtherApps;
use photon_platform::{AudioScope, ShareSource};
use support::{fake_client, fake_core};

/// Apps that remember what they were told.
#[derive(Default)]
struct Apps(Mutex<Vec<OthersLevel>>);

impl OtherApps for Apps {
    fn set(&self, level: OthersLevel) {
        self.0.lock().unwrap().push(level);
    }
}

impl Apps {
    /// What they were told since the last look.
    fn told(&self) -> Vec<OthersLevel> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

const ME: &str = "@me:example.org";
const BOB: &str = "@bob:example.org";

fn device(user: &str) -> ParticipantId {
    ParticipantId {
        user_id: user.to_owned(),
        device_id: "A".to_owned(),
    }
}

/// A core whose user chose the option at `index`.
fn core_with(apps: &Arc<Apps>, index: usize) -> FakeCore {
    let core = fake_core(&fake_client());
    core.use_other_apps(Arc::<Apps>::clone(apps));
    choose(&core, index).expect("the calls page takes the edit");
    core
}

fn choose(core: &FakeCore, index: usize) -> Result<(), photon_api::settings::SettingsEditError> {
    core.edit_setting("calls", "lower-others", Edit::Choose(index)).map(|_| ())
}

/// A call with Bob in which `speaking` talk.
fn call(speaking: &[&str]) -> CallDetail {
    let mut detail = CallDetail::default();
    detail.call.room_id = Some("!room:example.org".to_owned());
    detail.call.state = CallState::Connected;
    detail.members = CallMembers {
        own: Some(device(ME)),
        others: vec![device(BOB)],
    };
    detail.speaking = Speaking::new(speaking.iter().map(|user| device(user)).collect());
    detail
}

#[test]
fn other_apps_go_down_while_someone_speaks_and_are_let_go_after_the_call() {
    let apps = Arc::new(Apps::default());
    let core = core_with(&apps, 1);
    assert_eq!(apps.told(), [], "nothing is touched with no call");

    core.calls().publish_detail(call(&[]));
    core.calls().publish_detail(call(&[BOB]));
    core.calls().publish_detail(call(&[BOB, ME]));
    core.calls().publish_detail(call(&[]));
    core.calls().publish_detail(CallDetail::default());
    assert_eq!(apps.told(), [Full, Lowered(50), Full, LeftAlone]);
}

#[test]
fn the_users_own_voice_lowers_nothing() {
    let apps = Arc::new(Apps::default());
    let core = core_with(&apps, 1);
    core.calls().publish_detail(call(&[ME]));
    assert_eq!(apps.told(), [Full]);
}

#[test]
fn a_voice_the_user_does_not_hear_lowers_nothing() {
    let apps = Arc::new(Apps::default());
    let core = core_with(&apps, 1);
    let mut deafened = call(&[BOB]);
    deafened.controls.deafened = true;
    core.calls().publish_detail(deafened);
    let mut silenced = call(&[BOB]);
    silenced.remote.volumes = vec![(BOB.to_owned(), 0)];
    core.calls().publish_detail(silenced);
    assert_eq!(apps.told(), [Full]);
}

#[test]
fn a_share_with_sound_is_not_turned_down_for_those_who_watch() {
    let apps = Arc::new(Apps::default());
    let core = core_with(&apps, 1);
    let sharing = |audio| {
        let mut detail = call(&[BOB]);
        detail.controls.screen_live = true;
        let monitor = ShareSource::Monitor {
            id: "1".to_owned(),
            name: "DP-1".to_owned(),
        };
        detail.controls.screen_indicator = Some(ShareIndicator::for_share(monitor, audio));
        detail
    };
    core.calls().publish_detail(sharing(AudioScope::SystemMix));
    assert_eq!(apps.told(), [Full]);
    core.calls().publish_detail(sharing(AudioScope::NoAudio));
    assert_eq!(apps.told(), [Lowered(50)]);
}

#[test]
fn a_call_that_failed_lets_go() {
    let apps = Arc::new(Apps::default());
    let core = core_with(&apps, 1);
    core.calls().publish_detail(call(&[BOB]));
    let mut failed = call(&[BOB]);
    failed.call.state = CallState::Failed(CallError::ReconnectGaveUp { attempts: 5 });
    core.calls().publish_detail(failed);
    assert_eq!(apps.told(), [Lowered(50), LeftAlone]);
}

#[test]
fn it_is_off_until_chosen_and_the_choice_holds_in_the_call_that_runs() {
    let apps = Arc::new(Apps::default());
    let core = fake_core(&fake_client());
    core.use_other_apps(Arc::<Apps>::clone(&apps));
    core.calls().publish_detail(call(&[BOB]));
    assert_eq!(apps.told(), []);

    choose(&core, 2).unwrap();
    assert_eq!(apps.told(), [Lowered(20)]);
    choose(&core, 0).unwrap();
    assert_eq!(apps.told(), [LeftAlone]);
    assert!(choose(&core, 3).is_err());
}

#[test]
fn quitting_lets_the_apps_go() {
    let apps = Arc::new(Apps::default());
    let core = core_with(&apps, 1);
    assert_eq!(Arc::strong_count(&apps), 2);
    core.let_other_apps_be();
    assert_eq!(Arc::strong_count(&apps), 1, "dropping them gives them their volume back");
}

#[test]
fn a_platform_that_cannot_offers_no_choice() {
    assert!(choose(&fake_core(&fake_client()), 1).is_err());
}
