//! Signing out through `SessionApi`, over a real core and its fake port: the card asks first,
//! a held call is left before the session ends, a call that will not end does not hold
//! sign-out up, and the card warns when this device holds the only keys.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::time::Duration;

use photon_client::fake::FakeClient;
use photon_client::{BackupStatus, EncryptionStatus, OlderHistory, RecoveryStatus};
use photon_api::encryption::EncryptionApi;
use photon_api::session::{
    Password, PasswordSignIn, SessionApi, SessionState, SignOutStage, SignOutStep, SignOutVm,
};
use photon_core::sign_out::{LEAVE_CALL_TIMEOUT, loses_history};
use photon_core::{Core, FakeCallCommand, FakeCore, FakePort};
use support::{SECRET, USER, block_on, fake_client, signed_in, signed_in_call_core};

const ROOM: &str = "!room:example.org";
const START: Duration = Duration::from_secs(100);

fn in_a_call(core: &FakeCore) {
    block_on(core.calls().clone().join(ROOM.to_owned())).expect("the call joins");
}

fn state(core: &FakeCore) -> SessionState {
    core.session().snapshot().state.clone()
}

fn card(core: &FakeCore) -> Option<SignOutVm> {
    *core.sign_out_card().snapshot()
}

fn stage(core: &FakeCore) -> Option<SignOutStage> {
    card(core).map(|card| card.stage)
}

const fn status(recovery: RecoveryStatus, backup: BackupStatus) -> EncryptionStatus {
    EncryptionStatus {
        recovery,
        backup,
        older_history: OlderHistory::Unknown,
    }
}

#[test]
fn the_card_opens_only_while_signed_in_and_closes_when_kept() {
    let (core, entry) = Core::new(FakePort::new(fake_client()));
    core.ask_sign_out();
    assert_eq!(card(&core), None, "nobody to sign out");

    let _session = signed_in(&core, entry, USER, SECRET);
    let before = core.sign_out_card().version();
    core.ask_sign_out();
    assert_eq!(stage(&core), Some(SignOutStage::Asking));
    assert_ne!(core.sign_out_card().version(), before);

    let open = core.sign_out_card().version();
    core.ask_sign_out();
    assert_eq!(
        core.sign_out_card().version(),
        open,
        "a second ask changes nothing"
    );

    core.keep_session();
    assert_eq!(card(&core), None);
    assert_eq!(state(&core), SessionState::SignedIn);
}

#[test]
fn nothing_happens_before_the_card_asks() {
    let (core, _port, _session) = signed_in_call_core();
    assert_eq!(core.confirm_sign_out(START), SignOutStep::Idle);
    assert_eq!(core.poll_sign_out(START), SignOutStep::Idle);
    assert_eq!(card(&core), None);
}

#[test]
fn with_no_call_confirming_signs_out_at_once_and_the_card_closes_after() {
    let (core, _port, session) = signed_in_call_core();
    core.ask_sign_out();

    assert_eq!(core.confirm_sign_out(START), SignOutStep::SignOut);
    assert_eq!(stage(&core), Some(SignOutStage::SigningOut));

    let signing_out = core.sign_out(session);
    assert_eq!(
        stage(&core),
        Some(SignOutStage::SigningOut),
        "the card stays while the sign-out runs"
    );
    block_on(signing_out);
    assert_eq!(state(&core), SessionState::SignedOut);
    assert_eq!(card(&core), None, "the card closes with the session");
}

#[test]
fn a_held_call_is_left_before_the_session_ends() {
    let (core, port, session) = signed_in_call_core();
    in_a_call(&core);
    core.ask_sign_out();

    assert_eq!(core.confirm_sign_out(START), SignOutStep::LeaveCall);
    assert_eq!(stage(&core), Some(SignOutStage::LeavingCall));
    core.keep_session();
    assert_eq!(
        stage(&core),
        Some(SignOutStage::LeavingCall),
        "Escape cannot take back a sign-out under way"
    );
    assert_eq!(state(&core), SessionState::SignedIn, "still signed in");

    // The call has not ended yet: wait, sign-out is not offered.
    assert_eq!(
        core.poll_sign_out(START + Duration::from_secs(1)),
        SignOutStep::Wait(LEAVE_CALL_TIMEOUT.saturating_sub(Duration::from_secs(1)))
    );

    block_on(core.calls().leave());
    assert_eq!(
        core.poll_sign_out(START + Duration::from_secs(2)),
        SignOutStep::SignOut
    );
    assert_eq!(stage(&core), Some(SignOutStage::SigningOut));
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
    core.ask_sign_out();
    core.confirm_sign_out(START);

    let just_before = (START + LEAVE_CALL_TIMEOUT).saturating_sub(Duration::from_millis(1));
    assert_eq!(
        core.poll_sign_out(just_before),
        SignOutStep::Wait(Duration::from_millis(1))
    );
    assert_eq!(
        core.poll_sign_out(START + LEAVE_CALL_TIMEOUT),
        SignOutStep::SignOut
    );
}

#[test]
fn a_second_yes_and_polling_do_nothing_once_it_is_under_way() {
    let (core, _port, _session) = signed_in_call_core();
    core.ask_sign_out();
    assert_eq!(core.poll_sign_out(START), SignOutStep::Idle, "still asking");

    assert_eq!(core.confirm_sign_out(START), SignOutStep::SignOut);
    assert_eq!(core.confirm_sign_out(START), SignOutStep::Idle);
    assert_eq!(core.poll_sign_out(START), SignOutStep::Idle);
}

#[test]
fn the_card_warns_until_recovery_and_a_backup_keep_the_history() {
    let client = FakeClient::new().with_account(USER, SECRET);
    let (core, entry) = Core::new(FakePort::new(client.clone()));
    let session = signed_in(&core, entry, USER, SECRET);
    core.ask_sign_out();
    assert_eq!(
        card(&core).map(|card| card.loses_history),
        Some(true),
        "not knowing counts as losing it"
    );

    client.set_encryption_status(status(
        RecoveryStatus::Enabled,
        BackupStatus::Enabled { saved: Some(12_345), left: Some(0) },
    ));
    block_on(core.refresh_encryption(&session));
    assert_eq!(card(&core).map(|card| card.loses_history), Some(false));

    client.set_encryption_status(status(RecoveryStatus::Enabled, BackupStatus::Disabled));
    block_on(core.refresh_encryption(&session));
    assert_eq!(card(&core).map(|card| card.loses_history), Some(true));
}

#[test]
fn the_card_closes_when_the_homeserver_ends_the_session() {
    let client = FakeClient::new().with_account(USER, SECRET);
    let (core, entry) = Core::new(FakePort::new(client.clone()));
    let session = signed_in(&core, entry, USER, SECRET);
    core.ask_sign_out();
    client.end_session();
    let _ended = core.poll_session_ended(session);
    assert_eq!(card(&core), None);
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
    let backed_up = BackupStatus::Enabled { saved: Some(12_345), left: Some(0) };
    assert!(!loses_history(Some(&status(
        RecoveryStatus::Enabled,
        backed_up.clone()
    ))));
    for not_all in [
        BackupStatus::Locked { saved: Some(9) },
        BackupStatus::Enabled {
            saved: Some(9),
            left: Some(1),
        },
    ] {
        assert!(loses_history(Some(&status(
            RecoveryStatus::Enabled,
            not_all
        ))));
    }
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

/// The timeout warning, read back from the thread that logged it.
mod timeout_log {
    use std::cell::RefCell;
    use std::io;
    use std::sync::Once;

    thread_local! {
        static LOGS: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }

    /// Appends into the calling thread's buffer, so parallel tests never see each other's logs.
    struct ThreadBuf;

    impl io::Write for ThreadBuf {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            // A thread that logs while it ends has no buffer left; nothing reads it then.
            let _ = LOGS.try_with(|logs| logs.borrow_mut().extend_from_slice(buf));
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    pub fn capture_logs() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let subscriber = tracing_subscriber::fmt()
                .with_max_level(tracing::Level::TRACE)
                .with_ansi(false)
                .with_writer(|| ThreadBuf)
                .finish();
            let _ = tracing::subscriber::set_global_default(subscriber);
        });
    }

    pub fn take_logs() -> String {
        LOGS.with(|logs| {
            String::from_utf8_lossy(&std::mem::take(&mut *logs.borrow_mut())).into_owned()
        })
    }
}

#[test]
fn only_a_call_that_is_still_up_at_the_timeout_is_reported_as_not_ended() {
    timeout_log::capture_logs();
    let (ended, _ended_port, _ended_session) = signed_in_call_core();
    in_a_call(&ended);
    ended.ask_sign_out();
    ended.confirm_sign_out(START);
    block_on(ended.calls().leave());

    assert_eq!(
        ended.poll_sign_out(START + Duration::from_secs(1)),
        SignOutStep::SignOut
    );
    assert!(
        !timeout_log::take_logs().contains("did not end in time"),
        "a call that ended in time is not reported as one that did not"
    );

    let (late, _late_port, _late_session) = signed_in_call_core();
    in_a_call(&late);
    late.ask_sign_out();
    late.confirm_sign_out(START);
    assert_eq!(
        late.poll_sign_out(START + LEAVE_CALL_TIMEOUT),
        SignOutStep::SignOut
    );
    assert!(
        timeout_log::take_logs().contains("did not end in time"),
        "a call still up at the timeout is reported"
    );
}
