//! Signing in and out through `SessionApi`, with no Bevy and no network: the contract suite
//! over the fake port, what the failures say, and one span per method.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use elementium_client::fake::FakeClient;
use elementium_observability_test::LogCapture;
use elementium_platform::BoxFuture;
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

fn fake_core(client: &FakeClient) -> FakeCore {
    Core::new(FakePort::new(client.clone()))
}

struct Fake(FakeCore);

impl SessionApi for Fake {
    fn session(&self) -> &Observable<SessionVm> {
        self.0.session()
    }

    fn restore(&self) -> photon_api::session::BoxFuture<SessionSlot> {
        self.0.restore()
    }

    fn sign_in_password(
        &self,
        session: Session<SignedOut>,
        request: PasswordSignIn,
    ) -> photon_api::session::BoxFuture<Result<Session<SignedIn>, SignInFailed>> {
        self.0.sign_in_password(session, request)
    }

    fn sign_in_sso(
        &self,
        session: Session<SignedOut>,
        request: SsoSignIn,
    ) -> photon_api::session::BoxFuture<Result<Session<SignedIn>, SignInFailed>> {
        self.0.sign_in_sso(session, request)
    }

    fn cancel_sign_in(&self) {
        self.0.cancel_sign_in();
    }

    fn sign_out(
        &self,
        session: Session<SignedIn>,
    ) -> photon_api::session::BoxFuture<SignedOutAgain> {
        self.0.sign_out(session)
    }

    fn poll_session_ended(&self, session: Session<SignedIn>) -> SessionPoll {
        self.0.poll_session_ended(session)
    }
}

impl SessionSubject for Fake {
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
        }
    }
}

#[test]
fn the_fake_core_passes_the_session_contract() {
    let result = session_contract(|| Fake(fake_core(&fake_client())));
    assert!(
        result.is_ok(),
        "{}",
        result.err().map(|f| f.to_string()).unwrap_or_default()
    );
}

fn signed_out(core: &FakeCore) -> Session<SignedOut> {
    match block_on(core.restore()) {
        SessionSlot::SignedOut(session) => session,
        SessionSlot::SignedIn(_) => panic!("a fresh core restored a session"),
    }
}

fn signed_in(core: &FakeCore) -> Session<SignedIn> {
    block_on(core.sign_in_password(signed_out(core), sign_in(USER, SECRET)))
        .expect("the account signs in")
}

#[test]
fn a_failure_names_its_cause_and_shows_the_text_a_user_reads() {
    let core = fake_core(&fake_client());
    let failed = block_on(core.sign_in_password(signed_out(&core), sign_in(USER, "wrong")))
        .expect_err("a wrong password is refused");
    assert_eq!(failed.failure, SessionFailure::BadCredentials);
    assert_eq!(
        failed.failure.to_string(),
        ClientPortError::BadCredentials.to_string()
    );
}

#[test]
fn a_scripted_failure_is_not_a_string_either() {
    use elementium_client::fake::Operation;

    let client = fake_client();
    client.fail_next(Operation::SignInPassword, "the server is down");
    let core = fake_core(&client);
    let failed = block_on(core.sign_in_password(signed_out(&core), sign_in(USER, SECRET)))
        .expect_err("a scripted failure fails");
    assert!(
        matches!(
            failed.failure,
            SessionFailure::Failed { .. } | SessionFailure::Homeserver { .. }
        ),
        "{:?}",
        failed.failure
    );
}

#[test]
fn a_failed_sign_out_still_leaves_nobody_signed_in() {
    use elementium_client::fake::Operation;

    let client = fake_client();
    let core = fake_core(&client);
    let session = signed_in(&core);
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
    let core = fake_core(&client);
    let session = signed_in(&core);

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

#[test]
fn the_password_is_in_no_debug_output_and_no_log() {
    let capture = LogCapture::new();
    let client = fake_client();
    let core = fake_core(&client);
    let request = sign_in(USER, "hunter2-the-secret");
    assert!(!format!("{request:?}").contains("hunter2"));

    capture.run(|| {
        let session = signed_out(&core);
        let _ = block_on(core.sign_in_password(session, request));
    });
    for event in capture.events() {
        assert!(!format!("{event:?}").contains("hunter2"), "{event:?}");
    }
    for span in capture.spans() {
        assert!(!format!("{span:?}").contains("hunter2"), "{span:?}");
    }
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
    let core = Core::new(WaitsOnBrowser);
    let SessionSlot::SignedOut(session) = block_on(core.restore()) else {
        panic!("nothing is saved");
    };
    let mut attempt = core.sign_in_sso(
        session,
        SsoSignIn {
            homeserver: "example.org".to_owned(),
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

#[test]
fn every_method_runs_in_its_own_span() {
    let capture = LogCapture::new();
    let client = fake_client();
    let core = fake_core(&client);
    capture.run(|| {
        let session = signed_out(&core);
        let session = block_on(core.sign_in_password(session, sign_in(USER, SECRET)))
            .expect("the account signs in");
        let session = block_on(core.sign_out(session)).session;
        let session = block_on(core.sign_in_sso(
            session,
            SsoSignIn {
                homeserver: "example.org".to_owned(),
            },
        ))
        .expect("single sign-on signs in");
        client.end_session();
        let SessionPoll::Ended(cleanup) = core.poll_session_ended(session) else {
            panic!("the session did not end");
        };
        block_on(cleanup);
    });
    for name in [
        "session.restore",
        "session.sign_in_password",
        "session.sign_in_sso",
        "session.sign_out",
        "session.end",
    ] {
        assert!(
            capture.find_span(name).is_some(),
            "no {name} span: {:?}",
            capture.spans()
        );
    }
}
