//! Encryption status, verification and recovery.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use std::path::PathBuf;

use super::*;
use crate::client_port::ImportedKeys;
use crate::client_port::{EncryptionPort, IdentitiesUpdate};

impl EncryptionPort for FakePort {
    fn poll_encryption_status(&self) -> Option<EncryptionStatus> {
        self.client.take_encryption_status_change()
    }

    fn encryption_status(&self) -> BoxFuture<'static, Result<EncryptionStatus, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .encryption_status()
                .await
                .map_err(|error| map_error("Reading the encryption status", error))
        })
    }

    fn session_verified(&self) -> Option<bool> {
        self.client.session_verified()
    }

    fn start_verification(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let client = self.client.clone();
        let port = self.clone();
        Box::pin(async move {
            let state = client
                .start_verification()
                .await
                .map_err(|error| map_error("Starting verification", error))?;
            port.push_verification(VerificationUpdate::Began {
                other_user_id: String::new(),
                we_started: true,
                is_self: true,
            });
            port.push_verification(VerificationUpdate::State(state));
            Ok(())
        })
    }

    fn poll_changed_identities(&self) -> Option<IdentitiesUpdate> {
        let room_id = self
            .timeline
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .room_id
            .clone()?;
        let people = self.client.take_changed_identities(&room_id)?;
        Some(IdentitiesUpdate { room_id, people })
    }

    fn accept_identity(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("accept_identity");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .accept_identity(&user_id)
                .await
                .map_err(|error| map_error("Accepting the new identity", error))
        })
    }

    fn start_person_verification(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let port = self.clone();
        Box::pin(async move {
            let state = port
                .client
                .start_verification()
                .await
                .map_err(|error| map_error("Starting verification", error))?;
            port.push_verification(VerificationUpdate::Began {
                other_user_id: user_id,
                we_started: true,
                is_self: false,
            });
            port.push_verification(VerificationUpdate::State(state));
            Ok(())
        })
    }

    fn start_user_verification(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let client = self.client.clone();
        let port = self.clone();
        Box::pin(async move {
            let (other_user_id, state) = client
                .start_user_verification(&room_id)
                .await
                .map_err(|error| map_error("Starting verification", error))?;
            port.push_verification(VerificationUpdate::Began {
                other_user_id,
                we_started: true,
                is_self: false,
            });
            port.push_verification(VerificationUpdate::State(state));
            Ok(())
        })
    }

    fn verification_command(
        &self,
        command: VerificationCommand,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let client = self.client.clone();
        let port = self.clone();
        Box::pin(async move {
            let state = match command {
                VerificationCommand::Accept => client.accept_verification().await,
                VerificationCommand::StartSas => client.start_sas().await,
                VerificationCommand::Confirm => client.confirm_verification().await,
                VerificationCommand::Mismatch => client.mismatch_verification().await,
                VerificationCommand::Cancel => client.cancel_verification().await,
            }
            .map_err(|error| map_error("Verifying", error))?;
            port.push_verification(VerificationUpdate::State(state));
            Ok(())
        })
    }

    fn poll_verification(&self) -> Option<VerificationUpdate> {
        if let Some(other_user_id) = self.client.take_incoming_verification() {
            self.push_verification(VerificationUpdate::Began {
                other_user_id,
                we_started: false,
                is_self: false,
            });
            self.push_verification(VerificationUpdate::State(VerificationState::Requested));
        }
        self.verification
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
    }

    fn setup_recovery(
        &self,
        passphrase: Option<RecoveryKey>,
    ) -> BoxFuture<'static, Result<RecoveryKey, ClientPortError>> {
        let client = self.client.clone();
        let injected = self.take_recovery_failure();
        Box::pin(async move {
            if let Some(error) = injected {
                return Err(error);
            }
            client
                .setup_recovery(passphrase.as_ref().map(RecoveryKey::expose))
                .await
                .map(RecoveryKey::new)
                .map_err(|error| map_error("Setting up the key backup", error))
        })
    }

    fn restore_recovery(
        &self,
        key: RecoveryKey,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let client = self.client.clone();
        let injected = self.take_recovery_failure();
        Box::pin(async move {
            if let Some(error) = injected {
                return Err(error);
            }
            client
                .recover(key.expose())
                .await
                .map_err(|error| map_error("Restoring from the recovery key", error))
        })
    }

    fn change_recovery_key(
        &self,
        passphrase: Option<RecoveryKey>,
    ) -> BoxFuture<'static, Result<RecoveryKey, ClientPortError>> {
        self.log_request("change_recovery_key");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .change_recovery_key(passphrase.as_ref().map(RecoveryKey::expose))
                .await
                .map(RecoveryKey::new)
                .map_err(|error| map_error("Changing the recovery key", error))
        })
    }

    fn check_recovery_key(
        &self,
        key: RecoveryKey,
    ) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        self.log_request("check_recovery_key");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .check_recovery_key(key.expose())
                .await
                .map_err(|error| map_error("Checking the recovery key", error))
        })
    }

    fn export_room_keys(
        &self,
        path: PathBuf,
        passphrase: RecoveryKey,
        room: Option<photon_api::RoomId>,
    ) -> BoxFuture<'static, Result<usize, ClientPortError>> {
        self.log_request("export_room_keys");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .export_room_keys(
                    &path,
                    passphrase.expose(),
                    room.as_ref().map(photon_api::RoomId::as_str),
                )
                .await
                .map_err(|error| map_error("Exporting the room keys", error))
        })
    }

    /// Any file but one that starts as an export does is refused, and any passphrase but
    /// "wrong" opens it.
    fn import_room_keys(
        &self,
        path: PathBuf,
        passphrase: RecoveryKey,
    ) -> BoxFuture<'static, Result<ImportedKeys, ClientPortError>> {
        self.log_request("import_room_keys");
        let client = self.client.clone();
        Box::pin(async move {
            let file = std::fs::read_to_string(path).unwrap_or_default();
            if !file.starts_with("-----BEGIN MEGOLM SESSION DATA-----") {
                return Err(ClientPortError::NotAKeyExport);
            }
            if passphrase.expose() == "wrong" {
                return Err(ClientPortError::WrongExportPassphrase);
            }
            client
                .import_room_keys()
                .map(|(new, total)| ImportedKeys { new, total })
                .map_err(|error| map_error("Importing room keys", error))
        })
    }
}

impl FakePort {
    /// Make the next setup or restore of the recovery key return `error`, without reaching the
    /// client, so a test can drive any port error through the core.
    pub fn fail_next_recovery(&self, error: ClientPortError) {
        *self
            .recovery_failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(error);
    }

    fn take_recovery_failure(&self) -> Option<ClientPortError> {
        self.recovery_failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}
