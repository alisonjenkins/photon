//! Encryption status, verification and recovery.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use std::path::PathBuf;

use photon_platform::BoxFuture;

use super::*;

/// Encryption status, verification and recovery.
/// Part of [`ClientPort`].
pub trait EncryptionPort {
    /// The encryption status, once each time the SDK reports a change to recovery or key
    /// backup; `None` when nothing changed since the last call or nobody is signed in. Never
    /// blocks. [`Self::encryption_status`] reads it on demand; this follows it.
    fn poll_encryption_status(&self) -> Option<EncryptionStatus> {
        None
    }

    /// Read whether recovery and key backup are set up and whether older history can be read.
    fn encryption_status(&self) -> BoxFuture<'static, Result<EncryptionStatus, ClientPortError>>;

    /// Ask this account's other sessions to verify this one. The flow shows up through
    /// [`Self::poll_verification`].
    fn start_verification(&self) -> BoxFuture<'static, Result<(), ClientPortError>>;

    /// Ask the other person in the direct message `room_id` to verify. The flow shows up
    /// through [`Self::poll_verification`].
    fn start_user_verification(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = room_id;
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Verifying someone else",
            })
        })
    }

    /// Take a step in the running verification. The new state shows up through
    /// [`Self::poll_verification`].
    fn verification_command(
        &self,
        command: VerificationCommand,
    ) -> BoxFuture<'static, Result<(), ClientPortError>>;

    /// The next change to the running verification, or a request that arrived from another
    /// session or user, or `None` when nothing is waiting. Never blocks.
    fn poll_verification(&self) -> Option<VerificationUpdate>;

    /// Turn on recovery and key backup, optionally protected by a passphrase. The returned
    /// key is the only copy; the caller shows it once.
    fn setup_recovery(
        &self,
        passphrase: Option<RecoveryKey>,
    ) -> BoxFuture<'static, Result<RecoveryKey, ClientPortError>>;

    /// Restore secrets and room keys from a recovery key or the passphrase set with it.
    fn restore_recovery(&self, key: RecoveryKey)
    -> BoxFuture<'static, Result<(), ClientPortError>>;

    /// Replace the recovery key, optionally with one protected by a passphrase. The old key
    /// stops working and the returned one is the only copy.
    fn change_recovery_key(
        &self,
        passphrase: Option<RecoveryKey>,
    ) -> BoxFuture<'static, Result<RecoveryKey, ClientPortError>> {
        drop(passphrase);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Changing the recovery key",
            })
        })
    }

    /// Write the room keys this session holds to `path`, behind `passphrase`, in the format
    /// every Matrix client reads. Overwrites the file.
    fn export_room_keys(
        &self,
        path: PathBuf,
        passphrase: RecoveryKey,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        drop((path, passphrase));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Exporting the room keys",
            })
        })
    }
}

impl<T: EncryptionPort + ?Sized> EncryptionPort for std::sync::Arc<T> {
    fn poll_encryption_status(&self) -> Option<EncryptionStatus> {
        (**self).poll_encryption_status()
    }

    fn encryption_status(&self) -> BoxFuture<'static, Result<EncryptionStatus, ClientPortError>> {
        (**self).encryption_status()
    }

    fn start_verification(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).start_verification()
    }

    fn start_user_verification(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).start_user_verification(room_id)
    }

    fn verification_command(
        &self,
        command: VerificationCommand,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).verification_command(command)
    }

    fn poll_verification(&self) -> Option<VerificationUpdate> {
        (**self).poll_verification()
    }

    fn setup_recovery(
        &self,
        passphrase: Option<RecoveryKey>,
    ) -> BoxFuture<'static, Result<RecoveryKey, ClientPortError>> {
        (**self).setup_recovery(passphrase)
    }

    fn restore_recovery(
        &self,
        key: RecoveryKey,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).restore_recovery(key)
    }

    fn change_recovery_key(
        &self,
        passphrase: Option<RecoveryKey>,
    ) -> BoxFuture<'static, Result<RecoveryKey, ClientPortError>> {
        (**self).change_recovery_key(passphrase)
    }

    fn export_room_keys(
        &self,
        path: PathBuf,
        passphrase: RecoveryKey,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).export_room_keys(path, passphrase)
    }
}
