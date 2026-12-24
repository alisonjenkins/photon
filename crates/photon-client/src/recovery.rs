//! Key backup and recovery: set up, restore from a recovery key or passphrase, and report
//! whether older message history can be read.

use futures_util::{Stream, StreamExt, stream};
use matrix_sdk::Client;
use matrix_sdk::encryption::backups::BackupState;
use matrix_sdk::encryption::recovery::RecoveryError;
use matrix_sdk::encryption::recovery::RecoveryState;
use matrix_sdk::ruma::api::client::backup::get_latest_backup_info;

use crate::{CorrelationId, RecoveryRestoreError, RecoverySetupError};

pub use photon_api::encryption::{
    BackupStatus, EncryptionStatus, OlderHistory, RecoveryKey, RecoveryStatus,
};

/// Pure mappings from the SDK's states to ours. Public for the tests only.
#[doc(hidden)]
pub mod mapping {
    use matrix_sdk::encryption::backups::BackupState;
    use matrix_sdk::encryption::recovery::{RecoveryError, RecoveryState};
    use matrix_sdk::encryption::secret_storage::SecretStorageError;

    use super::{BackupStatus, OlderHistory, RecoveryStatus};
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

    /// A backup that is still being created, enabled or removed is not active yet.
    #[must_use]
    pub fn backup_status(state: BackupState, version: Option<String>) -> BackupStatus {
        match state {
            BackupState::Enabled => BackupStatus::Enabled { version },
            BackupState::Downloading => BackupStatus::Restoring {
                done: None,
                total: None,
            },
            _ => BackupStatus::Disabled,
        }
    }

    #[must_use]
    pub const fn older_history(recovery: RecoveryStatus, backup: &BackupStatus) -> OlderHistory {
        match (recovery, backup) {
            (RecoveryStatus::Enabled, _)
            | (_, BackupStatus::Enabled { .. } | BackupStatus::Restoring { .. }) => {
                OlderHistory::Available
            }
            (RecoveryStatus::Incomplete, BackupStatus::Disabled) => OlderHistory::NeedsKey,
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

/// Read the current encryption status.
#[tracing::instrument(name = "recovery.status", skip_all, fields(session_id = %session_id))]
pub async fn status(client: &Client, session_id: &CorrelationId) -> EncryptionStatus {
    let encryption = client.encryption();
    let recovery = mapping::recovery_status(encryption.recovery().state());
    let backup_state = encryption.backups().state();
    let version = if matches!(backup_state, BackupState::Enabled) {
        client
            .send(get_latest_backup_info::v3::Request::new())
            .await
            .ok()
            .map(|response| response.version)
    } else {
        None
    };
    let backup = mapping::backup_status(backup_state, version);
    let older_history = mapping::older_history(recovery, &backup);
    EncryptionStatus {
        recovery,
        backup,
        older_history,
    }
}

/// Changes to the status, starting with the current one.
pub fn status_changes(
    client: &Client,
    session_id: &CorrelationId,
) -> impl Stream<Item = EncryptionStatus> + use<> {
    let encryption = client.encryption();
    let recovery = encryption.recovery().state_stream().map(|_| ());
    let backup = encryption.backups().state_stream().map(|_| ());
    let client = client.clone();
    let session_id = session_id.clone();
    stream::once(std::future::ready(()))
        .chain(stream::select(recovery, backup))
        .then(move |()| {
            let client = client.clone();
            let session_id = session_id.clone();
            async move { status(&client, &session_id).await }
        })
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
