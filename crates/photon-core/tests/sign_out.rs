//! The order of signing out, over a real core and its fake port: a held call is left before the
//! session ends, a call that will not end does not hold sign-out up, and the history warning.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::time::Duration;

use elementium_client::{BackupStatus, EncryptionStatus, OlderHistory, RecoveryStatus};
use photon_api::calls::CallVm;
use photon_api::session::{Password, PasswordSignIn, SessionApi, SessionState};
use photon_core::sign_out::{
    LEAVE_CALL_TIMEOUT, SignOutFlow, SignOutStage, SignOutStep, loses_history,
};
use photon_core::{FakeCallCommand, FakeCore};
use support::{SECRET, USER, block_on, signed_in_call_core};

const ROOM: &str = "!room:example.org";
const START: Duration = Duration::from_secs(100);

fn in_a_call(core: &FakeCore) {
    block_on(core.calls().clone().join(ROOM.to_owned())).expect("the call joins");
}

fn call(core: &FakeCore) -> CallVm {
    (*core.calls().vm().snapshot()).clone()
}

fn state(core: &FakeCore) -> SessionState {
    core.session().snapshot().state.clone()
}

const fn status(recovery: RecoveryStatus, backup: BackupStatus) -> EncryptionStatus {
    EncryptionStatus {
        recovery,
        backup,
        older_history: OlderHistory::Unknown,
    }
}

#[test]
fn with_no_call_confirming_signs_out_at_once() {
    let (core, _port, session) = signed_in_call_core();
    let mut flow = SignOutFlow::default();
    assert!(flow.is_asking());

    assert_eq!(flow.confirm(START, &call(&core)), SignOutStep::SignOut);
    assert_eq!(flow.stage(), SignOutStage::Sent);

    block_on(core.sign_out(session));
    assert_eq!(state(&core), SessionState::SignedOut);
}

#[test]
fn a_held_call_is_left_before_the_session_ends() {
    let (core, port, session) = signed_in_call_core();
    in_a_call(&core);
    let mut flow = SignOutFlow::default();

    assert_eq!(flow.confirm(START, &call(&core)), SignOutStep::LeaveCall);
    assert_eq!(flow.stage(), SignOutStage::LeavingCall { since: START });
    assert!(
        !flow.is_asking(),
        "Escape cannot take back a sign-out under way"
    );
    assert_eq!(state(&core), SessionState::SignedIn, "still signed in");

    // The call has not ended yet: wait, sign-out is not offered.
    assert_eq!(
        flow.poll(START + Duration::from_secs(1), &call(&core)),
        SignOutStep::Wait(LEAVE_CALL_TIMEOUT.saturating_sub(Duration::from_secs(1)))
    );

    block_on(core.calls().leave());
    assert_eq!(
        flow.poll(START + Duration::from_secs(2), &call(&core)),
        SignOutStep::SignOut
    );
    assert_eq!(flow.stage(), SignOutStage::Sent);
    assert_eq!(state(&core), SessionState::SignedIn, "the call ended first");
    assert_eq!(
        port.call_commands(),
        [
            FakeCallCommand::Join {
                room_id: ROOM.to_owned()
            },
            FakeCallCommand::Leave
        ]
    );

    block_on(core.sign_out(session));
    assert_eq!(state(&core), SessionState::SignedOut);
}

#[test]
fn a_call_that_will_not_end_is_waited_for_only_so_long() {
    let (core, _port, _session) = signed_in_call_core();
    in_a_call(&core);
    let mut flow = SignOutFlow::default();
    flow.confirm(START, &call(&core));

    let just_before = (START + LEAVE_CALL_TIMEOUT).saturating_sub(Duration::from_millis(1));
    assert_eq!(
        flow.poll(just_before, &call(&core)),
        SignOutStep::Wait(Duration::from_millis(1))
    );
    assert_eq!(
        flow.poll(START + LEAVE_CALL_TIMEOUT, &call(&core)),
        SignOutStep::SignOut
    );
}

#[test]
fn a_second_yes_and_polling_do_nothing_once_it_is_under_way() {
    let (core, _port, _session) = signed_in_call_core();
    let mut flow = SignOutFlow::default();
    assert_eq!(flow.poll(START, &call(&core)), SignOutStep::Idle);

    assert_eq!(flow.confirm(START, &call(&core)), SignOutStep::SignOut);
    assert_eq!(flow.confirm(START, &call(&core)), SignOutStep::Idle);
    assert_eq!(flow.poll(START, &call(&core)), SignOutStep::Idle);
}

#[test]
fn signing_in_has_to_wait_for_the_sign_out_to_hand_back_its_token() {
    let (core, _port, session) = signed_in_call_core();

    let signing_out = core.sign_out(session);
    assert_eq!(state(&core), SessionState::SigningOut);

    // The only signed-out token comes with the finished sign-out.
    let done = block_on(signing_out);
    assert!(done.failure.is_none());
    assert_eq!(state(&core), SessionState::SignedOut);
    let again = block_on(core.sign_in_password(
        done.session,
        PasswordSignIn {
            homeserver: "example.org".to_owned(),
            username: USER.to_owned(),
            password: Password::new(SECRET.to_owned()),
        },
    ));
    assert!(again.is_ok(), "the account signs in again");
    assert_eq!(state(&core), SessionState::SignedIn);
}

#[test]
fn only_recovery_with_a_backup_keeps_the_history() {
    let backed_up = BackupStatus::Enabled { version: None };
    assert!(!loses_history(Some(&status(
        RecoveryStatus::Enabled,
        backed_up.clone()
    ))));
    assert!(loses_history(Some(&status(
        RecoveryStatus::Enabled,
        BackupStatus::Disabled
    ))));
    assert!(loses_history(Some(&status(
        RecoveryStatus::Disabled,
        backed_up.clone()
    ))));
    assert!(loses_history(Some(&status(
        RecoveryStatus::Incomplete,
        backed_up
    ))));
    assert!(loses_history(None));
}
