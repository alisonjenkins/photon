//! Each sign-in error the port can report reaches the GUI as its own failure, not as the
//! generic "failed" text, through `SessionApi::sign_in_password`. No network: the port refuses.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_platform::BoxFuture;
use photon_api::session::{Password, PasswordSignIn, SessionApi, SessionFailure, SsoSignIn};
use photon_core::Core;
use photon_core::client_port::{AccountInfo, ClientPortError, SessionPort};
use photon_client::SignInRefusal;
use support::block_on;

/// A port whose every sign-in is refused with the error the test names.
struct Refuses(fn() -> ClientPortError);

impl SessionPort for Refuses {
    fn sign_in_password(
        &self,
        _: PasswordSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        let error = (self.0)();
        Box::pin(async move { Err(error) })
    }

    fn sign_in_sso(
        &self,
        _: SsoSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        Box::pin(async { Err(ClientPortError::BadCredentials) })
    }

    fn restore_session(&self) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        Box::pin(async { Err(ClientPortError::NoSavedSession) })
    }
}

fn refused_as(error: fn() -> ClientPortError) -> SessionFailure {
    let (core, entry) = Core::new(Refuses(error));
    let sign_in = PasswordSignIn {
        homeserver: "example.org".to_owned(),
        username: "@alice:example.org".to_owned(),
        password: Password::new("not-a-real-secret".to_owned()),
    };
    block_on(core.sign_in_password(entry, sign_in))
        .expect_err("the port refuses the sign-in")
        .failure
}

#[test]
fn an_unreachable_homeserver_names_the_homeserver() {
    let failure = refused_as(|| ClientPortError::Homeserver {
        homeserver: "example.org".to_owned(),
        source: "no route to host".into(),
    });
    assert_eq!(
        failure,
        SessionFailure::Homeserver {
            homeserver: "example.org".to_owned()
        }
    );
}

#[test]
fn single_sign_on_being_unavailable_is_its_own_failure() {
    assert_eq!(
        refused_as(|| ClientPortError::SsoUnavailable),
        SessionFailure::SsoUnavailable
    );
}

#[test]
fn a_browser_that_will_not_open_is_its_own_failure() {
    assert_eq!(
        refused_as(|| ClientPortError::BrowserNotOpened),
        SessionFailure::BrowserNotOpened
    );
}

#[test]
fn a_browser_sign_in_that_times_out_is_its_own_failure() {
    assert_eq!(
        refused_as(|| ClientPortError::SsoTimedOut),
        SessionFailure::SsoTimedOut
    );
}

#[test]
fn no_saved_session_is_its_own_failure() {
    assert_eq!(
        refused_as(|| ClientPortError::NoSavedSession),
        SessionFailure::NoSavedSession
    );
}

#[test]
fn a_locked_keyring_is_its_own_failure() {
    assert_eq!(
        refused_as(|| ClientPortError::SecretStore {
            source: "keyring locked".into(),
        }),
        SessionFailure::SecretStore
    );
}

#[test]
fn a_session_that_ended_is_its_own_failure() {
    assert_eq!(
        refused_as(|| ClientPortError::SessionEnded),
        SessionFailure::SessionEnded
    );
}

#[test]
fn a_failed_step_keeps_the_operation_the_port_named() {
    assert_eq!(
        refused_as(|| ClientPortError::Failed {
            operation: "Scripted step",
            source: "boom".into(),
        }),
        SessionFailure::Failed {
            operation: "Scripted step"
        }
    );
}

#[test]
fn an_unsupported_step_keeps_the_operation_the_port_named() {
    assert_eq!(
        refused_as(|| ClientPortError::Unsupported {
            operation: "Scripted step",
        }),
        SessionFailure::Failed {
            operation: "Scripted step"
        }
    );
}

#[test]
fn a_closed_sign_in_window_reads_as_cancelled() {
    assert_eq!(
        refused_as(|| ClientPortError::SsoCancelled),
        SessionFailure::Cancelled
    );
}

#[test]
fn an_unusable_proxy_says_why_nothing_was_sent() {
    let failure = refused_as(|| ClientPortError::Proxy {
        reason: "no proxy address is entered".to_owned(),
        source: "unset".into(),
    });
    assert_eq!(
        failure.to_string(),
        "Photon did not connect, because no proxy address is entered. Check Settings, then Network."
    );
}

#[test]
fn a_homeserver_not_reached_through_a_proxy_names_both() {
    let failure = refused_as(|| ClientPortError::HomeserverThroughProxy {
        homeserver: "example.org".to_owned(),
        proxy: "the proxy socks5h://127.0.0.1:9050".to_owned(),
        source: "connection refused".into(),
    });
    assert_eq!(
        failure.to_string(),
        "Could not reach a Matrix server at example.org through the proxy \
         socks5h://127.0.0.1:9050. Check that the proxy is running, and both addresses."
    );
}

#[test]
fn a_homeserver_that_names_its_reason_is_quoted_on_it() {
    let homeserver = || "example.org".to_owned();
    let wait = Some(std::time::Duration::from_mins(5));
    let named: [(fn() -> ClientPortError, SessionFailure); 9] = [
        (
            || refusal(SignInRefusal::AccountClosed),
            SessionFailure::AccountClosed,
        ),
        (
            || refusal(SignInRefusal::AccountLocked),
            SessionFailure::AccountLocked {
                homeserver: homeserver(),
            },
        ),
        (
            || refusal(SignInRefusal::Declined),
            SessionFailure::Cancelled,
        ),
        (
            || refusal(SignInRefusal::NoConnection),
            SessionFailure::NoConnection {
                homeserver: homeserver(),
            },
        ),
        (
            || refusal(SignInRefusal::PasswordNotOffered),
            SessionFailure::PasswordNotOffered {
                homeserver: homeserver(),
            },
        ),
        (
            || refusal(SignInRefusal::ServerTrouble),
            SessionFailure::ServerTrouble {
                homeserver: homeserver(),
            },
        ),
        (
            || refusal(SignInRefusal::Slow),
            SessionFailure::Slow {
                homeserver: homeserver(),
            },
        ),
        (
            || refusal(SignInRefusal::SsoNotOffered),
            SessionFailure::SsoNotOffered {
                homeserver: homeserver(),
            },
        ),
        (
            || {
                refusal(SignInRefusal::TooManyAttempts {
                    wait: Some(std::time::Duration::from_mins(5)),
                })
            },
            SessionFailure::TooManyAttempts {
                homeserver: homeserver(),
                wait,
            },
        ),
    ];
    for (error, failure) in named {
        assert_eq!(refused_as(error), failure);
    }
}

fn refusal(refusal: SignInRefusal) -> ClientPortError {
    ClientPortError::SignInRefused {
        homeserver: "example.org".to_owned(),
        refusal,
        source: "the server said so".into(),
    }
}
