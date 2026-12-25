//! Sign-in and session (spec 016 step 5).
//!
//! A GUI holds a [`SessionSlot`]: the session in the state it is in. Each transition takes
//! the session by value and hands one back, so a GUI cannot sign in twice at once or act on
//! a session it has left. The one signed-out session a GUI ever gets is the one the core
//! returns when it is built. Only the core builds a session; the constructors are behind
//! feature `implementor`.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use photon_text::tr;
use photon_text::trn;

use photon_types::observability::CorrelationId;
use zeroize::Zeroizing;

use crate::phone_sign_in::PhoneSignInFailure;
use crate::{Observable, UserId};

/// A boxed future the GUI runs on its own executor. `Send` except in the browser, where
/// nothing is.
#[cfg(not(target_arch = "wasm32"))]
pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;
/// A boxed future the GUI runs on its own executor.
#[cfg(target_arch = "wasm32")]
pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + 'static>>;

/// A password the user typed. Zeroed when dropped; `Debug` hides it; not `Clone`.
pub struct Password(Zeroizing<String>);

impl Password {
    #[must_use]
    pub fn new(text: String) -> Self {
        Self(Zeroizing::new(text))
    }

    /// The text, for the one call that hands it to the client.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password(<redacted>)")
    }
}

/// What the sign-in panel hands over. `Debug` hides the password.
#[derive(Debug)]
pub struct PasswordSignIn {
    pub homeserver: String,
    pub username: String,
    pub password: Password,
}

/// What the sign-in panel hands over for single sign-on: only the server, since the
/// credentials are typed into the identity provider's own page in the user's browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SsoSignIn {
    pub homeserver: String,
    /// Make a new account on that page, rather than sign in to one.
    pub create_account: bool,
}

/// The signed-in account, as a GUI shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSummary {
    pub user_id: UserId,
    /// Random per session; every span of the session carries it.
    pub session_id: CorrelationId,
}

/// Why signing in, restoring or signing out failed, in a form a GUI can match on. The
/// `Display` text is what to show the user; the cause is in the core's log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionFailure {
    /// The account was closed, by its owner or an administrator.
    AccountClosed,
    /// An administrator of `homeserver` locked the account.
    AccountLocked {
        homeserver: String,
    },
    BadCredentials,
    Homeserver {
        homeserver: String,
    },
    /// Something answered, but its certificate is not one Photon trusts.
    HomeserverCertificate {
        homeserver: String,
        /// What is wrong with it and what to do, to follow "because".
        problem: String,
    },
    /// The network settings cannot be used, so nothing was sent.
    Proxy {
        reason: String,
    },
    HomeserverThroughProxy {
        homeserver: String,
        /// The proxy as shown, without its password.
        proxy: String,
    },
    /// Nothing answered at `homeserver`, or the connection broke.
    NoConnection {
        homeserver: String,
    },
    /// `homeserver` takes no passwords.
    PasswordNotOffered {
        homeserver: String,
    },
    /// `homeserver` answered that it has a problem of its own.
    ServerTrouble {
        homeserver: String,
    },
    /// `homeserver` did not finish the sign-in in time.
    Slow {
        homeserver: String,
    },
    /// `homeserver` has no single sign-on.
    SsoNotOffered {
        homeserver: String,
    },
    /// `homeserver` accepts no more attempts until `wait` has passed, when it says how long.
    TooManyAttempts {
        homeserver: String,
        wait: Option<Duration>,
    },
    SsoUnavailable,
    BrowserNotOpened,
    SsoTimedOut,
    /// A phone did not sign this window in.
    Phone(PhoneSignInFailure),
    NoSavedSession,
    SecretStore,
    SessionEnded,
    /// The attempt was cancelled with [`SessionApi::cancel_sign_in`].
    Cancelled,
    Failed {
        operation: &'static str,
    },
}

impl fmt::Display for SessionFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AccountClosed => f.write_str(
                tr!("This account has been closed. It can no longer be signed in to."),
            ),
            Self::AccountLocked { homeserver } => write!(
                f,
                "{}", tr!("This account is locked. Ask the people who run {homeserver} about it.", homeserver = homeserver)
            ),
            Self::BadCredentials => f.write_str(tr!("The username or password is wrong.")),
            Self::Homeserver { homeserver } => write!(
                f,
                "{}", tr!("Could not reach a Matrix server at {homeserver}. Check the address.", homeserver = homeserver)
            ),
            Self::HomeserverCertificate {
                homeserver,
                problem,
            } => write!(
                f,
                "{}", tr!("Photon did not connect to {homeserver}, because {problem}.", homeserver = homeserver, problem = problem)
            ),
            Self::Proxy { reason } => write!(
                f,
                "{}", tr!("Photon did not connect, because {reason}. Check Settings, then Network.", reason = reason)
            ),
            Self::HomeserverThroughProxy { homeserver, proxy } => write!(
                f,
                "{}", tr!("Could not reach a Matrix server at {homeserver} through {proxy}. Check that the proxy is running, and both addresses.", homeserver = homeserver, proxy = proxy)
            ),
            Self::NoConnection { homeserver } => write!(
                f,
                "{}", tr!("Could not connect to {homeserver}. Check your internet connection and the address.", homeserver = homeserver)
            ),
            Self::PasswordNotOffered { homeserver } => write!(
                f,
                "{}", tr!("{homeserver} does not take passwords. Use single sign-on instead.", homeserver = homeserver)
            ),
            Self::ServerTrouble { homeserver } => write!(
                f,
                "{}", tr!("{homeserver} has a problem of its own right now. Your details may be right. Try again later.", homeserver = homeserver)
            ),
            Self::Slow { homeserver } => write!(
                f,
                "{}", tr!("{homeserver} did not finish the sign-in. It may be busy, or want you to wait after too many attempts. Try again in a few minutes.", homeserver = homeserver)
            ),
            Self::SsoNotOffered { homeserver } => write!(
                f,
                "{}", tr!("{homeserver} has no single sign-on that Photon can use. Sign in with your password.", homeserver = homeserver)
            ),
            Self::TooManyAttempts { homeserver, wait } => write!(
                f,
                "{}",
                tr!(
                    "Too many attempts. {homeserver} asks you to wait {time} before you try again.",
                    homeserver = homeserver,
                    time = in_words(*wait)
                )
            ),
            Self::SsoUnavailable => f.write_str(
                tr!("Single sign-on is not available in this build. Sign in with your password."),
            ),
            Self::BrowserNotOpened => f.write_str(
                tr!("Your web browser could not be opened. Open the sign-in page yourself and try again."),
            ),
            Self::SsoTimedOut => {
                f.write_str(tr!("The sign-in in your browser did not finish in time. Try again."))
            }
            Self::Phone(failure) => failure.fmt(f),
            Self::NoSavedSession => {
                f.write_str(tr!("There is no saved session. Sign in with your password."))
            }
            Self::SecretStore => f.write_str(
                tr!("Photon could not use the system keyring for your saved session. Check that the keyring is unlocked, then try again."),
            ),
            Self::SessionEnded => f.write_str(tr!("Your session has ended. Sign in again.")),
            Self::Cancelled => f.write_str(tr!("The sign-in was cancelled.")),
            Self::Failed { operation } => write!(
                f,
                "{}",
                tr!("{operation} failed. The log has details.", operation = tr(operation))
            ),
        }
    }
}

/// `wait` in words, rounded up so that nobody is told to try too soon.
fn in_words(wait: Option<Duration>) -> String {
    let seconds = wait.map_or(0, |wait| {
        wait.as_secs()
            .saturating_add(u64::from(wait.subsec_nanos() > 0))
    });
    match seconds {
        0 => tr!("a while").to_owned(),
        1..=59 => trn!(seconds, tr!("1 second"), "{n} seconds"),
        _ => trn!(seconds.div_ceil(60), tr!("1 minute"), "{n} minutes"),
    }
}

impl std::error::Error for SessionFailure {}

/// Where the session stands, as the GUI draws it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SessionState {
    #[default]
    SignedOut,
    SigningIn,
    SignedIn,
    /// Signing out is under way; nothing may sign in until it ends.
    SigningOut,
    /// Nobody is signed in, and the latest attempt failed.
    Failed(SessionFailure),
}

/// What the core publishes about the session.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SessionVm {
    pub state: SessionState,
    /// The account, while [`SessionState::SignedIn`].
    pub user: Option<UserSummary>,
}

/// Typestate: nobody is signed in.
#[derive(Debug)]
pub struct SignedOut(());
/// Typestate: a sign-in or restore is running.
#[derive(Debug)]
pub struct SigningIn(());
/// Typestate: an account is signed in.
#[derive(Debug)]
pub struct SignedIn(UserSummary);

/// The session in state `S`. Not `Clone`: it has one owner.
#[derive(Debug)]
pub struct Session<S>(S);

impl Session<SignedIn> {
    #[must_use]
    pub const fn user(&self) -> &UserSummary {
        &self.0.0
    }
}

#[cfg(any(test, feature = "implementor"))]
impl Session<SignedOut> {
    #[must_use]
    pub const fn signed_out() -> Self {
        Self(SignedOut(()))
    }

    #[must_use]
    pub const fn begin(self) -> Session<SigningIn> {
        Session(SigningIn(()))
    }
}

#[cfg(any(test, feature = "implementor"))]
impl Session<SigningIn> {
    #[must_use]
    pub const fn succeeded(self, user: UserSummary) -> Session<SignedIn> {
        Session(SignedIn(user))
    }

    #[must_use]
    pub const fn failed(self) -> Session<SignedOut> {
        Session::signed_out()
    }
}

#[cfg(any(test, feature = "implementor"))]
impl Session<SignedIn> {
    #[must_use]
    pub fn left(self) -> Session<SignedOut> {
        Session::signed_out()
    }
}

/// The session in whichever resting state it is in. A GUI holds one.
#[derive(Debug)]
pub enum SessionSlot {
    SignedOut(Session<SignedOut>),
    SignedIn(Session<SignedIn>),
}

/// A sign-in that did not succeed: the signed-out session comes back with the cause.
#[derive(Debug)]
pub struct SignInFailed {
    pub session: Session<SignedOut>,
    pub failure: SessionFailure,
}

/// A sign-out that ended. The device forgets the account either way; `failure` says what
/// could not be cleared.
#[derive(Debug)]
pub struct SignedOutAgain {
    pub session: Session<SignedOut>,
    pub failure: Option<SessionFailure>,
}

/// What [`SessionApi::poll_session_ended`] found.
pub enum SessionPoll {
    /// The session is still good.
    Active(Session<SignedIn>),
    /// The homeserver ended it; the future clears what was saved and gives back the
    /// signed-out session.
    Ended(BoxFuture<Session<SignedOut>>),
}

/// Where the sign-out card stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SignOutStage {
    /// Asking the user; nothing has been decided, and they can still keep the session.
    #[default]
    Asking,
    /// The user said yes; waiting for the call to end first, so the others see them go.
    LeavingCall,
    /// The sign-out has been handed to the frontend to send.
    SigningOut,
}

/// The sign-out card, while it is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SignOutVm {
    pub stage: SignOutStage,
    /// Signing out loses this device's encrypted history: recovery is not set up, or the
    /// keys are not backed up, or that is not known yet. The card warns about it.
    pub loses_history: bool,
}

/// What a frontend does next for a sign-out the user said yes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignOutStep {
    /// Nothing: no sign-out was asked for, or it was already handed over.
    Idle,
    /// Leave the call, then poll until it has ended.
    LeaveCall,
    /// The call has not ended; poll again after this much more time.
    Wait(Duration),
    /// Sign out now, with [`SessionApi::sign_out`].
    SignOut,
}

/// Signing in and out, and the session's life.
pub trait SessionApi: Sized {
    fn session(&self) -> &Observable<SessionVm>;

    /// Sign in again from the saved session. With none saved the session comes back signed
    /// out and the view-model says so without a failure.
    fn restore(&self, session: Session<SignedOut>) -> BoxFuture<SessionSlot>;

    fn sign_in_password(
        &self,
        session: Session<SignedOut>,
        request: PasswordSignIn,
    ) -> BoxFuture<Result<Session<SignedIn>, SignInFailed>>;

    /// Sign in through the homeserver's single sign-on, in the user's browser.
    fn sign_in_sso(
        &self,
        session: Session<SignedOut>,
        request: SsoSignIn,
    ) -> BoxFuture<Result<Session<SignedIn>, SignInFailed>>;

    /// Stop a sign-in that waits on the browser or a phone. Its future then resolves with
    /// [`SessionFailure::Cancelled`]. Does nothing when none is waiting.
    fn cancel_sign_in(&self);

    /// Stop a sign-in that waits on the browser or a phone because another sign-in starts at
    /// once. Its future resolves with [`SessionFailure::Cancelled`] and the view-model
    /// stays [`SessionState::SigningIn`], never showing signed out in between. The caller
    /// then starts the next sign-in with the session it gets back. Does nothing when none
    /// is waiting.
    fn replace_sign_in(&self);

    fn sign_out(&self, session: Session<SignedIn>) -> BoxFuture<SignedOutAgain>;

    /// Check whether the homeserver has ended the session. Never blocks.
    fn poll_session_ended(&self, session: Session<SignedIn>) -> SessionPoll;

    /// The sign-out card: `None` while it is closed. It closes by itself once the session
    /// has ended or another sign-in starts.
    fn sign_out_card(&self) -> &Observable<Option<SignOutVm>>;

    /// Open the sign-out card, asking. Ignored unless signed in, or while it is open.
    fn ask_sign_out(&self);

    /// Close the card and keep the session. Ignored once the user has said yes, so a
    /// sign-out under way cannot be taken back half done.
    fn keep_session(&self);

    /// The user said yes at `now`: leave a held call first, else sign out at once. Ignored
    /// unless the card is asking, so a second yes starts nothing twice.
    ///
    /// `now` is time since any fixed start the frontend picks, the same for every call.
    fn confirm_sign_out(&self, now: Duration) -> SignOutStep;

    /// What to do at `now` while the call ends: sign out once it has, or once it has had
    /// long enough to. Only while the card is [`SignOutStage::LeavingCall`]: a frontend asks
    /// again when the core publishes a new call, or at the deadline the last
    /// [`SignOutStep::Wait`] gave, never on a standing tick. Idle otherwise.
    fn poll_sign_out(&self, now: Duration) -> SignOutStep;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_of_a_password_names_the_type_and_hides_the_text() {
        let password = Password::new("invented-hunter2".to_owned());
        let shown = format!("{password:?}");
        assert!(shown.contains("Password"), "{shown}");
        assert!(!shown.contains("hunter2"), "{shown}");
    }
}
