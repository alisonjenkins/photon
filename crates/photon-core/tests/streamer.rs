//! Streamer mode's settings: what they hide, over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::sessions::SessionsApi;
use photon_api::settings::{Control, Edit, SettingsApi};
use photon_api::streamer::{HIDDEN, StreamerApi};
use photon_client::{AccountDevice, DeviceTrust};
use photon_core::FakeCore;
use support::{USER, block_on, fake_client, signed_in_core};

const OFF: usize = 0;
const ON: usize = 2;

fn turn(core: &FakeCore, when: usize) {
    core.edit_setting("streamer", "when", Edit::Choose(when))
        .expect("it is taken");
}

fn signed_in_as(core: &FakeCore) -> Option<Control> {
    let settings = core.settings().snapshot();
    let page = settings
        .pages
        .iter()
        .find(|page| page.info.id == "account")?;
    let row = page.rows.iter().find(|row| row.id == "user")?;
    Some(row.control.clone())
}

fn last_seen(core: &FakeCore) -> String {
    let sessions = core.sessions().snapshot();
    let list = sessions.as_ref().as_ref().expect("the list is open");
    let row = list.rows.first().expect("a session");
    row.last_seen.as_deref().unwrap_or_default().to_owned()
}

#[test]
fn personal_details_go_and_come_back_with_streamer_mode() {
    let client = fake_client().with_devices(vec![AccountDevice {
        device_id: "HERE".to_owned(),
        name: None,
        last_seen_ms: Some(1_000),
        last_seen_ip: Some("192.0.2.7".to_owned()),
        trust: DeviceTrust::Verified,
        current: true,
    }]);
    let (core, session) = signed_in_core(&client);
    block_on(core.open_sessions(&session));
    let shown = last_seen(&core);
    assert!(shown.ends_with("192.0.2.7"), "{shown}");

    turn(&core, ON);
    assert!(*core.details_hidden().snapshot());
    assert_eq!(signed_in_as(&core), Some(Control::Value(HIDDEN.to_owned())));
    let hidden = last_seen(&core);
    assert!(hidden.starts_with("Last active"), "{hidden}");
    assert!(!hidden.contains("192.0.2.7"), "{hidden}");
    // Reading the list again does not bring it back.
    block_on(core.open_sessions(&session));
    assert_eq!(last_seen(&core), hidden);

    turn(&core, OFF);
    assert_eq!(signed_in_as(&core), Some(Control::Value(USER.to_owned())));
    assert!(last_seen(&core).ends_with("192.0.2.7"));
}

#[test]
fn it_can_leave_personal_details_alone() {
    let (core, _session) = signed_in_core(&fake_client());
    turn(&core, ON);
    core.edit_setting("streamer", "details", Edit::Toggle(false))
        .expect("it is taken");
    assert!(!*core.details_hidden().snapshot());
    assert_eq!(signed_in_as(&core), Some(Control::Value(USER.to_owned())));
}
