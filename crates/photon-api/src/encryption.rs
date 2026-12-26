//! Verification and recovery (spec 016 step 10).
//!
//! The core publishes one [`EncryptionVm`]: what recovery and key backup look like on this
//! device, and the verification the user is in. A GUI draws it and calls the methods of
//! [`EncryptionApi`] with the signed-in session token. A recovery key never enters the
//! view-model: the one a setup makes comes back from [`EncryptionApi::setup_recovery`] and
//! the caller shows it once.

use photon_text::tr;
use photon_text::thousands_mark;
use std::fmt;
use std::sync::Arc;

use zeroize::Zeroizing;

use crate::DeviceId;
use crate::Observable;
use crate::{RoomId, UserId};
use crate::rooms::{RoomKind, RoomRow};
use crate::session::{BoxFuture, Session, SignedIn};
use crate::verification_ended::CancelReason;

/// A recovery key, or the passphrase typed in its place. Shown once, never stored or logged:
/// no `Display`, no `Clone`, a redacting `Debug`, and the text is wiped on drop.
pub struct RecoveryKey(Zeroizing<String>);

impl RecoveryKey {
    #[must_use]
    pub fn new(text: String) -> Self {
        Self(Zeroizing::new(text))
    }

    /// The secret text. Hand it to the user or to the SDK; do not log it.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for RecoveryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryKey(<redacted>)")
    }
}

/// Secret storage, as far as this device is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryStatus {
    /// Not yet synced; unknown.
    Unknown,
    Disabled,
    /// Set up, but this device lacks the secrets: restore with the key.
    Incomplete,
    Enabled,
}

/// The server-side key backup, as far as this device is concerned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackupStatus {
    Disabled,
    /// The server has one, but this device cannot open it until it has the recovery key.
    Locked {
        /// How many keys it holds.
        saved: Option<u64>,
    },
    Enabled {
        /// How many keys it holds; `None` when the server could not be asked.
        saved: Option<u64>,
        /// How many keys of this device are not in it yet; `None` until that is known.
        left: Option<u64>,
    },
    /// Its keys are being downloaded, all in one go, so there is no telling how far it is.
    Restoring {
        /// How many keys it holds; `None` when the server could not be asked.
        total: Option<u64>,
    },
}

impl BackupStatus {
    /// Where the backup stands, in a sentence or two for the user.
    #[must_use]
    pub fn words(&self) -> String {
        match *self {
            Self::Disabled => {
                tr!("Key backup: off. If you lose this device, you lose its older encrypted messages.")
                    .to_owned()
            }
            Self::Locked { saved: Some(1) } => tr!(
                "Key backup: your server holds 1 message key, but this device needs your recovery key to open it."
            )
            .to_owned(),
            Self::Locked { saved } => tr!(
                "Key backup: your server holds {keys}, but this device needs your recovery key to open them.",
                keys = keys(saved)
            ),
            Self::Enabled {
                left: Some(left @ 1..),
                ..
            } => tr!("Key backup: on, {keys} still to save.", keys = keys(Some(left))),
            Self::Enabled { saved: Some(1), .. } => tr!(
                "Key backup: on. Your server holds 1 message key, and only your recovery key opens it."
            )
            .to_owned(),
            Self::Enabled { saved, .. } => tr!(
                "Key backup: on. Your server holds {keys}, and only your recovery key opens them.",
                keys = keys(saved)
            ),
            Self::Restoring { total } => tr!(
                "Key backup: downloading {keys}. Older messages open once they are here.",
                keys = keys(total)
            ),
        }
    }
}

/// "1 message key", "12,345 message keys", or just "your message keys" when nobody counted.
fn keys(count: Option<u64>) -> String {
    match count {
        None => tr!("your message keys").to_owned(),
        Some(1) => tr!("1 message key").to_owned(),
        Some(count) => tr!("{count} message keys", count = grouped(count)),
    }
}

/// `number` with a mark between every three digits.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::with_capacity(digits.len().saturating_add(digits.len() / 3));
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && digits.len().saturating_sub(at).is_multiple_of(3) {
            text.push(thousands_mark());
        }
        text.push(digit);
    }
    text
}

/// Whether messages from before this device existed can be decrypted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OlderHistory {
    Unknown,
    Available,
    /// A recovery key would unlock it.
    NeedsKey,
    /// No key and no backup: the older history cannot be read, now or after a restore.
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptionStatus {
    pub recovery: RecoveryStatus,
    pub backup: BackupStatus,
    pub older_history: OlderHistory,
}

/// Where a verification is, as a GUI should show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerificationState {
    /// Waiting for the other side to accept, or for us to accept theirs.
    Requested,
    /// Both sides agreed to verify; pick a method.
    Ready {
        /// Compare emoji.
        sas: bool,
        /// We can show a QR code for them to scan.
        qr_show: bool,
        /// We can scan a QR code they show.
        qr_scan: bool,
    },
    /// A method was chosen and is exchanging messages; nothing to show yet.
    Waiting,
    /// Compare these seven (symbol, description) pairs with the other device.
    ShowingEmoji(Vec<(String, String)>),
    /// Compare these numbers when the device cannot show emoji.
    ShowingDecimals([u16; 3]),
    /// Show this QR code (its bytes) for the other device to scan.
    ShowingQr(Vec<u8>),
    /// The other device scanned our code, or we scanned theirs; confirm to finish.
    QrScanned,
    /// We confirmed; waiting for the other side.
    Confirmed,
    Done,
    Cancelled {
        reason: CancelReason,
        by_us: bool,
    },
}

impl VerificationState {
    /// No further state follows this one.
    #[must_use]
    pub const fn is_terminal(&self) -> bool {
        matches!(self, Self::Done | Self::Cancelled { .. })
    }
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

/// Who to verify.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyWith {
    /// This account's other sessions.
    OwnSessions,
    /// One of this account's other sessions.
    OneSession(DeviceId),
    /// The other person in this direct message.
    DirectMessage { room_id: String },
    /// This person, in the direct message with them, which is made if there is none.
    Person(UserId),
}

/// The other person in the open direct message, whom a panel can offer to verify.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectPerson {
    pub room_id: String,
    pub name: String,
}

impl DirectPerson {
    /// The way to verify this person, for [`EncryptionApi::start_verification`].
    #[must_use]
    pub fn verify_with(&self) -> VerifyWith {
        VerifyWith::DirectMessage {
            room_id: self.room_id.clone(),
        }
    }
}

/// The person to offer, given the id of the room that is open (if any) and the room list: the
/// open room's name when it is a direct message, otherwise nobody.
#[must_use]
pub fn direct_person(open_room: Option<&str>, rooms: &[RoomRow]) -> Option<DirectPerson> {
    let open_room = open_room?;
    rooms
        .iter()
        .find(|room| room.id.as_str() == open_room && room.kind == RoomKind::Direct)
        .map(|room| DirectPerson {
            room_id: room.id.as_str().to_owned(),
            name: room.name.to_string(),
        })
}

/// A verification the user is in, as the panel shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationSession {
    /// Empty for self-verification.
    pub other_user_id: String,
    pub we_started: bool,
    pub is_self: bool,
    /// Never carries QR bytes: they hold a one-time secret and are dropped by the core.
    pub state: VerificationState,
}

/// Where verification stands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VerificationVm {
    pub session: Option<VerificationSession>,
    /// The request went out and no flow has begun yet.
    pub starting: bool,
    /// The direct message whose person was asked, while `starting`.
    pub starting_room: Option<String>,
    /// A step is in flight; further steps wait for it.
    pub busy: bool,
    pub error: Option<EncryptionFailure>,
}

/// What a recovery operation in flight is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryBusy {
    SettingUp,
    Restoring,
}

/// Where recovery and key backup stand.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecoveryVm {
    pub busy: Option<RecoveryBusy>,
    /// How many restores have succeeded.
    pub restored: u64,
    pub error: Option<EncryptionFailure>,
}

/// Someone whose identity is no longer the one this account knew. That is what a reset account
/// looks like, and also what someone pretending to be them would.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedIdentity {
    pub user: UserId,
    /// Their name in the room.
    pub name: Arc<str>,
    /// The user had verified them, so messages to them wait until they are verified again or
    /// that is withdrawn.
    pub was_verified: bool,
}

impl ChangedIdentity {
    /// The sentence that says so. Every GUI words it the same way.
    #[must_use]
    pub fn words(&self) -> String {
        let name = &self.name;
        if self.was_verified {
            tr!(
                "{name}'s identity has changed since you verified them. Messages to them wait \
                 until you verify them again or withdraw that.", name = name
            )
        } else {
            tr!("{name}'s identity has changed.", name = name)
        }
    }
}

/// The people in the open room whose identity changed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChangedIdentities {
    /// The room `people` are in, so a GUI already showing another one draws nothing.
    pub room: Option<RoomId>,
    /// Those who had been verified come first.
    pub people: Arc<[ChangedIdentity]>,
    /// Whose new identity is being accepted.
    pub accepting: Option<UserId>,
    /// Why the last one was not.
    pub error: Option<EncryptionFailure>,
}

/// What the core publishes about encryption. Holds no key.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EncryptionVm {
    /// `None` until the first read finishes.
    pub status: Option<EncryptionStatus>,
    /// Whether the account's own identity vouches for this session; `None` while that is not
    /// known.
    pub session_verified: Option<bool>,
    pub verification: VerificationVm,
    pub recovery: RecoveryVm,
    pub identities: ChangedIdentities,
}

impl EncryptionVm {
    /// Whether only another session can give this one the keys of the account's identity: it is
    /// not verified, and there is no recovery key that holds them. A recovery key made now would
    /// lack them, and ask for itself for ever.
    #[must_use]
    pub fn needs_another_session(&self) -> bool {
        let recovery = self.status.as_ref().map(|status| status.recovery);
        self.session_verified == Some(false) && recovery == Some(RecoveryStatus::Disabled)
    }
}

/// Why a verification or recovery call failed, in a form a GUI can match on. The `Display`
/// text is what to show the user; the cause is in the core's log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncryptionFailure {
    InvalidRecoveryKey,
    EmptyRecoveryKey,
    NoRecovery,
    BackupExists,
    NoVerification,
    NotDirect {
        room_id: String,
    },
    InvalidUserId {
        user_id: String,
    },
    OwnUserId,
    UnknownRoom {
        room_id: String,
    },
    NotSignedIn,
    SessionEnded,
    /// Another recovery operation or verification step is still running.
    Busy,
    Failed {
        operation: &'static str,
    },
}

impl fmt::Display for EncryptionFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRecoveryKey => f.write_str(tr!("The recovery key or passphrase is not valid.")),
            Self::EmptyRecoveryKey => f.write_str(tr!("Enter your recovery key or passphrase first.")),
            Self::NoRecovery => f.write_str(tr!("This account has no recovery key set up yet.")),
            Self::BackupExists => f.write_str(
                tr!("A key backup already exists on your server. Restore from its recovery key instead."),
            ),
            Self::NoVerification => f.write_str(tr!("There is no verification to do that on.")),
            Self::NotDirect { .. } => {
                f.write_str(tr!("Only a direct message with one other person can verify them."))
            }
            Self::InvalidUserId { user_id } => write!(
                f,
                "{}", tr!("{user_id} is not a Matrix user id. It looks like @name:server.", user_id = user_id)
            ),
            Self::OwnUserId => f.write_str(
                tr!("A direct message needs someone other than you. Enter their user id."),
            ),
            Self::UnknownRoom { room_id } => write!(f, "{}", tr!("There is no room {room_id}.", room_id = room_id)),
            Self::NotSignedIn => f.write_str(tr!("Sign in first.")),
            Self::SessionEnded => f.write_str(tr!("Your session has ended. Sign in again.")),
            Self::Busy => f.write_str(tr!("Wait for the current step to finish.")),
            Self::Failed { operation } => f.write_str(&tr!(
                "{operation} failed. The log has details.",
                operation = tr(operation)
            )),
        }
    }
}

impl std::error::Error for EncryptionFailure {}

/// Verification and recovery. Every method needs the signed-in session token.
pub trait EncryptionApi: Sized {
    fn encryption(&self) -> &Observable<EncryptionVm>;

    /// Read the encryption status again.
    fn refresh_encryption(&self, session: &Session<SignedIn>) -> BoxFuture<()>;

    /// Take what the client reported since the last call: a status change, a verification
    /// request from another session or person, a step of the running flow. Never blocks.
    fn poll_encryption(&self, session: &Session<SignedIn>);

    /// Ask for a verification. The flow then shows up in the view-model; a request that
    /// could not be made shows up as its `error`. Does nothing while a flow is running.
    fn start_verification(&self, session: &Session<SignedIn>, with: VerifyWith) -> BoxFuture<()>;

    /// Ask `person` to verify. Same as [`EncryptionApi::start_verification`] with
    /// [`DirectPerson::verify_with`]: the flow shows up in the view-model.
    fn verify_user(&self, session: &Session<SignedIn>, person: &DirectPerson) -> BoxFuture<()> {
        self.start_verification(session, person.verify_with())
    }

    /// Take the new identity of `user`, one of [`ChangedIdentities::people`], as theirs without
    /// verifying it; if they had been verified, that is withdrawn. They then leave the list, and
    /// messages that waited for this are sent. A failure shows up as the list's `error`.
    fn accept_identity(&self, session: &Session<SignedIn>, user: &UserId) -> BoxFuture<()>;

    /// Take a step in the running verification. A failure shows up as the flow's `error`.
    fn verification_step(
        &self,
        session: &Session<SignedIn>,
        command: VerificationCommand,
    ) -> BoxFuture<()>;

    /// Turn on recovery and key backup, optionally behind a passphrase. The key returned is
    /// the only copy.
    fn setup_recovery(
        &self,
        session: &Session<SignedIn>,
        passphrase: Option<RecoveryKey>,
    ) -> BoxFuture<Result<RecoveryKey, EncryptionFailure>>;

    /// Restore secrets and room keys from a recovery key or the passphrase set with it.
    fn restore_recovery(
        &self,
        session: &Session<SignedIn>,
        key: RecoveryKey,
    ) -> BoxFuture<Result<(), EncryptionFailure>>;

    /// Forget everything about the account, after signing out.
    fn forget_encryption(&self);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::RoomId;

    #[test]
    fn debug_of_a_recovery_key_names_the_type_and_hides_the_key() {
        let key = RecoveryKey::new("EsTc invented key words".to_owned());
        let shown = format!("{key:?}");
        assert!(shown.contains("RecoveryKey"), "{shown}");
        assert!(!shown.contains("invented"), "{shown}");
        assert!(!shown.contains("EsTc"), "{shown}");
    }

    #[test]
    fn only_done_and_cancelled_verifications_are_terminal() {
        let cancelled = VerificationState::Cancelled {
            reason: CancelReason::Timeout,
            by_us: false,
        };
        assert!(VerificationState::Done.is_terminal());
        assert!(cancelled.is_terminal());
        assert!(!VerificationState::Waiting.is_terminal());
        assert!(!VerificationState::QrScanned.is_terminal());
        assert!(!VerificationState::Confirmed.is_terminal());
    }

    fn rooms() -> Vec<RoomRow> {
        vec![
            RoomRow::new(RoomId::new("!team:example.org"), "Team"),
            RoomRow {
                kind: RoomKind::Direct,
                ..RoomRow::new(RoomId::new("!ana:example.org"), "Ana")
            },
        ]
    }

    #[test]
    fn an_open_direct_message_offers_its_person_and_a_way_to_verify() {
        let person = direct_person(Some("!ana:example.org"), &rooms()).expect("a person");
        assert_eq!(person.name, "Ana");
        assert_eq!(
            person.verify_with(),
            VerifyWith::DirectMessage {
                room_id: "!ana:example.org".to_owned()
            }
        );
    }

    #[test]
    fn no_person_is_offered_for_a_room_a_missing_room_or_no_room() {
        assert_eq!(direct_person(Some("!team:example.org"), &rooms()), None);
        assert_eq!(direct_person(Some("!gone:example.org"), &rooms()), None);
        assert_eq!(direct_person(None, &rooms()), None);
    }

    #[test]
    fn the_backup_line_says_how_many_keys_are_safe_and_what_opens_them() {
        let on = |saved, left| BackupStatus::Enabled { saved, left }.words();
        assert_eq!(
            on(Some(1_234_567), Some(0)),
            "Key backup: on. Your server holds 1,234,567 message keys, and only your recovery key opens them."
        );
        assert_eq!(
            on(Some(1), Some(0)),
            "Key backup: on. Your server holds 1 message key, and only your recovery key opens it."
        );
        assert_eq!(on(Some(9), Some(1)), "Key backup: on, 1 message key still to save.");
        assert_eq!(
            on(None, None),
            "Key backup: on. Your server holds your message keys, and only your recovery key opens them."
        );
        assert!(
            BackupStatus::Locked { saved: Some(999) }
                .words()
                .contains("999 message keys, but this device needs your recovery key")
        );
        assert!(
            BackupStatus::Restoring { total: Some(1_000) }
                .words()
                .contains("downloading 1,000 message keys")
        );
        assert!(BackupStatus::Disabled.words().contains("off"));
    }
}
