//! Getting back into the call Photon closed in (backlog B33): when a restart offers it, and
//! what takes the offer away.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use photon_api::RoomId;
use photon_api::calls::{Call, CallApi, Joined};
use photon_api::ringing::{CallKind, CutOffCallVm, RingingApi};
use photon_api::rooms::RoomsApi;
use photon_api::session::{BoxFuture, Session, SessionApi, SignedIn};
use photon_client::{CallMember, RoomSummary};
use photon_core::runtime::KeyClock;
use photon_core::settings::{FsStorage, SettingsService};
use photon_core::{Core, FakeCore, FakePort};
use support::{SECRET, USER, block_on, fake_client, room_summary, settle, signed_in, spawn_here};

const ROOM: &str = "!team:example.org";
const OTHER: &str = "!other:example.org";
const BOB: &str = "@bob:example.org";
const EVE: &str = "@eve:example.org";

/// Shows the time it was last set to.
#[derive(Debug, Default)]
struct SetClock(AtomicU64);

impl KeyClock for SetClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    fn sleep(&self, _: u64) -> BoxFuture<()> {
        Box::pin(async {})
    }
}

/// One run of Photon, keeping its settings in a folder.
struct Run {
    core: FakeCore,
    port: FakePort,
    session: Session<SignedIn>,
    clock: Arc<SetClock>,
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
        let clock = Arc::new(SetClock::default());
        let timed: Arc<dyn KeyClock + Send + Sync> = Arc::<SetClock>::clone(&clock);
        let core = core.with_settings(settings).with_clock(timed);
        let session = signed_in(&core, entry, USER, SECRET);
        block_on(core.start_room_list(&session)).expect("the room list opens");
        Self {
            core,
            port,
            session,
            clock,
        }
    }

    /// These people are in the call of [`ROOM`] now. Returns the call offered again.
    fn in_call(&self, users: &[&str]) -> Option<CutOffCallVm> {
        let member = |user: &&str| CallMember {
            user_id: (*user).to_owned(),
            display_name: None,
            avatar: None,
        };
        self.port.report_rooms(vec![
            RoomSummary {
                call: users.iter().map(member).collect(),
                ..room_summary(ROOM)
            },
            room_summary(OTHER),
        ]);
        self.core.poll_room_list(&self.session);
        self.offered()
    }

    fn offered(&self) -> Option<CutOffCallVm> {
        drop(self.core.poll_ringing(&self.session));
        self.core.ringing().snapshot().cut_off.clone()
    }

    fn join(&self, room: &str, kind: CallKind) -> Call<Joined> {
        let call = self.core.idle_call();
        let joined = self.core.join(&self.session, call, RoomId::new(room), kind);
        let joined = block_on(joined).unwrap_or_else(|_| panic!("the call is joined"));
        settle();
        joined
    }
}

/// A folder in which the last run closed during a voice call in [`ROOM`].
fn cut_off_in_a_call() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let run = Run::start(dir.path());
    let _ = run.in_call(&[BOB]);
    let _call = run.join(ROOM, CallKind::Voice);
    dir
}

#[test]
fn a_restart_during_a_call_offers_it_while_others_are_in_it() {
    let dir = cut_off_in_a_call();
    let run = Run::start(dir.path());
    assert_eq!(run.in_call(&[]), None, "nobody was seen in it yet");
    let offered = run.in_call(&[USER, BOB, EVE]).expect("the call is offered");
    assert_eq!(offered.room, RoomId::new(ROOM));
    assert_eq!(offered.room_name.as_ref(), room_summary(ROOM).display_name);
    assert_eq!((offered.others, offered.kind), (2, CallKind::Voice));
    assert_eq!(run.in_call(&[BOB]).map(|call| call.others), Some(1));
    assert_eq!(run.in_call(&[USER]), None, "only this account is left");
    assert_eq!(run.in_call(&[BOB]), None, "that call ended");
    assert_eq!(Run::start(dir.path()).in_call(&[BOB]), None);
}

#[test]
fn a_call_that_was_left_is_not_offered() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let run = Run::start(dir.path());
    let call = run.join(ROOM, CallKind::Video);
    let _ = block_on(run.core.leave(call));
    drop(run);
    assert_eq!(Run::start(dir.path()).in_call(&[BOB]), None);
}

#[test]
fn turning_it_down_holds_for_the_next_start_too() {
    let dir = cut_off_in_a_call();
    let run = Run::start(dir.path());
    assert!(run.in_call(&[BOB]).is_some());
    run.core.dismiss_cut_off_call();
    assert_eq!(run.core.ringing().snapshot().cut_off, None, "gone at once");
    assert_eq!(run.in_call(&[BOB]), None);
    drop(run);
    assert_eq!(Run::start(dir.path()).in_call(&[BOB]), None);
}

#[test]
fn joining_any_call_takes_the_offer_away_and_is_the_call_kept_next() {
    let dir = cut_off_in_a_call();
    let run = Run::start(dir.path());
    assert!(run.in_call(&[BOB]).is_some());
    let _call = run.join(OTHER, CallKind::Video);
    assert_eq!(run.offered(), None);
    drop(run);
    let next = Run::start(dir.path());
    assert_eq!(next.in_call(&[BOB]), None, "the other room's call has nobody in it");
}

#[test]
fn a_second_restart_still_offers_it() {
    let dir = cut_off_in_a_call();
    assert!(Run::start(dir.path()).in_call(&[BOB]).is_some());
    assert!(Run::start(dir.path()).in_call(&[BOB]).is_some());
}

#[test]
fn a_call_nobody_turns_up_in_is_given_up_after_two_minutes() {
    let dir = cut_off_in_a_call();
    let run = Run::start(dir.path());
    assert_eq!(run.offered(), None);
    run.clock.0.store(119_999, Ordering::Relaxed);
    assert_eq!(run.offered(), None);
    assert!(run.in_call(&[BOB]).is_some(), "in time");

    let run = Run::start(dir.path());
    assert_eq!(run.offered(), None);
    run.clock.0.store(120_000, Ordering::Relaxed);
    assert_eq!(run.offered(), None);
    assert_eq!(run.in_call(&[BOB]), None, "a later call is another call");
}

#[test]
fn signing_out_forgets_the_call() {
    let dir = cut_off_in_a_call();
    let run = Run::start(dir.path());
    assert!(run.in_call(&[BOB]).is_some());
    drop(run.core.sign_out(run.session));
    assert_eq!(run.core.ringing().snapshot().cut_off, None);
    assert_eq!(Run::start(dir.path()).in_call(&[BOB]), None);
}
