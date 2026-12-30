//! One error enum per operation group. Each variant carries its source.

use photon_platform::{SecretDeleteError, SecretGetError, SecretSetError};

/// Why a client could not be built.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("building a client for {homeserver}: {source}")]
    Build {
        homeserver: String,
        #[source]
        source: matrix_sdk::ClientBuildError,
    },
    /// Requests are never sent directly instead.
    #[cfg(not(target_arch = "wasm32"))]
    #[error("setting up connections with {proxy}")]
    HttpClient {
        proxy: String,
        #[source]
        source: reqwest::Error,
    },
    #[cfg(target_arch = "wasm32")]
    #[error("a page in a browser always connects as the browser does")]
    ConnectionInBrowser,
}

/// Why a stored session could not be restored.
#[derive(Debug, thiserror::Error)]
pub enum SessionRestoreError {
    /// The session is known but its secret is gone. Never treat this as a sign-out.
    #[error("the secret for the session of {user_id} is missing from the secret store")]
    SecretMissing {
        user_id: String,
        #[source]
        source: SecretGetError,
    },
    #[error("reading the secret for the session of {user_id}")]
    Store {
        user_id: String,
        #[source]
        source: SecretGetError,
    },
    #[error("the stored user id {user_id} is not a Matrix user id")]
    InvalidId {
        user_id: String,
        #[source]
        source: matrix_sdk::IdParseError,
    },
    #[error("the OIDC session of {user_id} has no OAuth client id")]
    MissingOAuthClientId { user_id: String },
    #[error("opening the client for the session of {user_id}")]
    Client {
        user_id: String,
        #[source]
        source: Box<ClientError>,
    },
    #[error("the homeserver session of {user_id} could not be restored into the client")]
    Session {
        user_id: String,
        #[source]
        source: matrix_sdk::Error,
    },
    #[error("the stored secret for the session of {user_id} is not valid")]
    Corrupt {
        user_id: String,
        #[source]
        source: serde_json::Error,
    },
}

/// Why a password sign-in failed.
#[derive(Debug, thiserror::Error)]
pub enum PasswordSignInError {
    #[error("drawing a random passphrase for the local store")]
    Passphrase {
        #[source]
        source: getrandom::Error,
    },
    #[error("opening the client for {homeserver}")]
    Client {
        homeserver: String,
        #[source]
        source: Box<ClientError>,
    },
    /// The homeserver refused the username or password.
    #[error("{homeserver} refused the username or password")]
    Rejected {
        homeserver: String,
        #[source]
        source: matrix_sdk::Error,
    },
    #[error("signing in to {homeserver}")]
    Login {
        homeserver: String,
        #[source]
        source: matrix_sdk::Error,
    },
    /// The homeserver has no sign-in with a password.
    #[error("{homeserver} takes no passwords")]
    NotOffered {
        homeserver: String,
        #[source]
        source: matrix_sdk::Error,
    },
    /// The SDK was still trying, or waiting as long as the homeserver asked it to.
    #[error("{homeserver} did not finish the sign-in within {after:?}")]
    Slow {
        homeserver: String,
        after: std::time::Duration,
    },
    #[error("keeping the session of {user_id} in the secret store")]
    Save {
        user_id: String,
        #[source]
        source: SessionSaveError,
    },
}

/// A failure inside the callback that opens the browser.
pub type OpenBrowserError = Box<dyn std::error::Error + Send + Sync>;

/// Why an OIDC or SSO sign-in failed.
#[derive(Debug, thiserror::Error)]
pub enum OAuthSignInError {
    /// The browser build runs where there is no page window to sign in from (a worker).
    #[error("OIDC sign-in needs a page window, and there is none here")]
    Unsupported,
    /// The browser would not open the sign-in pop-up.
    #[error("the browser blocked the sign-in pop-up")]
    PopupBlocked,
    /// The user closed the sign-in pop-up before it finished.
    #[error("the sign-in pop-up was closed before the sign-in finished")]
    WindowClosed,
    #[error("drawing a random passphrase for the local store")]
    Passphrase {
        #[source]
        source: getrandom::Error,
    },
    #[error("opening the client for {homeserver}")]
    Client {
        homeserver: String,
        #[source]
        source: Box<ClientError>,
    },
    #[error("{value} is not a valid client URI")]
    ClientUri {
        value: String,
        #[source]
        source: url::ParseError,
    },
    #[error("listening on the loopback interface for the redirect")]
    Listen {
        #[source]
        source: std::io::Error,
    },
    #[error("encoding the client registration")]
    Metadata {
        #[source]
        source: serde_json::Error,
    },
    #[error("preparing the authorization request to {homeserver}")]
    Authorize {
        homeserver: String,
        #[source]
        source: matrix_sdk::authentication::oauth::OAuthError,
    },
    #[error("opening the authorization page in a browser")]
    OpenBrowser {
        #[source]
        source: OpenBrowserError,
    },
    #[error("no redirect arrived within {after:?}")]
    Timeout { after: std::time::Duration },
    #[error("receiving the redirect on the loopback interface")]
    Redirect {
        #[source]
        source: std::io::Error,
    },
    #[error("finishing the sign-in at {homeserver}")]
    Finish {
        homeserver: String,
        #[source]
        source: matrix_sdk::Error,
    },
    /// The older browser sign-in came back without what it is for.
    #[error("the page of {homeserver} sent no login token")]
    NoLoginToken { homeserver: String },
    #[error("the sign-in at {homeserver} left the client without a session")]
    NoSession { homeserver: String },
    #[error("keeping the session of {user_id} in the secret store")]
    Save {
        user_id: String,
        #[source]
        source: SessionSaveError,
    },
}

/// Why a session could not be saved.
#[derive(Debug, thiserror::Error)]
pub enum SessionSaveError {
    #[error("encoding the secret for the session of {user_id}")]
    Encode {
        user_id: String,
        #[source]
        source: serde_json::Error,
    },
    #[error("writing the secret for the session of {user_id}")]
    Store {
        user_id: String,
        #[source]
        source: SecretSetError,
    },
}

/// Why a sign-out did not finish cleanly. Every step is still attempted.
#[derive(Debug, thiserror::Error)]
pub enum SignOutError {
    #[error("clearing the session from the secret store")]
    Secret {
        #[source]
        source: SessionSignOutError,
    },
    #[error("wiping the local store")]
    Wipe {
        #[source]
        source: std::io::Error,
    },
}

/// Why a session could not be signed out.
#[derive(Debug, thiserror::Error)]
pub enum SessionSignOutError {
    #[error("deleting the secret for the session of {user_id}")]
    Store {
        user_id: String,
        #[source]
        source: SecretDeleteError,
    },
}

/// Why a verification could not be started, observed or driven.
#[derive(Debug, thiserror::Error)]
pub enum VerificationError {
    #[error("requesting verification of {target}")]
    Request {
        target: String,
        #[source]
        source: matrix_sdk::Error,
    },
    #[error("requesting verification of {target}")]
    RequestUser {
        target: String,
        #[source]
        source: matrix_sdk::encryption::identities::RequestVerificationError,
    },
    /// No keys are known for the user or device.
    #[error("no known keys for {target}, cannot verify")]
    UnknownTarget { target: String },
    /// The room is not a direct message with exactly one other person.
    #[error("{room_id} is not a direct message with one other person")]
    NotDirect { room_id: String },
    #[error("looking up the verification request {flow_id} from {user_id}")]
    Lookup {
        user_id: String,
        flow_id: String,
        #[source]
        source: matrix_sdk::Error,
    },
    #[error("no verification request {flow_id} from {user_id}")]
    UnknownRequest { user_id: String, flow_id: String },
    /// An action does not apply to the flow's current state.
    #[error("cannot {action} while the verification is {state}")]
    WrongState {
        action: &'static str,
        state: &'static str,
    },
    #[error("the other side does not support {method}")]
    Unsupported { method: &'static str },
    #[error("the scanned QR code is not a verification code")]
    InvalidQr {
        #[source]
        source: matrix_sdk::encryption::verification::DecodingError,
    },
    #[error("verification action {action} failed")]
    Action {
        action: &'static str,
        #[source]
        source: matrix_sdk::Error,
    },
}

/// Why recovery could not be set up, reset or disabled.
#[derive(Debug, thiserror::Error)]
pub enum RecoverySetupError {
    /// A key backup already exists on the server; setting up again would overwrite it.
    #[error("a key backup already exists on the homeserver")]
    BackupExists,
    /// Recovery is off, or this session lacks its secrets, so its key cannot be replaced.
    #[error("recovery is not enabled on this session")]
    NotEnabled,
    #[error("setting up recovery")]
    Setup {
        #[source]
        source: matrix_sdk::encryption::recovery::RecoveryError,
    },
}

/// Why keys could not be restored from a recovery key or passphrase.
#[derive(Debug, thiserror::Error)]
pub enum RecoveryRestoreError {
    /// The text is not a recovery key, and no key could be derived from it as a passphrase.
    #[error("the recovery key or passphrase is not valid")]
    InvalidKey,
    /// No secret storage key is set up for this account.
    #[error("this account has no recovery key set up")]
    NoRecovery,
    #[error("restoring from the recovery key")]
    Restore {
        #[source]
        source: matrix_sdk::encryption::recovery::RecoveryError,
    },
}

/// Why a list of diffs could not be applied to a local copy of the list.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ListDiffError {
    #[error("diff `{op}` at index {index} is out of range for a list of {len} items")]
    OutOfRange {
        op: &'static str,
        index: usize,
        len: usize,
    },
}

/// Why the sync service or the room list could not be started.
#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("building the sync service")]
    Build {
        #[source]
        source: matrix_sdk_ui::sync_service::Error,
    },
    #[error("opening the room list")]
    RoomList {
        #[source]
        source: matrix_sdk_ui::room_list_service::Error,
    },
    #[error("subscribing to room {room_id}: not a room id")]
    InvalidRoomId {
        room_id: String,
        #[source]
        source: matrix_sdk::ruma::IdParseError,
    },
}

/// Why a room's timeline could not be opened, paged or written to.
#[derive(Debug, thiserror::Error)]
pub enum TimelineError {
    #[error("{room_id} is not a room id")]
    InvalidRoomId {
        room_id: String,
        #[source]
        source: matrix_sdk::ruma::IdParseError,
    },
    #[error("this account has no room {room_id}")]
    UnknownRoom { room_id: String },
    #[error("{event_id} is not an event id")]
    InvalidEventId {
        event_id: String,
        #[source]
        source: matrix_sdk::ruma::IdParseError,
    },
    #[error("opening the timeline of {room_id}")]
    Open {
        room_id: String,
        #[source]
        source: matrix_sdk_ui::timeline::Error,
    },
    #[error("finding {event_id} in {room_id}")]
    FindEvent {
        room_id: String,
        event_id: String,
        #[source]
        source: Box<matrix_sdk::Error>,
    },
    #[error("asking the account's other sessions for a key of {room_id}")]
    AskForKey {
        room_id: String,
        #[source]
        source: Box<matrix_sdk::HttpError>,
    },
    #[error("paginating the timeline of {room_id}")]
    Paginate {
        room_id: String,
        #[source]
        source: matrix_sdk_ui::timeline::Error,
    },
    #[error("sending a message to {room_id}")]
    Send {
        room_id: String,
        #[source]
        source: matrix_sdk_ui::timeline::Error,
    },
    #[error("sending the file {name} to {room_id}")]
    SendFile {
        room_id: String,
        name: String,
        #[source]
        source: matrix_sdk_ui::timeline::Error,
    },
    #[error("planning a call in {room_id}")]
    PlanCall {
        room_id: String,
        #[source]
        source: matrix_sdk::send_queue::RoomSendQueueError,
    },
    #[error("a poll with {answers} answers for {room_id}: it takes 1 to 20")]
    PollAnswers { room_id: String, answers: usize },
    #[error("reacting with {key} to {event_id} in {room_id}")]
    React {
        room_id: String,
        event_id: String,
        key: String,
        #[source]
        source: Box<matrix_sdk_ui::timeline::Error>,
    },
    #[error("sending a typing notice in {room_id}")]
    Typing {
        room_id: String,
        #[source]
        source: matrix_sdk::Error,
    },
    #[error("editing {event_id} in {room_id}")]
    Edit {
        room_id: String,
        event_id: String,
        #[source]
        source: matrix_sdk_ui::timeline::Error,
    },
    /// The message itself is deleted.
    #[error("deleting the edits of {event_id} in {room_id}, which is deleted")]
    EditsLeft { room_id: String, event_id: String },
    #[error("deleting {event_id} in {room_id}")]
    Redact {
        room_id: String,
        event_id: String,
        #[source]
        source: matrix_sdk_ui::timeline::Error,
    },
    #[error("{event_id} in {room_id} is not a message to forward")]
    NotAMessage { room_id: String, event_id: String },
    #[error("forwarding a message to {room_id}")]
    Forward {
        room_id: String,
        #[source]
        source: matrix_sdk::send_queue::RoomSendQueueError,
    },
    #[error("reading the edits of {event_id} in {room_id}")]
    Edits {
        room_id: String,
        event_id: String,
        #[source]
        source: Box<matrix_sdk::Error>,
    },
    #[error("reporting {event_id} in {room_id}")]
    Report {
        room_id: String,
        event_id: String,
        #[source]
        source: matrix_sdk::Error,
    },
    #[error("{event_id} in {room_id} has no source to show")]
    NoSource { room_id: String, event_id: String },
    #[error("marking {room_id} read")]
    MarkRead {
        room_id: String,
        #[source]
        source: matrix_sdk::Error,
    },
    #[error("no message {transaction_id} waits to be sent in {room_id}")]
    NotQueued {
        room_id: String,
        transaction_id: String,
    },
    #[error("reading the messages waiting to be sent in {room_id}")]
    ReadQueue {
        room_id: String,
        #[source]
        source: matrix_sdk::send_queue::RoomSendQueueError,
    },
    #[error("sending {transaction_id} again in {room_id}")]
    Retry {
        room_id: String,
        transaction_id: String,
        #[source]
        source: matrix_sdk::send_queue::RoomSendQueueError,
    },
    #[error("deleting the unsent {transaction_id} in {room_id}")]
    Discard {
        room_id: String,
        transaction_id: String,
        #[source]
        source: matrix_sdk::send_queue::RoomSendQueueStorageError,
    },
}
