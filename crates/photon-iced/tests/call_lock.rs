//! Locking a call and letting people in (spec 021 B27), through the shell over the fakes.

mod support;

use photon_core::call::door::{DoorChange, DoorState};
use photon_core::{FakeCallCommand, FakeCore, FakePort};
use photon_iced::call_lock;
use photon_iced::shell::Shell;
use support::{click, client, room, settle_hides, settle_shows, shell_with_port, shows};

const AMY: &str = "@amy:example.org";
const WAITS: &str = "amy is waiting to be let in.";

/// In a call of a room this user moderates, if they do.
fn in_call(moderates: bool) -> (Shell<FakeCore>, FakePort) {
    let mut general = room("!general:example.org", "General");
    general.powers.moderate = moderates;
    let (mut shell, port) = shell_with_port(client().with_room(general, Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    settle_shows(&mut shell, "Voice call");
    click(&mut shell, "Voice call");
    settle_shows(&mut shell, "In the call.");
    (shell, port)
}

fn door(shell: &Shell<FakeCore>, door: DoorState) {
    let calls = shell.core().calls();
    let mut detail = calls.detail().1;
    detail.door = door;
    calls.publish_detail(detail);
}

fn amy_waits() -> DoorState {
    DoorState {
        locked: true,
        waiting: vec![AMY.to_owned()],
        ..DoorState::default()
    }
}

fn changes(port: &FakePort) -> Vec<DoorChange> {
    let commands = port.call_commands().into_iter();
    commands
        .filter_map(|command| match command {
            FakeCallCommand::Door(change) => Some(change),
            _ => None,
        })
        .collect()
}

#[test]
fn a_moderator_locks_the_call_lets_somebody_in_and_opens_it() {
    let (mut shell, port) = in_call(true);
    settle_shows(&mut shell, call_lock::LOCK);
    click(&mut shell, call_lock::LOCK);
    settle_shows(&mut shell, call_lock::UNLOCK);
    click(&mut shell, call_lock::UNLOCK);
    settle_shows(&mut shell, call_lock::LOCK);
    assert_eq!(changes(&port), [DoorChange::Lock, DoorChange::Unlock]);
}

#[test]
fn a_moderator_lets_somebody_in_who_waits() {
    let (mut shell, port) = in_call(true);
    settle_shows(&mut shell, call_lock::LOCK);
    click(&mut shell, call_lock::LOCK);
    settle_shows(&mut shell, call_lock::UNLOCK);
    door(&shell, amy_waits());
    settle_shows(&mut shell, WAITS);
    click(&mut shell, call_lock::LET_IN);
    support::settle_until(&mut shell, "the change", |_| {
        changes(&port).contains(&DoorChange::LetIn(AMY.to_owned()))
    });
}

#[test]
fn nobody_is_said_to_wait_once_the_call_is_left() {
    let (mut shell, _port) = in_call(false);
    door(&shell, amy_waits());
    settle_shows(&mut shell, WAITS);
    click(&mut shell, "Leave");
    settle_hides(&mut shell, WAITS);
}

#[test]
fn others_see_who_waits_and_cannot_let_them_in() {
    let (mut shell, _port) = in_call(false);
    assert!(!shows(&shell, call_lock::LOCK));
    door(&shell, amy_waits());
    settle_shows(&mut shell, WAITS);
    assert!(shows(&shell, call_lock::LOCKED));
    assert!(!shows(&shell, call_lock::LET_IN));
}

#[test]
fn whoever_waits_is_told_why_nobody_is_there() {
    let (mut shell, _port) = in_call(true);
    let mut waits = amy_waits();
    waits.held_out = true;
    door(&shell, waits);
    settle_shows(&mut shell, call_lock::HELD_OUT);
    assert!(!shows(&shell, call_lock::UNLOCK), "they could let themselves in");
    door(&shell, DoorState::default());
    settle_hides(&mut shell, call_lock::HELD_OUT);
}
