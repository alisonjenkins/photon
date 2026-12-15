//! The contract of [`SessionApi`]: restore, password and single sign-on, a failure that
//! hands the session back, and sign-out.

use super::{Contract, Failures, expect_eq};
use crate::session::{
    BoxFuture, PasswordSignIn, Session, SessionApi, SessionFailure, SessionSlot, SessionState,
    SignedIn, SignedOut, SsoSignIn,
};

/// A core to test, plus what a suite needs that the contract cannot say: a way to run a
/// future to the end and credentials the core accepts and refuses.
pub trait SessionSubject: SessionApi + Sized {
    /// The signed-out session the core was built with. `Some` the first time only.
    fn entry(&self) -> Option<Session<SignedOut>>;
    /// A new core over the same saved state, as after the app starts again.
    #[must_use]
    fn restarted(&self) -> Self;
    /// Run `future` to completion. The subject's futures need no timers or I/O.
    fn block_on<T>(&self, future: BoxFuture<T>) -> T;
    /// A sign-in the core accepts. Each call builds a new one.
    fn good_password(&self) -> PasswordSignIn;
    /// A sign-in the core refuses as bad credentials.
    fn bad_password(&self) -> PasswordSignIn;
    fn sso(&self) -> SsoSignIn;
}

/// Run the checks every `SessionApi` must pass, each on its own `make()`.
///
/// # Errors
///
/// [`Failures`] listing each check that failed.
pub fn session_contract<C: SessionSubject>(make: impl Fn() -> C) -> Result<(), Failures> {
    suite().run(make)
}

fn suite<C: SessionSubject>() -> Contract<C> {
    Contract::new("session")
        .check(
            "restore_with_nothing_saved_is_signed_out_without_a_failure",
            restore_with_nothing_saved,
        )
        .check("password_sign_in_signs_in", password_sign_in)
        .check(
            "a_refused_password_hands_the_session_back",
            refused_password_hands_back,
        )
        .check("sso_sign_in_signs_in", sso_sign_in)
        .check("restore_after_a_sign_in_signs_in", restore_after_sign_in)
        .check("sign_out_hands_back_a_signed_out_session", sign_out)
        .check(
            "replacing_a_sign_in_never_shows_signed_out",
            replace_never_signed_out,
        )
}

fn entry<C: SessionSubject>(subject: &C) -> Result<Session<SignedOut>, String> {
    subject
        .entry()
        .ok_or_else(|| "the core gave no entry session".to_owned())
}

fn signed_out<C: SessionSubject>(subject: &C) -> Result<Session<SignedOut>, String> {
    match subject.block_on(subject.restore(entry(subject)?)) {
        SessionSlot::SignedOut(session) => Ok(session),
        SessionSlot::SignedIn(_) => Err("a fresh core restored a session".to_owned()),
    }
}

fn signed_in<C: SessionSubject>(subject: &C) -> Result<Session<SignedIn>, String> {
    let session = signed_out(subject)?;
    subject
        .block_on(subject.sign_in_password(session, subject.good_password()))
        .map_err(|failed| format!("the good password was refused: {}", failed.failure))
}

fn restore_with_nothing_saved<C: SessionSubject>(subject: &C) -> Result<(), String> {
    signed_out(subject)?;
    expect_eq(
        "state",
        &subject.session().snapshot().state,
        &SessionState::SignedOut,
    )
}

fn password_sign_in<C: SessionSubject>(subject: &C) -> Result<(), String> {
    let session = signed_in(subject)?;
    let vm = subject.session().snapshot();
    expect_eq("state", &vm.state, &SessionState::SignedIn)?;
    expect_eq("user", &vm.user.as_ref(), &Some(session.user()))
}

fn refused_password_hands_back<C: SessionSubject>(subject: &C) -> Result<(), String> {
    let session = signed_out(subject)?;
    let Err(failed) = subject.block_on(subject.sign_in_password(session, subject.bad_password()))
    else {
        return Err("a refused password signed in".to_owned());
    };
    expect_eq("failure", &failed.failure, &SessionFailure::BadCredentials)?;
    expect_eq(
        "state",
        &subject.session().snapshot().state,
        &SessionState::Failed(SessionFailure::BadCredentials),
    )?;
    subject
        .block_on(subject.sign_in_password(failed.session, subject.good_password()))
        .map(|_| ())
        .map_err(|again| {
            format!(
                "the session handed back could not sign in: {}",
                again.failure
            )
        })
}

fn sso_sign_in<C: SessionSubject>(subject: &C) -> Result<(), String> {
    let session = signed_out(subject)?;
    subject
        .block_on(subject.sign_in_sso(session, subject.sso()))
        .map_err(|failed| format!("single sign-on failed: {}", failed.failure))?;
    expect_eq(
        "state",
        &subject.session().snapshot().state,
        &SessionState::SignedIn,
    )
}

fn restore_after_sign_in<C: SessionSubject>(subject: &C) -> Result<(), String> {
    let first = signed_in(subject)?;
    let again = subject.restarted();
    let SessionSlot::SignedIn(restored) = again.block_on(again.restore(entry(&again)?)) else {
        return Err("the saved session was not restored".to_owned());
    };
    expect_eq("user", &restored.user().user_id, &first.user().user_id)
}

fn replace_never_signed_out<C: SessionSubject>(subject: &C) -> Result<(), String> {
    let session = signed_out(subject)?;
    let mut seen = Vec::new();
    let mut record = |step: &'static str| {
        seen.push((step, subject.session().snapshot().state.clone()));
    };
    let first = subject.sign_in_sso(session, subject.sso());
    record("first sign-in started");
    subject.replace_sign_in();
    record("replace asked");
    let Err(failed) = subject.block_on(first) else {
        return Err("the replaced sign-in still signed in".to_owned());
    };
    record("first sign-in ended");
    expect_eq("failure", &failed.failure, &SessionFailure::Cancelled)?;
    let second = subject.sign_in_sso(failed.session, subject.sso());
    record("second sign-in started");
    subject
        .block_on(second)
        .map_err(|failed| format!("the replacing sign-in failed: {}", failed.failure))?;
    record("second sign-in ended");
    match seen
        .iter()
        .find(|(_, state)| *state == SessionState::SignedOut)
    {
        Some((step, _)) => Err(format!("the state was SignedOut after: {step}")),
        None => Ok(()),
    }
}

fn sign_out<C: SessionSubject>(subject: &C) -> Result<(), String> {
    let session = signed_in(subject)?;
    let done = subject.block_on(subject.sign_out(session));
    expect_eq("failure", &done.failure, &None)?;
    expect_eq(
        "state",
        &subject.session().snapshot().state,
        &SessionState::SignedOut,
    )?;
    expect_eq("user", &subject.session().snapshot().user, &None)?;
    match subject.block_on(subject.restore(done.session)) {
        SessionSlot::SignedOut(_) => Ok(()),
        SessionSlot::SignedIn(_) => Err("a signed-out core still restored a session".to_owned()),
    }
}
