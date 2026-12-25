//! Encryption status, verification and recovery.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

use super::*;
use crate::client_port::EncryptionPort;
#[cfg(not(target_arch = "wasm32"))]
use crate::client_port::ImportedKeys;

impl EncryptionPort for RealPort {
    fn poll_encryption_status(&self) -> Option<EncryptionStatus> {
        self.inner.live().as_mut()?.encryption.try_next()
    }

    fn encryption_status(&self) -> BoxFuture<'static, Result<EncryptionStatus, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            Ok(recovery::status(&signed_in.client, &signed_in.session_id).await)
        })
    }

    fn session_verified(&self) -> Option<bool> {
        let signed_in = self.inner.signed_in().ok()?;
        photon_client::session_verified(&signed_in.client)
    }

    fn start_verification(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            let own = signed_in.session.meta.user_id.clone();
            let handle =
                VerificationHandle::request_user(&signed_in.client, &signed_in.session_id, &own)
                    .await
                    .map_err(|error| ClientPortError::Failed {
                        operation: "Starting verification",
                        source: cause(&error),
                    })?;
            inner.track_verification(handle, String::new(), true);
            Ok(())
        })
    }

    fn poll_changed_identities(&self) -> Option<IdentitiesUpdate> {
        let mut live = self.inner.live();
        let open = live.as_mut()?.timeline.as_mut()?;
        let people = open.identities.try_latest()?;
        let room_id = open.room_id.clone();
        drop(live);
        Some(IdentitiesUpdate { room_id, people })
    }

    fn accept_identity(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            accept_identity(&signed_in.client, &user_id)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Accepting the new identity",
                    source: cause(&error),
                })
        })
    }

    fn start_person_verification(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            let handle = VerificationHandle::request_user(
                &signed_in.client,
                &signed_in.session_id,
                &user_id,
            )
            .await
            .map_err(|error| ClientPortError::Failed {
                operation: "Starting verification",
                source: cause(&error),
            })?;
            inner.track_verification(handle, user_id, false);
            Ok(())
        })
    }

    fn start_user_verification(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            let target = verification::direct_target(&signed_in.client, &room_id)
                .map_err(|_| ClientPortError::NotDirect { room_id })?;
            let handle = VerificationHandle::request_user(
                &signed_in.client,
                &signed_in.session_id,
                target.as_str(),
            )
            .await
            .map_err(|error| ClientPortError::Failed {
                operation: "Starting verification",
                source: cause(&error),
            })?;
            let other = handle.other_user_id();
            inner.track_verification(handle, other, false);
            Ok(())
        })
    }

    fn verification_command(
        &self,
        command: VerificationCommand,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let handle = inner
                .live()
                .as_ref()
                .ok_or(ClientPortError::NotSignedIn)?
                .verification
                .as_ref()
                .map(|active| active.handle.clone())
                .ok_or(ClientPortError::NoVerification)?;
            let done = match command {
                VerificationCommand::Accept => handle.accept().await,
                VerificationCommand::StartSas => handle.start_sas().await,
                VerificationCommand::Confirm => handle.confirm().await,
                VerificationCommand::Mismatch => handle.mismatch().await,
                VerificationCommand::Cancel => handle.cancel().await,
            };
            done.map_err(|error| ClientPortError::Failed {
                operation: "Verifying",
                source: cause(&error),
            })
        })
    }

    #[allow(
        clippy::significant_drop_tightening,
        reason = "the returned update borrows nothing; the guard guards all the fields it reads"
    )]
    fn poll_verification(&self) -> Option<VerificationUpdate> {
        let mut guard = self.inner.live();
        let live = guard.as_mut()?;
        if let Some(update) = live.pending.pop_front() {
            return Some(update);
        }
        // Polled with the UI's waker, so a request or state change that arrives later wakes the
        // UI instead of waiting for it to poll.
        if let Some(Some(handle)) = ui_wake::poll_once(|cx| live.incoming.poll_recv(cx)) {
            // A flow that is still running keeps the screen; the newer request is dropped.
            if live.verification.is_some() {
                tracing::info!("verification request ignored: another flow is running");
            } else {
                let update = VerificationUpdate::Began {
                    other_user_id: handle.other_user_id(),
                    we_started: handle.we_started(),
                    is_self: handle.is_self_verification(),
                };
                live.verification = Some(ActiveVerification {
                    states: handle.states(),
                    handle,
                });
                return Some(update);
            }
        }
        let active = live.verification.as_mut()?;
        match ui_wake::poll_once(|cx| active.states.poll_next_unpin(cx)) {
            Some(Some(state)) => {
                if state.is_terminal() {
                    live.verification = None;
                }
                Some(VerificationUpdate::State(state))
            }
            Some(None) => {
                live.verification = None;
                None
            }
            None => None,
        }
    }

    fn setup_recovery(
        &self,
        passphrase: Option<RecoveryKey>,
    ) -> BoxFuture<'static, Result<RecoveryKey, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            recovery::setup(
                &signed_in.client,
                &signed_in.session_id,
                passphrase.as_ref(),
            )
            .await
            .map_err(|error| match error {
                RecoverySetupError::BackupExists => ClientPortError::BackupExists,
                other => ClientPortError::Failed {
                    operation: "Setting up the key backup",
                    source: cause(&other),
                },
            })
        })
    }

    fn restore_recovery(
        &self,
        key: RecoveryKey,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            recovery::restore(&signed_in.client, &signed_in.session_id, &key)
                .await
                .map_err(|error| match error {
                    RecoveryRestoreError::InvalidKey => ClientPortError::InvalidRecoveryKey,
                    RecoveryRestoreError::NoRecovery => ClientPortError::NoRecovery,
                    other @ RecoveryRestoreError::Restore { .. } => ClientPortError::Failed {
                        operation: "Restoring from the recovery key",
                        source: cause(&other),
                    },
                })
        })
    }

    fn change_recovery_key(
        &self,
        passphrase: Option<RecoveryKey>,
    ) -> BoxFuture<'static, Result<RecoveryKey, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            recovery::reset(
                &signed_in.client,
                &signed_in.session_id,
                passphrase.as_ref(),
            )
            .await
            .map_err(|error| match error {
                RecoverySetupError::NotEnabled => ClientPortError::NoRecovery,
                other => ClientPortError::Failed {
                    operation: "Changing the recovery key",
                    source: cause(&other),
                },
            })
        })
    }

    fn check_recovery_key(
        &self,
        key: RecoveryKey,
    ) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            recovery::check(&signed_in.client, &signed_in.session_id, &key)
                .await
                .map_err(|error| match error {
                    RecoveryRestoreError::NoRecovery => ClientPortError::NoRecovery,
                    other => ClientPortError::Failed {
                        operation: "Checking the recovery key",
                        source: cause(&other),
                    },
                })
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn export_room_keys(
        &self,
        path: PathBuf,
        passphrase: RecoveryKey,
        room: Option<photon_api::RoomId>,
    ) -> BoxFuture<'static, Result<usize, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::room_keys::export(
                &signed_in.client,
                &signed_in.session_id,
                path,
                &passphrase,
                room.as_ref().map(photon_api::RoomId::as_str),
            )
            .await
            .map_err(|error| ClientPortError::Failed {
                operation: "Exporting the room keys",
                source: cause(&error),
            })
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn import_room_keys(
        &self,
        path: PathBuf,
        passphrase: RecoveryKey,
    ) -> BoxFuture<'static, Result<ImportedKeys, ClientPortError>> {
        use photon_client::room_keys::ImportError;
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::room_keys::import(
                &signed_in.client,
                &signed_in.session_id,
                path,
                &passphrase,
            )
            .await
            .map(|found| ImportedKeys {
                new: found.new,
                total: found.total,
            })
            .map_err(|error| match error {
                ImportError::NotAnExport(_) | ImportError::TooLarge => {
                    ClientPortError::NotAKeyExport
                }
                ImportError::WrongPassphrase => ClientPortError::WrongExportPassphrase,
                ImportError::Read(_) | ImportError::Import(_) => ClientPortError::Failed {
                    operation: "Importing room keys",
                    source: cause(&error),
                },
            })
        })
    }
}
