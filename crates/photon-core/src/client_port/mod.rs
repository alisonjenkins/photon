//! What the 3D interface asks of the Matrix client, as one small trait.
//!
//! `photon-client` has a real API (free functions over `matrix-sdk`) and a separate
//! in-memory `FakeClient` with no trait in common. [`ClientPort`] is the seam: the UI
//! systems talk to `Arc<dyn ClientPort>`, the app builds [`RealPort`] and the headless tests
//! build `FakePort` (feature `fake`).
//!
//! The UI never blocks on it. Each method returns a future for the
//! `AsyncBridge` of the Bevy app to run, or, for the live room list, a
//! non-blocking poll. Only plain data crosses the seam: no `Client`, no `SignedIn`.

use photon_client::CallAccount;
use photon_client::CertificateProblem;
use photon_client::MediaDetails;
use photon_client::SignInRefusal;
use photon_client::{
    ChangedIdentity, CorrelationId, EncryptionStatus, ListDiff, Media, MediaSize, Mention,
    MessageStyle, NewRoom, RecoveryKey, RoomMember, RoomSummary, SyncStatus, TimelineItem,
    VerificationState, VoiceNote,
};
use photon_platform::{BoxError, MaybeSend, MaybeSync};

#[cfg(feature = "fake")]
mod fake;
mod latest;
mod real;

mod call_files;
mod calls;
mod devices;
mod direct_files;
mod drafts;
mod encryption;
mod identity_reset;
mod image_packs;
mod messages;
mod profiles;
mod receipts;
mod rooms;
mod reminders;
mod scheduled;
mod saved;
mod search;
mod server_page;
mod session;
mod threads;
mod typing;

pub use call_files::CallFiles;
pub use calls::CallsPort;
pub use calls::FileFetcher;
pub use calls::TakeBytes;
pub use devices::DevicesPort;
pub use devices::LinkEnd;
pub use direct_files::DirectFilesPort;
pub use drafts::DraftsPort;
pub use encryption::EncryptionPort;
pub use encryption::ImportedKeys;
pub use identity_reset::IdentityResetPort;
pub use image_packs::ImagePacksPort;
pub use messages::MessagesPort;
pub use profiles::ProfilesPort;
pub use receipts::ReceiptsPort;
pub use rooms::RoomsPort;
pub use reminders::RemindersPort;
pub use scheduled::ScheduledPort;
pub use saved::SavedPort;
pub use search::IndexState;
pub use search::SearchPort;
pub use server_page::ServerPagePort;
pub use session::SessionPort;
pub use threads::ThreadsPort;
pub use typing::TypingPort;

#[cfg(feature = "fake")]
pub use fake::{
    FAKE_CAMERAS, FAKE_MICROPHONES, FAKE_SHARE_AUDIO, FakeCallBuilder, FakeCallCommand, FakePort,
    OpenGate,
};
pub use real::{RealPort, RealPortConfig};

pub use photon_api::encryption::VerificationCommand;
use photon_api::phone_sign_in::PhoneSignInFailure;
use photon_text::tr;
pub use photon_api::session::{Password, PasswordSignIn, SsoSignIn};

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
    /// The event the timeline was opened around with [`RoomsPort::open_room_at`]; `None` for the
    /// live timeline. A room's two timelines hold different items, so their diffs must not mix.
    pub around: Option<String>,
    /// The event the user marked the room unread from, with the first batch of a live timeline
    /// opened while the mark stands.
    pub unread_from: Option<String>,
    pub diffs: Vec<ListDiff<TimelineItem>>,
}

/// A room opened around one of its events with [`RoomsPort::open_room_at`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedAt {
    pub room_id: String,
    /// The root of the thread the event replies in. The timeline is then around the root, as a
    /// room's timeline leaves thread replies out.
    pub thread_root: Option<String>,
}

/// The people in the open room whose identity changed; empty when nobody's did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentitiesUpdate {
    /// The room they are in, so an update that outlives a room switch is dropped.
    pub room_id: String,
    pub people: Vec<ChangedIdentity>,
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
    #[error("{}", tr!("The username or password is wrong."))]
    BadCredentials,
    /// The homeserver found would be sent the password in the clear.
    #[error("the homeserver does not encrypt its connections")]
    HomeserverNotSecure,
    #[error("{}", tr!("Could not reach a Matrix server at {homeserver}. Check the address.", homeserver = homeserver))]
    Homeserver {
        homeserver: String,
        #[source]
        source: BoxError,
    },
    /// Something answered, but its certificate is not one Photon trusts.
    #[error("{}", tr!("Photon did not connect to {homeserver}, because {problem}.", homeserver = homeserver, problem = problem))]
    HomeserverCertificate {
        homeserver: String,
        problem: CertificateProblem,
        #[source]
        source: BoxError,
    },
    /// The network settings cannot be used, so nothing was sent.
    #[error("{}", tr!("Photon did not connect, because {reason}. Check Settings, then Network.", reason = reason))]
    Proxy {
        reason: String,
        #[source]
        source: BoxError,
    },
    #[error("{}", tr!("Could not reach a Matrix server at {homeserver} through {proxy}. Check that the proxy is running, and both addresses.", homeserver = homeserver, proxy = proxy))]
    HomeserverThroughProxy {
        homeserver: String,
        /// The proxy as shown, without its password.
        proxy: String,
        #[source]
        source: BoxError,
    },
    /// The homeserver did not sign the user in, for a cause that has a name.
    #[error("signing in to {homeserver}: {refusal:?}")]
    SignInRefused {
        homeserver: String,
        refusal: SignInRefusal,
        #[source]
        source: BoxError,
    },
    #[error("{}", tr!("Single sign-on is not available in this build. Sign in with your password."))]
    SsoUnavailable,
    #[error("{}", tr!("Your web browser could not be opened. Open the sign-in page yourself and try again."))]
    BrowserNotOpened,
    #[error("{}", tr!("The sign-in in your browser did not finish in time. Try again."))]
    SsoTimedOut,
    /// The user closed the sign-in window (the browser build's pop-up) before it finished, or
    /// gave up a sign-in with a phone.
    #[error("{}", tr!("The sign-in was cancelled."))]
    SsoCancelled,
    /// A phone did not sign this window in.
    #[error("{0}")]
    Phone(PhoneSignInFailure),
    #[error("{}", tr!("There is no saved session. Sign in with your password."))]
    NoSavedSession,
    #[error("{}", tr!("Photon could not use the system keyring for your saved session. Check that the keyring is unlocked, then try again."))]
    SecretStore {
        #[source]
        source: BoxError,
    },
    #[error("{}", tr!("The recovery key or passphrase is not valid."))]
    InvalidRecoveryKey,
    #[error("{}", tr!("This account has no recovery key set up yet."))]
    NoRecovery,
    #[error("{}", tr!("A key backup already exists on your server. Restore from its recovery key instead."))]
    BackupExists,
    #[error("{}", tr!("Enter your recovery key or passphrase first."))]
    EmptyRecoveryKey,
    #[error("{}", tr!("That file is not an export of room keys."))]
    NotAKeyExport,
    #[error("{}", tr!("That passphrase does not open the file."))]
    WrongExportPassphrase,
    #[error("{}", tr!("There is no verification to do that on."))]
    NoVerification,
    #[error("{}", tr!("The message is deleted, but not everything it said before."))]
    EditsLeft,
    #[error("{}", tr!("Sign in first."))]
    NotSignedIn,
    #[error("{}", tr!("Your session has ended. Sign in again."))]
    SessionEnded,
    #[error("{}", tr!("{user_id} is not a Matrix user id. It looks like @name:server.", user_id = user_id))]
    InvalidUserId { user_id: String },
    #[error("{}", tr!("A direct message needs someone other than you. Enter their user id."))]
    OwnUserId,
    #[error("{}", tr!("You need an invite to join this room."))]
    NotInvited,
    #[error("{}", tr!("There is no room {room_id}.", room_id = room_id))]
    UnknownRoom { room_id: String },
    /// A newer request of the same kind replaced this one before it finished, so its result
    /// was dropped. Not shown to the user: the newer request's result follows.
    #[error("{}", tr!("A newer request replaced this one."))]
    Superseded,
    #[error("{}", tr!("Only a direct message with one other person can verify them."))]
    NotDirect { room_id: String },
    #[error("{}", tr!("{filename} is larger than {limit_mib} MiB, too large to attach.", filename = filename, limit_mib = limit_mib))]
    FileTooLarge { filename: String, limit_mib: u64 },
    #[error("{}", tr!("{operation} is not available in this build yet.", operation = tr(operation)))]
    Unsupported { operation: &'static str },
    #[error("{}", tr!("{operation} failed. The log has details.", operation = tr(operation)))]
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

/// A file to send as a message.
#[derive(Clone, PartialEq, Eq)]
pub struct OutgoingFile {
    pub filename: String,
    pub bytes: Vec<u8>,
    /// What is written with it.
    pub caption: Option<String>,
    /// The message it answers. One sent to a thread answers none.
    pub in_reply_to: Option<String>,
    /// It is a voice message, this long and this loud.
    pub voice: Option<VoiceNote>,
    /// What it says about itself.
    pub details: MediaDetails,
}

// The file and its caption stay out of logs.
impl std::fmt::Debug for OutgoingFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OutgoingFile")
            .field("filename", &self.filename)
            .field("bytes", &self.bytes.len())
            .finish_non_exhaustive()
    }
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
    pub style: MessageStyle,
}

/// Everything the UI asks of the Matrix client.
///
/// It is the sum of one small trait per feature: [`SessionPort`], [`RoomsPort`],
/// [`DraftsPort`], [`MessagesPort`], [`RemindersPort`], [`SavedPort`], [`ScheduledPort`], [`SearchPort`], [`TypingPort`],
/// [`ReceiptsPort`], [`ThreadsPort`], [`DevicesPort`], [`DirectFilesPort`],
/// [`EncryptionPort`], [`IdentityResetPort`] and
/// [`CallsPort`]. Anything that implements them all is a `ClientPort`, and `dyn ClientPort` has
/// every method.
///
/// Add a method to the trait of the feature it belongs to, and keep the types plain. For a new
/// feature, add a trait in its own file here, one `impl` of it in each of `fake/`, `real/` and
/// `photon-web`'s `client/`, and name it in the list below; the features do not edit one another's files.
pub trait ClientPort:
    MaybeSend
    + MaybeSync
    + SessionPort
    + RoomsPort
    + MessagesPort
    + RemindersPort
    + ScheduledPort
    + SavedPort
    + SearchPort
    + TypingPort
    + ProfilesPort
    + ReceiptsPort
    + ServerPagePort
    + ThreadsPort
    + DevicesPort
    + DirectFilesPort
    + DraftsPort
    + EncryptionPort
    + IdentityResetPort
    + ImagePacksPort
    + CallsPort
{
}

impl<T> ClientPort for T where
    T: MaybeSend
        + MaybeSync
        + SessionPort
        + RoomsPort
        + MessagesPort
        + RemindersPort
        + ScheduledPort
        + SavedPort
        + SearchPort
        + TypingPort
        + ProfilesPort
        + ReceiptsPort
        + ServerPagePort
        + ThreadsPort
        + DevicesPort
        + DirectFilesPort
        + DraftsPort
        + EncryptionPort
        + IdentityResetPort
        + ImagePacksPort
        + CallsPort
{
}
