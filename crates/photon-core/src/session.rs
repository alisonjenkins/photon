//! Sign-in and the session's life, served through `SessionApi`.

use std::error::Error as _;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use futures_util::future::AbortHandle;
use photon_api::events::Event;
use photon_api::session::{
    Session, SessionFailure, SessionSlot, SessionState, SessionVm, SignInFailed, SignedIn,
    SignedOutAgain, SigningIn, UserSummary,
};
use photon_api::{Observable, UserId};
use photon_client::SignInRefusal;

use crate::client_port::{AccountInfo, ClientPortError};
use crate::events::Events;
use crate::playing::Playing;
use crate::request_ui_wake;
use crate::settings::sections::account::AccountPage;
use crate::sign_out::SignOutShared;

/// What the session service shares with the futures it hands out.
#[derive(Debug)]
pub struct SessionShared {
    vm: Observable<SessionVm>,
    /// The single sign-on attempt waiting on the browser, with the number that names it so a
    /// finished attempt never clears a newer one.
    sso: Mutex<Option<(u64, AbortHandle)>>,
    attempts: AtomicU64,
    /// The waiting attempt was stopped to make way for another sign-in, so its end must not
    /// show signed out.
    replacing: AtomicBool,
    events: Arc<Events>,
    account: Arc<AccountPage>,
    playing: Arc<Playing>,
    sign_out: Arc<SignOutShared>,
}

impl SessionShared {
    pub fn new(
        events: Arc<Events>,
        account: Arc<AccountPage>,
        playing: Arc<Playing>,
        sign_out: Arc<SignOutShared>,
    ) -> Self {
        Self {
            vm: Observable::new(SessionVm::default(), request_ui_wake),
            sso: Mutex::new(None),
            attempts: AtomicU64::new(0),
            replacing: AtomicBool::new(false),
            events,
            account,
            playing,
            sign_out,
        }
    }

    pub const fn vm(&self) -> &Observable<SessionVm> {
        &self.vm
    }

    pub fn show(&self, state: SessionState, user: Option<UserSummary>) {
        self.account.user(user.as_ref());
        self.playing.user(user.as_ref().map(|user| user.user_id.clone()));
        self.sign_out.session(&state);
        self.vm.publish(SessionVm { state, user });
    }

    /// Start a single sign-on attempt, named by the returned number.
    pub fn register_sso(&self, handle: AbortHandle) -> u64 {
        let id = self
            .attempts
            .fetch_add(1, Ordering::AcqRel)
            .saturating_add(1);
        *self.sso.lock().unwrap_or_else(PoisonError::into_inner) = Some((id, handle));
        id
    }

    pub fn finish_sso(&self, id: u64) {
        let mut slot = self.sso.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.as_ref().is_some_and(|(current, _)| *current == id) {
            *slot = None;
        }
    }

    pub fn cancel_sso(&self) {
        self.stop_sso(false);
    }

    pub fn replace_sso(&self) {
        self.stop_sso(true);
    }

    /// The attempt that is being given up makes way for another sign-in.
    pub fn make_way(&self) {
        self.replacing.store(true, Ordering::Release);
    }

    fn stop_sso(&self, replacing: bool) {
        let handle = self
            .sso
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some((_, handle)) = handle {
            self.replacing.store(replacing, Ordering::Release);
            handle.abort();
        }
    }

    fn signed_in(&self, signing: Session<SigningIn>, info: AccountInfo) -> Session<SignedIn> {
        tracing::info!(session_id = %info.session_id, "signed in");
        let user = UserSummary {
            user_id: UserId::new(info.user_id),
            session_id: info.session_id,
        };
        self.show(SessionState::SignedIn, Some(user.clone()));
        signing.succeeded(user)
    }

    pub fn sign_in_finished(
        &self,
        signing: Session<SigningIn>,
        result: Result<AccountInfo, ClientPortError>,
        operation: &'static str,
    ) -> Result<Session<SignedIn>, SignInFailed> {
        match result {
            Ok(info) => Ok(self.signed_in(signing, info)),
            Err(error) => {
                let failure = failure_of(&error, operation);
                tracing::warn!(%error, cause = ?error.source(), operation, "sign-in failed");
                self.show(SessionState::Failed(failure.clone()), None);
                self.events.push(Event::SignInFailed(failure.clone()));
                Err(SignInFailed {
                    session: signing.failed(),
                    failure,
                })
            }
        }
    }

    pub fn signed_out(
        &self,
        session: Session<SignedIn>,
        result: Result<(), ClientPortError>,
    ) -> SignedOutAgain {
        // The device forgets the session either way; a failure is only reported.
        let failure = result.err().map(|error| {
            tracing::warn!(%error, cause = ?error.source(), "sign-out failed");
            failure_of(&error, "Signing out")
        });
        let state = failure
            .clone()
            .map_or(SessionState::SignedOut, SessionState::Failed);
        self.show(state, None);
        SignedOutAgain {
            session: session.left(),
            failure,
        }
    }

    pub fn ended(&self) {
        self.show(SessionState::Failed(SessionFailure::SessionEnded), None);
    }

    pub fn cancelled(&self, signing: Session<SigningIn>) -> SignInFailed {
        tracing::info!("sign-in cancelled while waiting on the browser or a phone");
        if !self.replacing.swap(false, Ordering::AcqRel) {
            self.show(SessionState::SignedOut, None);
        }
        SignInFailed {
            session: signing.failed(),
            failure: SessionFailure::Cancelled,
        }
    }

    pub fn restored(
        &self,
        signing: Session<SigningIn>,
        result: Result<AccountInfo, ClientPortError>,
    ) -> SessionSlot {
        match result {
            Ok(info) => SessionSlot::SignedIn(self.signed_in(signing, info)),
            Err(ClientPortError::NoSavedSession) => {
                tracing::info!("no saved session; waiting for a sign-in");
                self.show(SessionState::SignedOut, None);
                SessionSlot::SignedOut(signing.failed())
            }
            Err(error) => match self.sign_in_finished(signing, Err(error), "Restoring the session")
            {
                Ok(session) => SessionSlot::SignedIn(session),
                Err(failed) => SessionSlot::SignedOut(failed.session),
            },
        }
    }
}

/// Name the homeserver's `refusal` of a sign-in for a GUI.
fn refused(homeserver: &str, refusal: SignInRefusal) -> SessionFailure {
    let homeserver = homeserver.to_owned();
    match refusal {
        SignInRefusal::AccountClosed => SessionFailure::AccountClosed,
        SignInRefusal::AccountLocked => SessionFailure::AccountLocked { homeserver },
        SignInRefusal::Declined => SessionFailure::Cancelled,
        SignInRefusal::NoConnection => SessionFailure::NoConnection { homeserver },
        SignInRefusal::PasswordNotOffered => SessionFailure::PasswordNotOffered { homeserver },
        SignInRefusal::ServerTrouble => SessionFailure::ServerTrouble { homeserver },
        SignInRefusal::Slow => SessionFailure::Slow { homeserver },
        SignInRefusal::SsoNotOffered => SessionFailure::SsoNotOffered { homeserver },
        SignInRefusal::TooManyAttempts { wait } => {
            SessionFailure::TooManyAttempts { homeserver, wait }
        }
        _ => SessionFailure::Homeserver { homeserver },
    }
}

/// Name the cause of `error` for a GUI. `operation` stands for the causes with no name of
/// their own.
fn failure_of(error: &ClientPortError, operation: &'static str) -> SessionFailure {
    match error {
        ClientPortError::BadCredentials => SessionFailure::BadCredentials,
        ClientPortError::Homeserver { homeserver, .. } => SessionFailure::Homeserver {
            homeserver: homeserver.clone(),
        },
        ClientPortError::HomeserverCertificate {
            homeserver,
            problem,
            ..
        } => SessionFailure::HomeserverCertificate {
            homeserver: homeserver.clone(),
            problem: problem.to_string(),
        },
        ClientPortError::Proxy { reason, .. } => SessionFailure::Proxy {
            reason: reason.clone(),
        },
        ClientPortError::HomeserverThroughProxy {
            homeserver, proxy, ..
        } => SessionFailure::HomeserverThroughProxy {
            homeserver: homeserver.clone(),
            proxy: proxy.clone(),
        },
        ClientPortError::SignInRefused {
            homeserver,
            refusal,
            ..
        } => refused(homeserver, *refusal),
        ClientPortError::SsoUnavailable => SessionFailure::SsoUnavailable,
        ClientPortError::BrowserNotOpened => SessionFailure::BrowserNotOpened,
        ClientPortError::SsoTimedOut => SessionFailure::SsoTimedOut,
        ClientPortError::SsoCancelled => SessionFailure::Cancelled,
        ClientPortError::Phone(failure) => SessionFailure::Phone(*failure),
        ClientPortError::NoSavedSession => SessionFailure::NoSavedSession,
        ClientPortError::SecretStore { .. } => SessionFailure::SecretStore,
        ClientPortError::SessionEnded => SessionFailure::SessionEnded,
        ClientPortError::Failed { operation, .. } | ClientPortError::Unsupported { operation } => {
            SessionFailure::Failed { operation }
        }
        _ => SessionFailure::Failed { operation },
    }
}
