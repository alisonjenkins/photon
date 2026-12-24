//! The list of past calls (spec 021 C1): what each call becomes in it, and that it is there
//! after a restart.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use photon_api::RoomId;
use photon_api::call_log::CallLogApi;
use photon_api::calls::{Call, CallApi, Joined};
use photon_api::ringing::{CallKind, RingingApi};
use photon_api::rooms::RoomsApi;
use photon_api::session::{Session, SessionApi, SignedIn};
use photon_client::{CallAlert, CallIntent, CallMember, CallNotification, RoomSummary};
use photon_core::settings::{FsStorage, SettingsService};
use photon_core::{Core, FakeCore, FakePort};
use support::{SECRET, USER, block_on, fake_client, room_summary, settle, signed_in, spawn_here};

const ROOM: &str = "!bob:example.org";
const BOB: &str = "@bob:example.org";

fn member(user: &str) -> CallMember {
    CallMember {
        user_id: user.to_owned(),
        display_name: None,
        avatar: None,
    }
}

/// One run of Photon, keeping its settings in a folder.
struct Run {
    core: FakeCore,
    port: FakePort,
    session: Session<SignedIn>,
}

impl Run {
    fn start(dir: &Path) -> Self {
        let settings = SettingsService::new(
            Arc::new(FsStorage),
            Some(dir.to_path_buf()),
            photon_core::request_ui_wake,
        );
        let port = FakePort::new(fake_client());
        let (core, entry) = Core::new(port.clone());
        core.calls()
            .wire(Arc::new(port.call_builder()), spawn_here());
        let core = core.with_settings(settings);
        let session = signed_in(&core, entry, USER, SECRET);
        block_on(core.start_room_list(&session)).expect("the room list opens");
        let run = Self {
            core,
            port,
            session,
        };
        run.in_call(&[]);
        run
    }

    /// These people are in the call of [`ROOM`] now.
    fn in_call(&self, users: &[&str]) {
        self.port.report_rooms(vec![RoomSummary {
            call: users.iter().map(|user| member(user)).collect(),
            ..room_summary(ROOM)
        }]);
        self.core.poll_room_list(&self.session);
        drop(self.core.poll_ringing(&self.session));
    }

    fn bob_calls(&self) {
        let call = CallNotification {
            room_id: ROOM.to_owned(),
            room_name: "Bob".to_owned(),
            notification_id: "$call".to_owned(),
            caller: member(BOB),
            ring: true,
            direct: true,
            by_name: false,
            intent: CallIntent::Audio,
            rings_for: Duration::from_secs(10),
        };
        self.port.deliver_call_alert(CallAlert::Started(call));
        drop(self.core.poll_ringing(&self.session));
    }

    fn join(&self) -> Call<Joined> {
        let call = self.core.idle_call();
        let room = RoomId::new(ROOM);
        let joined = self.core.join(&self.session, call, room, CallKind::Video);
        let joined = block_on(joined).unwrap_or_else(|_| panic!("the call is joined"));
        settle();
        joined
    }

    /// The list, the newest first.
    fn lines(&self) -> Vec<String> {
        let calls = self.core.past_calls(&self.session);
        calls.iter().map(|call| call.line.to_string()).collect()
    }
}

fn folder() -> tempfile::TempDir {
    tempfile::tempdir().expect("a temporary folder")
}

#[test]
fn each_call_that_rang_says_what_became_of_it() {
    let dir = folder();
    let run = Run::start(dir.path());
    run.bob_calls();
    run.in_call(&[BOB]);
    run.in_call(&[]);
    run.bob_calls();
    drop(run.core.decline_call(&run.session, &RoomId::new(ROOM)));
    run.bob_calls();
    run.in_call(&[BOB, USER]);
    assert_eq!(
        run.lines(),
        [
            "Voice call, taken on another device",
            "Declined voice call",
            "Missed voice call",
        ]
    );
    let missed: Vec<_> = run
        .core
        .past_calls(&run.session)
        .iter()
        .map(|call| call.missed)
        .collect();
    assert_eq!(missed, [false, false, true]);
}

#[test]
fn a_call_this_device_was_in_says_how_long_or_that_nobody_came() {
    let dir = folder();
    let run = Run::start(dir.path());
    let call = run.join();
    run.in_call(&[USER]);
    assert_eq!(run.lines(), ["Video call, going on now"]);
    let _idle = block_on(run.core.leave(call));
    run.in_call(&[]);
    assert_eq!(run.lines(), ["Your video call was not answered"]);

    let call = run.join();
    run.in_call(&[USER, BOB]);
    run.in_call(&[USER]);
    let _idle = block_on(run.core.leave(call));
    let newest = run.lines().first().cloned();
    assert_eq!(newest.as_deref(), Some("Video call, less than a minute"));
}

#[test]
fn an_answered_call_is_listed_once() {
    let dir = folder();
    let run = Run::start(dir.path());
    run.bob_calls();
    let call = run.join();
    let _idle = block_on(run.core.leave(call));
    assert_eq!(run.lines(), ["Video call, less than a minute"]);
}

#[test]
fn the_list_outlives_a_restart_and_not_a_sign_out() {
    let dir = folder();
    let run = Run::start(dir.path());
    run.bob_calls();
    drop(run.core.decline_call(&run.session, &RoomId::new(ROOM)));
    drop(run);

    let run = Run::start(dir.path());
    assert_eq!(run.lines(), ["Declined voice call"]);
    drop(run.core.sign_out(run.session));
    assert!(Run::start(dir.path()).lines().is_empty());
}

#[test]
fn clearing_the_list_keeps_the_call_that_goes_on() {
    let dir = folder();
    let run = Run::start(dir.path());
    run.bob_calls();
    drop(run.core.decline_call(&run.session, &RoomId::new(ROOM)));
    let call = run.join();
    run.core.clear_past_calls(&run.session);
    assert_eq!(run.lines(), ["Video call, going on now"]);
    let _idle = block_on(run.core.leave(call));
    run.core.clear_past_calls(&run.session);
    assert!(run.lines().is_empty());
}
