//! Who a call would ring, and whether the user is asked first (spec 021 B36).
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_api::ring_ask::RingAskApi as _;
use photon_api::rooms::RoomsApi as _;
use photon_api::settings::{Edit, SettingsApi as _};
use photon_client::{CallMember, RoomKind, RoomSummary};
use photon_core::settings::{FsStorage, SettingsService};
use photon_core::{Core, FakeCore, FakePort};
use support::{SECRET, USER, block_on, fake_client, room_summary, signed_in};

const DM: &str = "!dm:example.org";
const GENERAL: &str = "!general:example.org";
const BOB: &str = "@bob:example.org";

/// The chat with Bob, with these people in its call.
fn chat(in_call: &[&str]) -> RoomSummary {
    let member = |user: &&str| CallMember {
        user_id: (*user).to_owned(),
        display_name: None,
        avatar: None,
    };
    RoomSummary {
        call: in_call.iter().map(member).collect(),
        kind: RoomKind::Direct,
        ..room_summary(DM)
    }
}

#[test]
fn a_call_rings_the_other_person_of_a_chat_until_they_are_in_it() {
    let port = FakePort::new(fake_client());
    let (core, entry) = Core::new(port.clone());
    let session = signed_in(&core, entry, USER, SECRET);
    block_on(core.start_room_list(&session)).expect("the room list opens");
    let rings = |room: &str, in_call: &[&str]| {
        port.report_rooms(vec![chat(in_call), room_summary(GENERAL)]);
        core.poll_room_list(&session);
        core.who_rings(&session, &RoomId::new(room)).is_some()
    };
    assert!(rings(DM, &[]));
    assert!(rings(DM, &[USER]), "another of our own devices is no answer");
    assert!(!rings(DM, &[BOB]), "joining Bob rings nobody");
    assert!(!rings(GENERAL, &[]), "a room is told, and does not ring");
    assert!(!rings("!nowhere:example.org", &[]));
}

#[test]
fn asking_is_off_until_turned_on_and_then_kept() {
    let dir = tempfile::tempdir().expect("a directory");
    let core_in = |dir: &std::path::Path| -> FakeCore {
        let settings = SettingsService::new(
            Arc::new(FsStorage),
            Some(dir.to_path_buf()),
            photon_core::request_ui_wake,
        );
        Core::new(FakePort::new(fake_client()))
            .0
            .with_settings(settings)
    };
    let core = core_in(dir.path());
    assert!(!core.asks_before_ringing());
    core.edit_setting("calls", "ring-ask", Edit::Toggle(true))
        .expect("the page takes it");
    assert!(core.asks_before_ringing());
    assert!(core_in(dir.path()).asks_before_ringing(), "the next start");
}
