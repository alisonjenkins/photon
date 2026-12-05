//! What the 3D interface asks of the Matrix client, as one small trait.
//!
//! `elementium-client` has a real API (free functions over `matrix-sdk`) and a separate
//! in-memory `FakeClient` with no trait in common. [`ClientPort`] is the seam: the UI
//! systems talk to `Arc<dyn ClientPort>`, the app builds [`RealPort`] and the headless tests
//! build `FakePort` (feature `fake`).
//!
//! The UI never blocks on it. Each method returns a future for the
//! [`AsyncBridge`](crate::runtime::AsyncBridge) to run, or, for the live room list, a
//! non-blocking poll. Only plain data crosses the seam: no `Client`, no `SignedIn`.

use std::fmt;

use elementium_client::CallAccount;
use elementium_client::{
    CorrelationId, EncryptionStatus, ListDiff, Media, MediaSize, Mention, NewRoom, RecoveryKey,
    RoomMember, RoomSummary, SyncStatus, TimelineItem, VerificationState,
};
use elementium_platform::{BoxError, MaybeSend, MaybeSync};
use zeroize::Zeroizing;

#[cfg(feature = "fake")]
mod fake;
mod latest;
mod real;

mod calls;
mod encryption;
mod messages;
mod receipts;
mod rooms;
mod session;
mod threads;
mod typing;

pub use calls::CallsPort;
pub use encryption::EncryptionPort;
pub use messages::MessagesPort;
pub use receipts::ReceiptsPort;
pub use rooms::RoomsPort;
pub use session::SessionPort;
pub use threads::ThreadsPort;
pub use typing::TypingPort;

#[cfg(feature = "fake")]
pub use fake::FakePort;
pub use real::{RealPort, RealPortConfig};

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
}

/// The signed-in account, as the UI shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountInfo {
    pub user_id: String,
    /// Random per session; every span of the session carries it.
    pub session_id: CorrelationId,
}

/// A room the user opened. Its live timeline is read with [`ClientPort::poll_timeline`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedRoom {
    pub room_id: String,
}

/// A batch of diffs for the open room's timeline. The first batch after opening is a `Reset`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineUpdate {
    /// The room the diffs belong to, so a batch that outlives a room switch is not misapplied.
    pub room_id: String,
    pub diffs: Vec<ListDiff<TimelineItem>>,
}

/// Who else is typing in the open room, by display name; empty when nobody is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypingUpdate {
    /// The room the names belong to, so an update that outlives a room switch is dropped.
    pub room_id: String,
    pub names: Vec<String>,
}

/// A batch of diffs for the open thread. The first batch after opening is a `Reset`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadUpdate {
    /// The room and root event id the diffs belong to, so a batch that outlives closing the
    /// thread is not misapplied.
    pub room_id: String,
    pub root: String,
    pub diffs: Vec<ListDiff<TimelineItem>>,
}

/// A step the user takes in a verification flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationCommand {
    /// Accept a request the other side made.
    Accept,
    /// Compare emoji.
    StartSas,
    /// The emoji match.
    Confirm,
    /// The emoji differ.
    Mismatch,
    Cancel,
}

/// What [`ClientPort::poll_verification`] reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerificationUpdate {
    /// A flow began: we started it, or the other side did. States of the flow follow.
    Began {
        /// Empty for self-verification, where the other side is our own other session.
        other_user_id: String,
        we_started: bool,
        is_self: bool,
    },
    /// The running flow moved to this state.
    State(VerificationState),
}

/// Why a request to the client failed, in words the UI can show. The cause stays in
/// `source` for the log; it is never put on screen.
#[derive(Debug, thiserror::Error)]
pub enum ClientPortError {
    #[error("The username or password is wrong.")]
    BadCredentials,
    #[error("Could not reach a Matrix server at {homeserver}. Check the address.")]
    Homeserver {
        homeserver: String,
        #[source]
        source: BoxError,
    },
    #[error("Single sign-on is not available in this build. Sign in with your password.")]
    SsoUnavailable,
    #[error("Your web browser could not be opened. Open the sign-in page yourself and try again.")]
    BrowserNotOpened,
    #[error("The sign-in in your browser did not finish in time. Try again.")]
    SsoTimedOut,
    #[error("There is no saved session. Sign in with your password.")]
    NoSavedSession,
    #[error(
        "Photon could not use the system keyring for your saved session. Check that the keyring is unlocked, then try again."
    )]
    SecretStore {
        #[source]
        source: BoxError,
    },
    #[error("The recovery key or passphrase is not valid.")]
    InvalidRecoveryKey,
    #[error("This account has no recovery key set up yet.")]
    NoRecovery,
    #[error("A key backup already exists on your server. Restore from its recovery key instead.")]
    BackupExists,
    #[error("Enter your recovery key or passphrase first.")]
    EmptyRecoveryKey,
    #[error("There is no verification to do that on.")]
    NoVerification,
    #[error("Sign in first.")]
    NotSignedIn,
    #[error("Your session has ended. Sign in again.")]
    SessionEnded,
    #[error("{user_id} is not a Matrix user id. It looks like @name:server.")]
    InvalidUserId { user_id: String },
    #[error("A direct message needs someone other than you. Enter their user id.")]
    OwnUserId,
    #[error("There is no room {room_id}.")]
    UnknownRoom { room_id: String },
    /// A newer request of the same kind replaced this one before it finished, so its result
    /// was dropped. Not shown to the user: the newer request's result follows.
    #[error("A newer request replaced this one.")]
    Superseded,
    #[error("Only a direct message with one other person can verify them.")]
    NotDirect { room_id: String },
    #[error("{filename} is larger than {limit_mib} MiB, too large to attach.")]
    FileTooLarge { filename: String, limit_mib: u64 },
    #[error("{operation} is not available in this build yet.")]
    Unsupported { operation: &'static str },
    #[error("{operation} failed. The log has details.")]
    Failed {
        operation: &'static str,
        #[source]
        source: BoxError,
    },
}

/// An error's text and its chain of causes, as an error of its own.
///
/// The SDK's errors are not `Send` in the browser build, so the port keeps what they say
/// instead of the values.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct Cause(String);

/// Capture `error` and every cause below it, joined with `: `.
pub(crate) fn cause(error: &(dyn std::error::Error + 'static)) -> BoxError {
    let mut text = error.to_string();
    let mut next = error.source();
    while let Some(inner) = next {
        text.push_str(": ");
        text.push_str(&inner.to_string());
        next = inner.source();
    }
    Box::new(Cause(text))
}

/// A text message to send: where it goes, its plain text, and who in it is mentioned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingText {
    pub room_id: String,
    pub body: String,
    /// The root event id of the open thread to reply in, or `None` for the room itself.
    pub thread_root: Option<String>,
    /// The event id of the room message this answers. Ignored inside a thread.
    pub in_reply_to: Option<String>,
    /// The people mentioned, by where their names sit in `body`.
    pub mentions: Vec<Mention>,
}

/// Everything the UI asks of the Matrix client.
///
/// It is the sum of one small trait per feature: [`SessionPort`], [`RoomsPort`],
/// [`MessagesPort`], [`TypingPort`], [`ReceiptsPort`], [`ThreadsPort`], [`EncryptionPort`] and
/// [`CallsPort`]. Anything that implements them all is a `ClientPort`, and `dyn ClientPort` has
/// every method.
///
/// Add a method to the trait of the feature it belongs to, and keep the types plain. For a new
/// feature, add a trait in its own file here, one `impl` of it in each of `fake/`, `real/` and
/// `web_client/`, and name it in the list below; the features do not edit one another's files.
pub trait ClientPort:
    MaybeSend
    + MaybeSync
    + SessionPort
    + RoomsPort
    + MessagesPort
    + TypingPort
    + ReceiptsPort
    + ThreadsPort
    + EncryptionPort
    + CallsPort
{
}

impl<T> ClientPort for T where
    T: MaybeSend
        + MaybeSync
        + SessionPort
        + RoomsPort
        + MessagesPort
        + TypingPort
        + ReceiptsPort
        + ThreadsPort
        + EncryptionPort
        + CallsPort
{
}
