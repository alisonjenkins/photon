//! Encryption status, verification and recovery.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use std::path::PathBuf;

use photon_platform::BoxFuture;

use super::*;

/// What importing a file of room keys found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportedKeys {
    /// The keys this session did not have.
    pub new: usize,
    pub total: usize,
}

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

    /// Whether the account's own identity vouches for this session; `None` while that is not
    /// known or nobody is signed in. Never blocks.
    fn session_verified(&self) -> Option<bool> {
        None
    }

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

    /// Ask `user_id` to verify, in the direct message with them. The flow shows up through
    /// [`Self::poll_verification`].
    fn start_person_verification(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = user_id;
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Verifying someone else",
            })
        })
    }

    /// Whose identity changed in the open room, once each time that changes; `None` when it has
    /// not or no room is open. Never blocks.
    fn poll_changed_identities(&self) -> Option<IdentitiesUpdate> {
        None
    }

    /// Take the new identity of `user_id` as theirs, withdrawing that they were verified.
    fn accept_identity(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = user_id;
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Accepting the new identity",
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

    /// Whether `key` is the account's recovery key or its passphrase. Changes nothing.
    fn check_recovery_key(
        &self,
        key: RecoveryKey,
    ) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        drop(key);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Checking the recovery key",
            })
        })
    }

    /// Write the room keys this session holds, or only those of `room`, to `path`, behind
    /// `passphrase`, in the format every Matrix client reads. Overwrites the file. Returns how
    /// many keys it wrote.
    fn export_room_keys(
        &self,
        path: PathBuf,
        passphrase: RecoveryKey,
        room: Option<photon_api::RoomId>,
    ) -> BoxFuture<'static, Result<usize, ClientPortError>> {
        drop((path, passphrase, room));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Exporting the room keys",
            })
        })
    }

    /// Read the room keys in the file at `path`, which `passphrase` opens, into this session.
    fn import_room_keys(
        &self,
        path: PathBuf,
        passphrase: RecoveryKey,
    ) -> BoxFuture<'static, Result<ImportedKeys, ClientPortError>> {
        drop((path, passphrase));
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Importing room keys",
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

    fn session_verified(&self) -> Option<bool> {
        (**self).session_verified()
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

    fn start_person_verification(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).start_person_verification(user_id)
    }

    fn poll_changed_identities(&self) -> Option<IdentitiesUpdate> {
        (**self).poll_changed_identities()
    }

    fn accept_identity(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).accept_identity(user_id)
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

    fn check_recovery_key(
        &self,
        key: RecoveryKey,
    ) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        (**self).check_recovery_key(key)
    }

    fn export_room_keys(
        &self,
        path: PathBuf,
        passphrase: RecoveryKey,
        room: Option<photon_api::RoomId>,
    ) -> BoxFuture<'static, Result<usize, ClientPortError>> {
        (**self).export_room_keys(path, passphrase, room)
    }

    fn import_room_keys(
        &self,
        path: PathBuf,
        passphrase: RecoveryKey,
    ) -> BoxFuture<'static, Result<ImportedKeys, ClientPortError>> {
        (**self).import_room_keys(path, passphrase)
    }
}
