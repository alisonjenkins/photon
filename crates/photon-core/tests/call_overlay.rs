//! The list of people in the call over other windows, while Photon's own is out of sight.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod support;

use std::sync::{Arc, Mutex};

use photon_api::settings::{Edit, SettingsApi as _};
use photon_api::timeline::TimelineApi as _;
use photon_core::FakeCore;
use photon_core::call::state::CallState;
use photon_core::call::status::CallDetail;
use photon_platform::call_media::ParticipantId;
use photon_platform::overlay::{Corner, Overlay, OverlayView};
use support::{fake_client, fake_core};

/// A desktop that remembers what it was told.
#[derive(Default)]
struct Desktop(Mutex<Vec<Option<OverlayView>>>);

impl Overlay for Desktop {
    fn show(&self, view: Option<OverlayView>) {
        self.0.lock().unwrap().push(view);
    }
}

impl Desktop {
    /// What it was told since the last look: how many people, or `None` to let go.
    fn told(&self) -> Vec<Option<(usize, Corner)>> {
        let told = std::mem::take(&mut *self.0.lock().unwrap());
        told.into_iter()
            .map(|view| view.map(|view| (view.people.len(), view.corner)))
            .collect()
    }
}

fn core_on(desktop: &Arc<Desktop>) -> FakeCore {
    let core = fake_core(&fake_client());
    core.use_overlay(Arc::<Desktop>::clone(desktop));
    core
}

fn choose(core: &FakeCore, row: &str, index: usize) {
    core.edit_setting("calls", row, Edit::Choose(index))
        .expect("the calls page takes the edit");
}

fn call(core: &FakeCore) {
    let mut detail = CallDetail::default();
    detail.call.room_id = Some("!room:example.org".to_owned());
    detail.call.state = CallState::Connected;
    detail.members.others = vec![ParticipantId {
        user_id: "@bob:example.org".to_owned(),
        device_id: "B1".to_owned(),
    }];
    core.calls().publish_detail(detail);
}

const TOP_LEFT: Corner = Corner::TopLeft;

#[test]
fn the_list_shows_while_another_window_has_the_keyboard() {
    let desktop = Arc::new(Desktop::default());
    let core = core_on(&desktop);
    choose(&core, "call-overlay", 2);
    core.focus_changed(false);
    assert_eq!(desktop.told(), [], "no call is up");

    call(&core);
    assert_eq!(desktop.told(), [Some((1, TOP_LEFT))]);
    core.focus_changed(true);
    assert_eq!(desktop.told(), [Some((0, TOP_LEFT))]);
    core.focus_changed(false);
    choose(&core, "call-overlay-corner", 3);
    assert_eq!(
        desktop.told(),
        [Some((1, TOP_LEFT)), Some((1, Corner::BottomRight))]
    );

    core.calls().publish_detail(CallDetail::default());
    assert_eq!(desktop.told(), [None]);
}

#[test]
fn it_is_off_until_asked_for() {
    let desktop = Arc::new(Desktop::default());
    let core = core_on(&desktop);
    core.focus_changed(false);
    call(&core);
    assert_eq!(desktop.told(), []);
    assert!(
        core.edit_setting("calls", "call-overlay", Edit::Choose(3))
            .is_err()
    );
}

#[test]
fn a_desktop_without_layers_offers_no_choice() {
    let core = fake_core(&fake_client());
    assert!(
        core.edit_setting("calls", "call-overlay", Edit::Choose(1))
            .is_err()
    );
}
