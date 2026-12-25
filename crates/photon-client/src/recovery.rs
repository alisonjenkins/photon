//! Key backup and recovery: set up, restore from a recovery key or passphrase, and report
//! whether older message history can be read.

use futures_util::{FutureExt, Stream, StreamExt, stream};
use matrix_sdk::Client;
use matrix_sdk::encryption::backups::{BackupState, UploadState};
use matrix_sdk::encryption::recovery::RecoveryError;
use matrix_sdk::encryption::VerificationState;
use matrix_sdk::encryption::recovery::RecoveryState;
use matrix_sdk::ruma::api::client::backup::get_latest_backup_info;

use crate::{CorrelationId, RecoveryRestoreError, RecoverySetupError};

pub use photon_api::encryption::{
    BackupStatus, EncryptionStatus, OlderHistory, RecoveryKey, RecoveryStatus,
};

/// The key backup on the homeserver.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ServerBackup {
    /// How many keys it holds.
    pub saved: u64,
}

/// Pure mappings from the SDK's states to ours. Public for the tests only.
#[doc(hidden)]
pub mod mapping {
    use matrix_sdk::encryption::backups::BackupState;
    use matrix_sdk::encryption::recovery::{RecoveryError, RecoveryState};
    use matrix_sdk::encryption::secret_storage::SecretStorageError;

    use matrix_sdk::encryption::backups::UploadState;

    use super::{BackupStatus, OlderHistory, RecoveryStatus, ServerBackup};
    use crate::{RecoveryRestoreError, RecoverySetupError};

    #[must_use]
    pub const fn recovery_status(state: RecoveryState) -> RecoveryStatus {
        match state {
            RecoveryState::Unknown => RecoveryStatus::Unknown,
            RecoveryState::Enabled => RecoveryStatus::Enabled,
            RecoveryState::Disabled => RecoveryStatus::Disabled,
            RecoveryState::Incomplete => RecoveryStatus::Incomplete,
        }
    }

    /// Where the backup stands. `server` is what the homeserver said of it, `None` when it was
    /// not asked or did not answer. A backup that is still being created, enabled or removed
    /// is not active yet.
    #[must_use]
    pub const fn backup_status(
        state: BackupState,
        server: Option<ServerBackup>,
        left: Option<u64>,
    ) -> BackupStatus {
        let saved = match server {
            Some(ServerBackup { saved }) => Some(saved),
            None => None,
        };
        match state {
            BackupState::Enabled => BackupStatus::Enabled { saved, left },
            BackupState::Downloading => BackupStatus::Restoring { total: saved },
            BackupState::Unknown if saved.is_some() => BackupStatus::Locked { saved },
            _ => BackupStatus::Disabled,
        }
    }

    /// How many of this device's keys the backup does not hold yet, as far as `upload` tells.
    #[must_use]
    pub fn left(upload: &UploadState) -> Option<u64> {
        match upload {
            UploadState::Uploading(counts) => {
                u64::try_from(counts.total.saturating_sub(counts.backed_up)).ok()
            }
            UploadState::Done => Some(0),
            UploadState::Idle | UploadState::Error => None,
        }
    }

    #[must_use]
    pub const fn older_history(recovery: RecoveryStatus, backup: &BackupStatus) -> OlderHistory {
        match (recovery, backup) {
            (RecoveryStatus::Enabled, _)
            | (_, BackupStatus::Enabled { .. } | BackupStatus::Restoring { .. }) => {
                OlderHistory::Available
            }
            (_, BackupStatus::Locked { .. })
            | (RecoveryStatus::Incomplete, BackupStatus::Disabled) => OlderHistory::NeedsKey,
            (RecoveryStatus::Disabled, BackupStatus::Disabled) => OlderHistory::Unavailable,
            (RecoveryStatus::Unknown, BackupStatus::Disabled) => OlderHistory::Unknown,
        }
    }

    #[must_use]
    pub fn setup_error(source: RecoveryError) -> RecoverySetupError {
        match source {
            RecoveryError::BackupExistsOnServer => RecoverySetupError::BackupExists,
            other => RecoverySetupError::Setup { source: other },
        }
    }

    #[must_use]
    pub fn restore_error(source: RecoveryError) -> RecoveryRestoreError {
        match source {
            RecoveryError::SecretStorage(SecretStorageError::MissingKeyInfo { .. }) => {
                RecoveryRestoreError::NoRecovery
            }
            RecoveryError::SecretStorage(SecretStorageError::SecretStorageKey(_)) => {
                RecoveryRestoreError::InvalidKey
            }
            other => RecoveryRestoreError::Restore { source: other },
        }
    }
}

/// Whether the account's own identity vouches for this session; `None` while the SDK does not
/// know, as before the first sync.
#[must_use]
pub fn session_verified(client: &Client) -> Option<bool> {
    match client.encryption().verification_state().get() {
        VerificationState::Unknown => None,
        VerificationState::Verified => Some(true),
        VerificationState::Unverified => Some(false),
    }
}

/// Read the current encryption status.
#[tracing::instrument(name = "recovery.status", skip_all, fields(session_id = %session_id))]
pub async fn status(client: &Client, session_id: &CorrelationId) -> EncryptionStatus {
    let encryption = client.encryption();
    let recovery = mapping::recovery_status(encryption.recovery().state());
    let backup_state = encryption.backups().state();
    // Asked also while this device has no backup key: there may be a backup it cannot open.
    let server = if client.user_id().is_some()
        && matches!(
            backup_state,
            BackupState::Enabled | BackupState::Downloading | BackupState::Unknown
        ) {
        server_backup(client).await
    } else {
        None
    };
    let left = uploads(client)
        .next()
        .now_or_never()
        .flatten()
        .and_then(|upload| mapping::left(&upload));
    let backup = mapping::backup_status(backup_state, server, left);
    let older_history = mapping::older_history(recovery, &backup);
    EncryptionStatus {
        recovery,
        backup,
        older_history,
    }
}

/// What the homeserver says of its key backup; `None` when it has none or does not answer.
async fn server_backup(client: &Client) -> Option<ServerBackup> {
    client
        .send(get_latest_backup_info::v3::Request::new())
        .await
        .inspect_err(|error| tracing::debug!(%error, "no key backup read"))
        .ok()
        .map(|info| ServerBackup {
            saved: info.count.into(),
        })
}

/// How the upload of this device's keys goes, starting with where it is.
fn uploads(client: &Client) -> impl Stream<Item = UploadState> + use<> {
    // Only awaiting it would start an upload; its progress is there without.
    client
        .encryption()
        .backups()
        .wait_for_steady_state()
        .subscribe_to_progress()
        .filter_map(|upload| std::future::ready(upload.ok()))
}

/// What can change the status.
enum Change {
    /// The recovery or backup state: everything is read again.
    State,
    /// Keys went up. The homeserver is not asked about that, as it happens all the time.
    Left(u64),
}

/// Changes to the status, starting with the current one.
pub fn status_changes(
    client: &Client,
    session_id: &CorrelationId,
) -> impl Stream<Item = EncryptionStatus> + use<> {
    let encryption = client.encryption();
    let recovery = encryption.recovery().state_stream().map(|_| Change::State);
    let backup = encryption.backups().state_stream().map(|_| Change::State);
    let left = uploads(client)
        .filter_map(|upload| std::future::ready(mapping::left(&upload).map(Change::Left)));
    let changes = stream::once(std::future::ready(Change::State))
        .chain(stream::select(stream::select(recovery, backup), left));
    let (client, session_id) = (client.clone(), session_id.clone());
    stream::unfold(
        (Box::pin(changes), None::<EncryptionStatus>),
        move |(mut changes, mut shown)| {
            let (client, session_id) = (client.clone(), session_id.clone());
            async move {
                loop {
                    let next = match (changes.next().await?, &shown) {
                        (Change::Left(left), Some(shown)) => with_left(shown, left),
                        (Change::State | Change::Left(_), _) => status(&client, &session_id).await,
                    };
                    if shown.as_ref() != Some(&next) {
                        shown = Some(next.clone());
                        return Some((next, (changes, shown)));
                    }
                }
            }
        },
    )
}

/// `status` once `now` of this device's keys are left to back up.
fn with_left(status: &EncryptionStatus, now: u64) -> EncryptionStatus {
    let mut status = status.clone();
    if let BackupStatus::Enabled { saved, left } = &mut status.backup {
        // Those that went up since are on the server too.
        *saved = saved.map(|saved| saved.saturating_add(left.unwrap_or(now).saturating_sub(now)));
        *left = Some(now);
    }
    status
}

/// Follows [`status_changes`] for one client until dropped, so the app learns when the SDK
/// settles the status after sign-in (a new device often reads `Unknown` first, `Incomplete` a
/// moment later).
#[derive(Debug)]
pub struct StatusWatch {
    changes: tokio::sync::mpsc::UnboundedReceiver<EncryptionStatus>,
    _task: crate::rooms::TaskGuard,
}

impl StatusWatch {
    /// Start following `client`'s status. The first change reported is the current status.
    #[must_use]
    pub fn start(client: &Client, session_id: &CorrelationId) -> Self {
        let (tx, changes) = tokio::sync::mpsc::unbounded_channel();
        let stream = status_changes(client, session_id);
        let task = crate::rooms::spawn_guarded(async move {
            let mut stream = std::pin::pin!(stream);
            while let Some(status) = stream.next().await {
                if tx.send(status).is_err() {
                    return;
                }
                photon_platform::ui_wake::request();
            }
        });
        Self {
            changes,
            _task: task,
        }
    }

    /// The latest status change not read yet. Never blocks.
    pub fn try_next(&mut self) -> Option<EncryptionStatus> {
        let mut latest = None;
        while let Ok(status) = self.changes.try_recv() {
            latest = Some(status);
        }
        latest
    }
}

/// Turn on recovery and key backup. The returned key is the only copy.
///
/// # Errors
/// See [`RecoverySetupError`].
#[tracing::instrument(name = "recovery.setup", skip_all, fields(session_id = %session_id))]
pub async fn setup(
    client: &Client,
    session_id: &CorrelationId,
    passphrase: Option<&RecoveryKey>,
) -> Result<RecoveryKey, RecoverySetupError> {
    let recovery = client.encryption().recovery();
    let enable = recovery.enable();
    let enable = match passphrase {
        Some(p) => enable.with_passphrase(p.expose()),
        None => enable,
    };
    enable
        .await
        .map(RecoveryKey::new)
        .map_err(mapping::setup_error)
}

/// Restore secrets and room keys from a recovery key or passphrase.
///
/// # Errors
/// See [`RecoveryRestoreError`].
#[tracing::instrument(name = "recovery.restore", skip_all, fields(session_id = %session_id))]
pub async fn restore(
    client: &Client,
    session_id: &CorrelationId,
    key: &RecoveryKey,
) -> Result<(), RecoveryRestoreError> {
    client
        .encryption()
        .recovery()
        .recover(key.expose())
        .await
        .map_err(mapping::restore_error)
}

/// Whether `key` is the account's recovery key or its passphrase. Nothing changes: the secret
/// storage is opened and its secrets are left alone.
///
/// # Errors
/// [`RecoveryRestoreError::NoRecovery`] when the account has no recovery key, and
/// [`RecoveryRestoreError::Restore`] when the homeserver could not be asked.
#[tracing::instrument(name = "recovery.check", skip_all, fields(session_id = %session_id))]
pub async fn check(
    client: &Client,
    session_id: &CorrelationId,
    key: &RecoveryKey,
) -> Result<bool, RecoveryRestoreError> {
    let storage = client.encryption().secret_storage();
    match storage.open_secret_store(key.expose()).await {
        Ok(_) => Ok(true),
        Err(error) => match mapping::restore_error(RecoveryError::SecretStorage(error)) {
            RecoveryRestoreError::InvalidKey => Ok(false),
            error => Err(error),
        },
    }
}

/// Replace the recovery key: the old one stops working. The returned key is the only copy.
///
/// # Errors
/// [`RecoverySetupError::NotEnabled`] when this session does not hold every secret, because the
/// new store would then lack the missing ones.
#[tracing::instrument(name = "recovery.reset", skip_all, fields(session_id = %session_id))]
pub async fn reset(
    client: &Client,
    session_id: &CorrelationId,
    passphrase: Option<&RecoveryKey>,
) -> Result<RecoveryKey, RecoverySetupError> {
    let recovery = client.encryption().recovery();
    if recovery.state() != RecoveryState::Enabled {
        return Err(RecoverySetupError::NotEnabled);
    }
    let reset = recovery.reset_key();
    let reset = match passphrase {
        Some(p) => reset.with_passphrase(p.expose()),
        None => reset,
    };
    reset
        .await
        .map(RecoveryKey::new)
        .map_err(mapping::setup_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_that_go_up_count_as_saved_without_asking_the_homeserver() {
        let status = |saved, left| EncryptionStatus {
            recovery: RecoveryStatus::Enabled,
            backup: BackupStatus::Enabled { saved, left },
            older_history: OlderHistory::Available,
        };
        let first = with_left(&status(Some(100), None), 30);
        assert_eq!(first, status(Some(100), Some(30)));
        let then = with_left(&first, 10);
        assert_eq!(then, status(Some(120), Some(10)));
        // New keys to save do not take away from those that are.
        assert_eq!(with_left(&then, 11), status(Some(120), Some(11)));
        assert_eq!(with_left(&status(None, None), 0), status(None, Some(0)));
    }
}
