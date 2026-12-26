//! Encryption status, verification and recovery.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use photon_core::client_port::EncryptionPort;

impl EncryptionPort for WebClientPort {
    fn encryption_status(&self) -> BoxFuture<'static, Result<EncryptionStatus, ClientPortError>> {
        self.forward("Reading the encryption status", |port| {
            port.encryption_status()
        })
    }

    fn start_verification(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Starting verification", |port| port.start_verification())
    }

    fn start_user_verification(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Starting verification", move |port| {
            port.start_user_verification(room_id)
        })
    }

    fn start_person_verification(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Starting verification", move |port| {
            port.start_person_verification(user_id)
        })
    }

    fn poll_changed_identities(&self) -> Option<IdentitiesUpdate> {
        self.next(|inbox| &inbox.identities)
    }

    fn accept_identity(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Accepting the new identity", move |port| {
            port.accept_identity(user_id)
        })
    }

    fn verification_command(
        &self,
        command: VerificationCommand,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Verifying", move |port| port.verification_command(command))
    }

    fn poll_verification(&self) -> Option<VerificationUpdate> {
        self.next(|inbox| &inbox.verification)
    }

    fn setup_recovery(
        &self,
        passphrase: Option<RecoveryKey>,
    ) -> BoxFuture<'static, Result<RecoveryKey, ClientPortError>> {
        self.forward("Setting up recovery", move |port| {
            port.setup_recovery(passphrase)
        })
    }

    fn restore_recovery(
        &self,
        key: RecoveryKey,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Restoring from the recovery key", move |port| {
            port.restore_recovery(key)
        })
    }

    fn change_recovery_key(
        &self,
        passphrase: Option<RecoveryKey>,
    ) -> BoxFuture<'static, Result<RecoveryKey, ClientPortError>> {
        self.forward("Changing the recovery key", move |port| {
            port.change_recovery_key(passphrase)
        })
    }
    fn check_recovery_key(
        &self,
        key: RecoveryKey,
    ) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        self.forward("Checking the recovery key", move |port| {
            port.check_recovery_key(key)
        })
    }

    fn poll_encryption_status(&self) -> Option<EncryptionStatus> {
        self.here()?.poll_encryption_status()
    }

    fn session_verified(&self) -> Option<bool> {
        self.here()?.session_verified()
    }
}
