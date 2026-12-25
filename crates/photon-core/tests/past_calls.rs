//! The list of past calls (spec 021 C1): what each call becomes in it, and that it is there
//! after a restart.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use photon_api::accounts::AccountChoice;
use photon_api::accounts::AccountId;
use photon_api::accounts::AccountsApi;
use photon_api::session::SessionSlot;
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

    fn hear(&self, alert: CallAlert) {
        self.port.deliver_call_alert(alert);
        drop(self.core.poll_ringing(&self.session));
    }

    fn bob_calls(&self) {
        self.hear(CallAlert::Started(Self::from_bob()));
    }

    fn from_bob() -> CallNotification {
        CallNotification {
            room_id: ROOM.to_owned(),
            room_name: "Bob".to_owned(),
            notification_id: "$call".to_owned(),
            caller: member(BOB),
            ring: true,
            direct: true,
            by_name: false,
            intent: CallIntent::Audio,
            rings_for: Duration::from_secs(10),
        }
    }

    fn join(&self) -> Call<Joined> {
        let call = self.core.idle_call();
        let room = RoomId::new(ROOM);
        let joined = self.core.join(&self.session, call, room, CallKind::Video);
        let joined = block_on(joined).unwrap_or_else(|_| panic!("the call is joined"));
        settle();
        joined
    }

    /// Use the other account.
    fn switch_to(self, account: AccountId) -> Self {
        let Self {
            core,
            port,
            session,
        } = self;
        let leaving = core.leave_account(session, AccountChoice::Saved(account));
        let signed_out = block_on(leaving.expect("no call is on"));
        let SessionSlot::SignedIn(session) = block_on(core.restore(signed_out)) else {
            panic!("the account is signed in on this computer");
        };
        block_on(core.start_room_list(&session)).expect("the room list opens");
        let run = Self {
            core,
            port,
            session,
        };
        run.in_call(&[]);
        run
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

#[test]
fn a_call_that_rang_while_photon_was_closed_is_listed_once() {
    const UNHEARD: &str = "Voice call while Photon was closed or offline";
    let dir = folder();
    drop(Run::start(dir.path()));

    let run = Run::start(dir.path());
    let at = |sent_ms| CallAlert::Past {
        call: Run::from_bob(),
        sent_ms,
    };
    let now = photon_core::runtime::unix_now_ms();
    run.hear(at(now - 3_600_000));
    assert!(run.lines().is_empty(), "this device was not signed in then");
    let later = now + 3_600_000;
    run.hear(at(later));
    run.hear(at(later));
    assert_eq!(run.lines(), [UNHEARD]);
    let decline = CallAlert::Declined {
        room_id: ROOM.to_owned(),
        notification_id: "$call".to_owned(),
        user_id: USER.to_owned(),
    };
    run.hear(decline);
    assert_eq!(run.lines(), ["Declined voice call"]);
}

#[test]
fn a_call_heard_again_after_a_restart_is_left_as_it_was() {
    let dir = folder();
    let run = Run::start(dir.path());
    let sent_ms = photon_core::runtime::unix_now_ms();
    run.bob_calls();
    let call = run.join();
    let _idle = block_on(run.core.leave(call));
    drop(run);
    let run = Run::start(dir.path());
    run.hear(CallAlert::Past {
        call: Run::from_bob(),
        sent_ms,
    });
    assert_eq!(run.lines(), ["Video call, less than a minute"]);
}

#[test]
fn each_account_on_this_computer_has_its_own_list() {
    let dir = folder();
    let mut run = Run::start(dir.path());
    drop(run.port.client().clone().with_other_account("@work:example.org"));
    run.bob_calls();
    drop(run.core.decline_call(&run.session, &RoomId::new(ROOM)));
    assert_eq!(run.lines(), ["Declined voice call"]);

    run = run.switch_to(AccountId::new(2));
    assert!(run.lines().is_empty(), "the other account sees the call");

    run = run.switch_to(AccountId::new(1));
    assert_eq!(run.lines(), ["Declined voice call"]);
}
