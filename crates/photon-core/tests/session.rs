//! Signing in and out through `SessionApi`, with no Bevy and no network: the contract suite
//! over the fake port, what the failures say, and one span per method.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

use std::future::Future;
use std::pin::pin;
use std::sync::{Mutex, PoisonError};
use std::task::{Context, Poll, Waker};

use photon_client::fake::FakeClient;
use photon_platform::BoxFuture;
use photon_api::Observable;
use photon_api::contract::session::{SessionSubject, session_contract};
use photon_api::session::{
    Password, PasswordSignIn, Session, SessionApi, SessionFailure, SessionPoll, SessionSlot,
    SessionState, SessionVm, SignInFailed, SignedIn, SignedOut, SignedOutAgain, SsoSignIn,
};
use photon_core::client_port::{AccountInfo, ClientPortError, SessionPort};
use photon_core::{Core, FakeCore, FakePort};

const USER: &str = "alice";
const SECRET: &str = "correct horse battery staple";

fn block_on<T>(future: impl Future<Output = T>) -> T {
    let mut future = pin!(future);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
        std::thread::yield_now();
    }
}

fn sign_in(user: &str, password: &str) -> PasswordSignIn {
    PasswordSignIn {
        homeserver: "example.org".to_owned(),
        username: user.to_owned(),
        password: Password::new(password.to_owned()),
    }
}

fn fake_client() -> FakeClient {
    FakeClient::new().with_account(USER, SECRET)
}

fn fake_core(client: &FakeClient) -> (FakeCore, Session<SignedOut>) {
    Core::new(FakePort::new(client.clone()))
}

/// The core under the contract, with the entry token it has not handed out yet.
struct Fake {
    core: FakeCore,
    client: FakeClient,
    entry: Mutex<Option<Session<SignedOut>>>,
}

impl Fake {
    fn over(client: &FakeClient) -> Self {
        let (core, entry) = fake_core(client);
        Self {
            core,
            client: client.clone(),
            entry: Mutex::new(Some(entry)),
        }
    }
}

impl SessionApi for Fake {
    fn session(&self) -> &Observable<SessionVm> {
        self.core.session()
    }

    fn restore(&self, session: Session<SignedOut>) -> photon_api::session::BoxFuture<SessionSlot> {
        self.core.restore(session)
    }

    fn sign_in_password(
        &self,
        session: Session<SignedOut>,
        request: PasswordSignIn,
    ) -> photon_api::session::BoxFuture<Result<Session<SignedIn>, SignInFailed>> {
        self.core.sign_in_password(session, request)
    }

    fn sign_in_sso(
        &self,
        session: Session<SignedOut>,
        request: SsoSignIn,
    ) -> photon_api::session::BoxFuture<Result<Session<SignedIn>, SignInFailed>> {
        self.core.sign_in_sso(session, request)
    }

    fn cancel_sign_in(&self) {
        self.core.cancel_sign_in();
    }

    fn replace_sign_in(&self) {
        self.core.replace_sign_in();
    }

    fn sign_out(
        &self,
        session: Session<SignedIn>,
    ) -> photon_api::session::BoxFuture<SignedOutAgain> {
        self.core.sign_out(session)
    }

    fn poll_session_ended(&self, session: Session<SignedIn>) -> SessionPoll {
        self.core.poll_session_ended(session)
    }

    fn sign_out_card(&self) -> &Observable<Option<photon_api::session::SignOutVm>> {
        self.core.sign_out_card()
    }

    fn ask_sign_out(&self) {
        self.core.ask_sign_out();
    }

    fn keep_session(&self) {
        self.core.keep_session();
    }

    fn confirm_sign_out(&self, now: std::time::Duration) -> photon_api::session::SignOutStep {
        self.core.confirm_sign_out(now)
    }

    fn poll_sign_out(&self, now: std::time::Duration) -> photon_api::session::SignOutStep {
        self.core.poll_sign_out(now)
    }
}

impl SessionSubject for Fake {
    fn entry(&self) -> Option<Session<SignedOut>> {
        self.entry
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    fn restarted(&self) -> Self {
        Self::over(&self.client)
    }

    fn block_on<T>(&self, future: photon_api::session::BoxFuture<T>) -> T {
        block_on(future)
    }

    fn good_password(&self) -> PasswordSignIn {
        sign_in(USER, SECRET)
    }

    fn bad_password(&self) -> PasswordSignIn {
        sign_in(USER, "not the password")
    }

    fn sso(&self) -> SsoSignIn {
        SsoSignIn {
            homeserver: "example.org".to_owned(),
            create_account: false,
        }
    }
}

#[test]
fn the_fake_core_passes_the_session_contract() {
    let result = session_contract(|| Fake::over(&fake_client()));
    assert!(
        result.is_ok(),
        "{}",
        result.err().map(|f| f.to_string()).unwrap_or_default()
    );
}

fn signed_in(core: &FakeCore, entry: Session<SignedOut>) -> Session<SignedIn> {
    block_on(core.sign_in_password(entry, sign_in(USER, SECRET))).expect("the account signs in")
}

#[test]
fn a_gui_that_signs_in_before_it_restores_starts_signed_out() {
    let (core, entry) = fake_core(&fake_client());
    assert_eq!(core.session().snapshot().state, SessionState::SignedOut);
    let session = block_on(core.sign_in_password(entry, sign_in(USER, SECRET)))
        .expect("the account signs in");
    assert_eq!(session.user().user_id.as_str(), USER);
}

#[test]
fn a_failure_names_its_cause_and_shows_the_text_a_user_reads() {
    let (core, entry) = fake_core(&fake_client());
    let failed = block_on(core.sign_in_password(entry, sign_in(USER, "wrong")))
        .expect_err("a wrong password is refused");
    assert_eq!(failed.failure, SessionFailure::BadCredentials);
    assert_eq!(
        failed.failure.to_string(),
        ClientPortError::BadCredentials.to_string()
    );
}

#[test]
fn a_failing_client_is_shown_as_text_without_its_internals() {
    use photon_client::fake::Operation;

    let client = fake_client();
    client.fail_next(Operation::SignInPassword, "secret-internal-detail");
    let (core, entry) = fake_core(&client);
    let failed = block_on(core.sign_in_password(entry, sign_in(USER, SECRET)))
        .expect_err("a scripted failure fails");
    assert_eq!(
        failed.failure,
        SessionFailure::Failed {
            operation: "Signing in"
        }
    );
    assert_eq!(
        failed.failure.to_string(),
        "Signing in failed. The log has details."
    );
}

#[test]
fn a_failed_single_sign_on_hands_the_session_back_and_can_be_tried_again() {
    use photon_client::fake::Operation;

    let client = fake_client();
    client.fail_next(Operation::SignInOauth, "browser closed");
    let (core, entry) = fake_core(&client);
    let sso = || SsoSignIn {
        homeserver: "example.org".to_owned(),
        create_account: false,
    };
    let failed = block_on(core.sign_in_sso(entry, sso())).expect_err("a scripted failure fails");
    assert!(matches!(failed.failure, SessionFailure::Failed { .. }));
    assert_eq!(
        core.session().snapshot().state,
        SessionState::Failed(failed.failure)
    );
    block_on(core.sign_in_sso(failed.session, sso())).expect("the second attempt signs in");
}

#[test]
fn a_restore_that_fails_for_another_reason_is_shown() {
    use photon_client::fake::Operation;

    let client = fake_client();
    client.fail_next(Operation::Restore, "keyring locked");
    let (core, entry) = fake_core(&client);
    let SessionSlot::SignedOut(_) = block_on(core.restore(entry)) else {
        panic!("a failed restore signed in");
    };
    assert_eq!(
        core.session().snapshot().state,
        SessionState::Failed(SessionFailure::Failed {
            operation: "Restoring the session"
        })
    );
}

#[test]
fn a_failed_sign_out_still_leaves_nobody_signed_in() {
    use photon_client::fake::Operation;

    let client = fake_client();
    let (core, entry) = fake_core(&client);
    let session = signed_in(&core, entry);
    client.fail_next(Operation::SignOut, "the server is down");
    let done = block_on(core.sign_out(session));
    assert!(done.failure.is_some(), "the failure is reported");
    assert!(matches!(
        core.session().snapshot().state,
        SessionState::Failed(_)
    ));
    assert_eq!(core.session().snapshot().user, None);
}

#[test]
fn the_session_the_homeserver_ended_is_signed_out_with_its_reason() {
    let client = fake_client();
    let (core, entry) = fake_core(&client);
    let session = signed_in(&core, entry);

    let session = match core.poll_session_ended(session) {
        SessionPoll::Active(session) => session,
        SessionPoll::Ended(_) => panic!("the session was ended before the homeserver did"),
    };
    client.end_session();
    let SessionPoll::Ended(cleanup) = core.poll_session_ended(session) else {
        panic!("the homeserver ended the session and the core did not notice");
    };
    block_on(cleanup);
    assert_eq!(
        core.session().snapshot().state,
        SessionState::Failed(SessionFailure::SessionEnded)
    );
}

struct WaitsOnBrowser;

impl SessionPort for WaitsOnBrowser {
    fn sign_in_password(
        &self,
        _: PasswordSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        Box::pin(async { Err(ClientPortError::BadCredentials) })
    }

    fn sign_in_sso(
        &self,
        _: SsoSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        Box::pin(std::future::pending())
    }

    fn restore_session(&self) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        Box::pin(async { Err(ClientPortError::NoSavedSession) })
    }
}

#[test]
fn cancelling_a_single_sign_on_hands_the_session_back() {
    let (core, entry) = Core::new(WaitsOnBrowser);
    let SessionSlot::SignedOut(session) = block_on(core.restore(entry)) else {
        panic!("nothing is saved");
    };
    let mut attempt = core.sign_in_sso(
        session,
        SsoSignIn {
            homeserver: "example.org".to_owned(),
            create_account: false,
        },
    );
    let mut cx = Context::from_waker(Waker::noop());
    assert!(attempt.as_mut().poll(&mut cx).is_pending());
    assert_eq!(core.session().snapshot().state, SessionState::SigningIn);

    core.cancel_sign_in();
    let Poll::Ready(Err(failed)) = attempt.as_mut().poll(&mut cx) else {
        panic!("the cancelled attempt did not end");
    };
    assert_eq!(failed.failure, SessionFailure::Cancelled);
    assert_eq!(core.session().snapshot().state, SessionState::SignedOut);
}
