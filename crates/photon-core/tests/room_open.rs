//! Opening a room through `RoomsApi`: the core owns where the request stands, and only the
//! newest request writes it.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use elementium_client::Membership as PortMembership;
use photon_api::RoomId;
use photon_api::rooms::{RoomOpenState, RoomsApi, RoomsFailure};
use photon_api::session::{Session, SessionApi, SignedIn};
use photon_core::client_port::{ClientPortError, RoomsPort};
use photon_core::{Core, FakeCore, FakePort, OpenGate};
use support::{SECRET, USER, block_on, room_summary, signed_in};

const A: &str = "!a:example.org";
const B: &str = "!b:example.org";
const INVITE: &str = "!invite:example.org";

struct Subject {
    core: FakeCore,
    session: Session<SignedIn>,
    gate: OpenGate,
}

fn subject() -> Subject {
    let mut invite = room_summary(INVITE);
    invite.membership = PortMembership::Invited;
    let client = support::fake_client()
        .with_room(room_summary(A), vec![])
        .with_room(room_summary(B), vec![])
        .with_room(invite, vec![]);
    let port = FakePort::new(client);
    let gate = port.hold_opens();
    let (core, entry) = Core::new(port);
    let session = signed_in(&core, entry, USER, SECRET);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    Subject {
        core,
        session,
        gate,
    }
}

fn room(core: &FakeCore, text: &str) -> RoomId {
    core.parse_room_id(text).expect("a room id")
}

fn state(core: &FakeCore) -> RoomOpenState {
    core.rooms().snapshot().open.clone()
}

/// Poll `future` once: `Some` when it has finished.
fn poll_once<T>(future: &mut (impl Future<Output = T> + Unpin)) -> Option<T> {
    let mut cx = Context::from_waker(Waker::noop());
    match pin!(future).as_mut().poll(&mut cx) {
        Poll::Ready(value) => Some(value),
        Poll::Pending => None,
    }
}

#[test]
fn nothing_is_open_before_a_room_is_asked_for() {
    let subject = subject();
    assert_eq!(state(&subject.core), RoomOpenState::Idle);
}

#[test]
fn a_room_reads_opening_while_it_opens_and_open_once_it_has() {
    let subject = subject();
    let a = room(&subject.core, A);
    let mut opening = subject.core.open_room(&subject.session, a.clone());
    assert_eq!(
        state(&subject.core),
        RoomOpenState::Opening { room: a.clone() }
    );
    assert!(poll_once(&mut opening).is_none(), "the gate holds the open");

    subject.gate.answer_oldest(Ok(()));
    let opened = block_on(opening).expect("the room opens");
    assert_eq!(opened, a);
    assert_eq!(state(&subject.core), RoomOpenState::Open { room: a });
}

#[test]
fn a_room_that_does_not_open_reads_failed_with_the_cause() {
    let subject = subject();
    let missing = room(&subject.core, "!missing:example.org");
    let opening = subject.core.open_room(&subject.session, missing.clone());
    subject.gate.answer_oldest(Ok(()));
    let failure = block_on(opening).expect_err("there is no such room");
    assert_eq!(
        state(&subject.core),
        RoomOpenState::Failed {
            room: missing,
            failure
        }
    );
}

#[test]
fn the_ports_own_error_is_what_the_state_names() {
    let subject = subject();
    let a = room(&subject.core, A);
    let opening = subject.core.open_room(&subject.session, a.clone());
    subject
        .gate
        .answer_oldest(Err(ClientPortError::NotSignedIn));
    assert_eq!(block_on(opening), Err(RoomsFailure::NotSignedIn));
    assert_eq!(
        state(&subject.core),
        RoomOpenState::Failed {
            room: a,
            failure: RoomsFailure::NotSignedIn
        }
    );
}

#[test]
fn a_newer_request_beats_an_older_one_that_finishes_later() {
    let subject = subject();
    let (a, b) = (room(&subject.core, A), room(&subject.core, B));
    let mut older = subject.core.open_room(&subject.session, a.clone());
    let mut newer = subject.core.open_room(&subject.session, b.clone());
    assert_eq!(
        state(&subject.core),
        RoomOpenState::Opening { room: b.clone() }
    );

    // The older request is answered first and opens its room; that is not what is shown.
    subject.gate.answer_oldest(Ok(()));
    assert_eq!(poll_once(&mut older), Some(Ok(a)));
    assert_eq!(
        state(&subject.core),
        RoomOpenState::Opening { room: b.clone() }
    );

    subject.gate.answer_oldest(Ok(()));
    assert_eq!(poll_once(&mut newer), Some(Ok(b.clone())));
    assert_eq!(state(&subject.core), RoomOpenState::Open { room: b });
}

#[test]
fn a_newer_request_beats_an_older_one_that_fails_later() {
    let subject = subject();
    let (a, b) = (room(&subject.core, A), room(&subject.core, B));
    let mut older = subject.core.open_room(&subject.session, a);
    let newer = subject.core.open_room(&subject.session, b.clone());

    subject
        .gate
        .answer_oldest(Err(ClientPortError::NotSignedIn));
    assert_eq!(poll_once(&mut older), Some(Err(RoomsFailure::NotSignedIn)));
    assert_eq!(
        state(&subject.core),
        RoomOpenState::Opening { room: b.clone() }
    );

    subject.gate.answer_oldest(Ok(()));
    block_on(newer).expect("the newer room opens");
    assert_eq!(state(&subject.core), RoomOpenState::Open { room: b });
}

#[test]
fn a_superseded_open_leaves_the_room_opening_until_the_later_open_answers() {
    let subject = subject();
    let a = room(&subject.core, A);
    let mut first = subject.core.open_room(&subject.session, a.clone());
    let second = subject.core.open_room(&subject.session, a.clone());

    // The port dropped the first open for the second.
    subject.gate.answer_oldest(Err(ClientPortError::Superseded));
    assert_eq!(poll_once(&mut first), Some(Err(RoomsFailure::Superseded)));
    assert_eq!(
        state(&subject.core),
        RoomOpenState::Opening { room: a.clone() }
    );

    subject.gate.answer_oldest(Ok(()));
    block_on(second).expect("the later open opens the room");
    assert_eq!(state(&subject.core), RoomOpenState::Open { room: a });
}

#[test]
fn an_invited_room_reads_invited_and_is_not_asked_of_the_port() {
    let subject = subject();
    let invite = room(&subject.core, INVITE);
    let opened = block_on(subject.core.open_room(&subject.session, invite.clone()));
    assert_eq!(opened, Ok(invite.clone()));
    assert_eq!(
        state(&subject.core),
        RoomOpenState::Invited { room: invite }
    );
    assert_eq!(subject.gate.waiting(), 0, "the port was not asked");
}

#[test]
fn a_rejected_open_replaces_the_request_still_running() {
    let subject = subject();
    let a = room(&subject.core, A);
    let mut running = subject.core.open_room(&subject.session, a);
    subject
        .core
        .reject_open_room("not a room", RoomsFailure::NotSignedIn);
    let rejected = state(&subject.core);
    assert!(
        matches!(
            &rejected,
            RoomOpenState::Failed { room, failure: RoomsFailure::NotSignedIn }
                if room.as_str() == "not a room"
        ),
        "{rejected:?}"
    );

    subject.gate.answer_oldest(Ok(()));
    assert!(matches!(poll_once(&mut running), Some(Ok(_))));
    assert_eq!(state(&subject.core), rejected, "the old answer is stale");
}

#[test]
fn signing_out_forgets_the_room_and_a_late_answer_does_not_bring_it_back() {
    let subject = subject();
    let a = room(&subject.core, A);
    let mut running = subject.core.open_room(&subject.session, a);
    let Subject {
        core,
        session,
        gate,
    } = subject;
    block_on(core.sign_out(session));
    assert_eq!(state(&core), RoomOpenState::Idle);

    gate.answer_oldest(Ok(()));
    let _ = poll_once(&mut running);
    assert_eq!(state(&core), RoomOpenState::Idle);
}

#[test]
fn declining_the_invite_of_the_open_room_returns_to_idle() {
    let subject = subject();
    let invite = room(&subject.core, INVITE);
    block_on(subject.core.open_room(&subject.session, invite.clone())).expect("invite shows");
    block_on(subject.core.answer_invite(&subject.session, invite, false)).expect("declined");
    assert_eq!(state(&subject.core), RoomOpenState::Idle);
}

#[test]
fn an_invite_that_leaves_the_list_returns_to_idle() {
    let subject = subject();
    let invite = room(&subject.core, INVITE);
    block_on(subject.core.open_room(&subject.session, invite)).expect("invite shows");
    // Answered on another device: the list drops it without this core being asked.
    block_on(subject.core.port().decline_invite(INVITE.to_owned())).expect("declined elsewhere");
    block_on(subject.core.start_room_list(&subject.session)).expect("the list reloads");
    subject.core.poll_room_list(&subject.session);
    assert_eq!(state(&subject.core), RoomOpenState::Idle);
}
