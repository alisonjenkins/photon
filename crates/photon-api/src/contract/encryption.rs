//! The contract of [`EncryptionApi`]: status, verification of this account's sessions and of
//! other people, and recovery. A recovery key never shows in the view-model.

use super::{Contract, Failures, expect_eq};
use crate::encryption::{
    EncryptionApi, EncryptionFailure, EncryptionVm, RecoveryKey, RecoveryStatus,
    VerificationCommand, VerificationState, VerifyWith,
};
use crate::session::{BoxFuture, Session, SignedIn};

/// A core to test that is signed in, plus what a suite needs that the contract cannot say.
pub trait EncryptionSubject: EncryptionApi + Sized {
    /// The signed-in session the core handed out.
    fn token(&self) -> &Session<SignedIn>;
    /// Run `future` to completion. The subject's futures need no timers or I/O.
    fn block_on<T>(&self, future: BoxFuture<T>) -> T;
    /// A key the core accepts on restore.
    fn good_key(&self) -> RecoveryKey;
    /// A key the core refuses on restore.
    fn wrong_key(&self) -> RecoveryKey;
    /// Another person asks this account to verify.
    fn incoming_request(&self, from: &str);
}

/// Run the checks every `EncryptionApi` must pass, each on its own `make()`.
///
/// # Errors
///
/// [`Failures`] listing each check that failed.
pub fn encryption_contract<C: EncryptionSubject>(make: impl Fn() -> C) -> Result<(), Failures> {
    suite().run(make)
}

fn suite<C: EncryptionSubject>() -> Contract<C> {
    Contract::new("encryption")
        .check("refresh_reads_the_status", refresh_reads_status)
        .check(
            "setup_returns_the_key_and_the_view_model_holds_none",
            setup_keeps_key_out_of_the_view_model,
        )
        .check(
            "restore_with_a_wrong_key_names_the_cause",
            restore_wrong_key,
        )
        .check(
            "restore_with_an_empty_key_names_the_cause",
            restore_empty_key,
        )
        .check("restore_with_the_key_unlocks_recovery", restore_good_key)
        .check(
            "verifying_own_sessions_runs_to_done",
            own_session_verification,
        )
        .check("an_incoming_request_shows_up", incoming_request)
        .check("a_step_with_no_flow_changes_nothing", step_without_flow)
        .check("forgetting_empties_the_view_model", forget)
}

fn refresh<C: EncryptionSubject>(subject: &C) {
    subject.block_on(subject.refresh_encryption(subject.token()));
}

fn recovery_status<C: EncryptionSubject>(subject: &C) -> Option<RecoveryStatus> {
    subject
        .encryption()
        .snapshot()
        .status
        .as_ref()
        .map(|status| status.recovery)
}

fn refresh_reads_status<C: EncryptionSubject>(subject: &C) -> Result<(), String> {
    if subject.encryption().snapshot().status.is_some() {
        return Err("the status was known before it was read".to_owned());
    }
    refresh(subject);
    if subject.encryption().snapshot().status.is_none() {
        return Err("the status was not read".to_owned());
    }
    Ok(())
}

fn setup_keeps_key_out_of_the_view_model<C: EncryptionSubject>(subject: &C) -> Result<(), String> {
    let key = subject
        .block_on(subject.setup_recovery(subject.token(), None))
        .map_err(|failure| format!("setup failed: {failure}"))?;
    if key.is_empty() {
        return Err("setup returned an empty key".to_owned());
    }
    let vm = subject.encryption().snapshot();
    if format!("{vm:?}").contains(key.expose()) {
        return Err("the view-model shows the recovery key".to_owned());
    }
    expect_eq("busy", &vm.recovery.busy, &None)?;
    expect_eq(
        "recovery",
        &recovery_status(subject),
        &Some(RecoveryStatus::Enabled),
    )
}

fn restore<C: EncryptionSubject>(subject: &C, key: RecoveryKey) -> Result<(), EncryptionFailure> {
    subject.block_on(subject.restore_recovery(subject.token(), key))
}

fn restore_wrong_key<C: EncryptionSubject>(subject: &C) -> Result<(), String> {
    expect_eq(
        "result",
        &restore(subject, subject.wrong_key()),
        &Err(EncryptionFailure::InvalidRecoveryKey),
    )?;
    let vm = subject.encryption().snapshot();
    expect_eq(
        "error",
        &vm.recovery.error,
        &Some(EncryptionFailure::InvalidRecoveryKey),
    )?;
    expect_eq("restored", &vm.recovery.restored, &0)?;
    expect_eq("busy", &vm.recovery.busy, &None)
}

fn restore_empty_key<C: EncryptionSubject>(subject: &C) -> Result<(), String> {
    expect_eq(
        "result",
        &restore(subject, RecoveryKey::new(String::new())),
        &Err(EncryptionFailure::EmptyRecoveryKey),
    )?;
    expect_eq(
        "error",
        &subject.encryption().snapshot().recovery.error,
        &Some(EncryptionFailure::EmptyRecoveryKey),
    )
}

fn restore_good_key<C: EncryptionSubject>(subject: &C) -> Result<(), String> {
    let refused = restore(subject, subject.wrong_key());
    expect_eq(
        "first result",
        &refused,
        &Err(EncryptionFailure::InvalidRecoveryKey),
    )?;
    restore(subject, subject.good_key()).map_err(|failure| format!("restore failed: {failure}"))?;
    let vm = subject.encryption().snapshot();
    expect_eq("restored", &vm.recovery.restored, &1)?;
    expect_eq("error", &vm.recovery.error, &None)?;
    expect_eq(
        "recovery",
        &recovery_status(subject),
        &Some(RecoveryStatus::Enabled),
    )
}

fn state<C: EncryptionSubject>(subject: &C) -> Option<VerificationState> {
    subject
        .encryption()
        .snapshot()
        .verification
        .session
        .as_ref()
        .map(|session| session.state.clone())
}

fn step<C: EncryptionSubject>(subject: &C, command: VerificationCommand) {
    subject.block_on(subject.verification_step(subject.token(), command));
    subject.poll_encryption(subject.token());
}

fn own_session_verification<C: EncryptionSubject>(subject: &C) -> Result<(), String> {
    subject.block_on(subject.start_verification(subject.token(), VerifyWith::OwnSessions));
    subject.poll_encryption(subject.token());
    let vm = subject.encryption().snapshot();
    let Some(session) = vm.verification.session.as_ref() else {
        return Err("no verification began".to_owned());
    };
    if !(session.is_self && session.we_started) {
        return Err(format!("not our own verification: {session:?}"));
    }
    expect_eq("starting", &vm.verification.starting, &false)?;
    expect_eq("state", &session.state, &VerificationState::Requested)?;
    step(subject, VerificationCommand::Accept);
    if !matches!(
        state(subject),
        Some(VerificationState::Ready { sas: true, .. })
    ) {
        return Err(format!(
            "accepting did not make it ready: {:?}",
            state(subject)
        ));
    }
    step(subject, VerificationCommand::StartSas);
    let Some(VerificationState::ShowingEmoji(emoji)) = state(subject) else {
        return Err(format!("no emoji were shown: {:?}", state(subject)));
    };
    expect_eq("emoji count", &emoji.len(), &7)?;
    step(subject, VerificationCommand::Confirm);
    expect_eq("state", &state(subject), &Some(VerificationState::Done))?;
    expect_eq(
        "busy",
        &subject.encryption().snapshot().verification.busy,
        &false,
    )
}

fn incoming_request<C: EncryptionSubject>(subject: &C) -> Result<(), String> {
    subject.incoming_request("@bob:example.org");
    subject.poll_encryption(subject.token());
    let vm = subject.encryption().snapshot();
    let Some(session) = vm.verification.session.as_ref() else {
        return Err("the request did not show up".to_owned());
    };
    expect_eq(
        "other user",
        &session.other_user_id.as_str(),
        &"@bob:example.org",
    )?;
    expect_eq("we started", &session.we_started, &false)?;
    expect_eq("state", &session.state, &VerificationState::Requested)
}

fn step_without_flow<C: EncryptionSubject>(subject: &C) -> Result<(), String> {
    let before = subject.encryption().snapshot();
    step(subject, VerificationCommand::Confirm);
    expect_eq("view-model", &*subject.encryption().snapshot(), &*before)
}

fn forget<C: EncryptionSubject>(subject: &C) -> Result<(), String> {
    refresh(subject);
    subject.incoming_request("@bob:example.org");
    subject.poll_encryption(subject.token());
    subject.forget_encryption();
    expect_eq(
        "view-model",
        &*subject.encryption().snapshot(),
        &EncryptionVm::default(),
    )
}
