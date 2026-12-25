//! Verification and recovery, served through `EncryptionApi`.

use std::error::Error as _;
use std::sync::{Arc, Mutex, PoisonError};

use photon_api::Observable;
use photon_api::{RoomId, UserId};
use photon_api::encryption::{
    ChangedIdentity,
    EncryptionApi, EncryptionFailure, EncryptionVm, RecoveryBusy, RecoveryKey, VerificationCommand,
    VerificationSession, VerificationState, VerifyWith,
};
use photon_api::new_sessions::new_sessions_words;
use photon_api::session::{BoxFuture, Session, SignedIn};
use tracing::Instrument;

use crate::client_port::{
    ClientPortError, DevicesPort, EncryptionPort, IdentitiesUpdate, VerificationUpdate,
};
use crate::settings::sections::account::AccountPage;
use crate::sign_out::SignOutShared;
use crate::{Core, request_ui_wake};

/// What the encryption service shares with the futures it hands out.
#[derive(Debug)]
pub struct EncryptionShared {
    vm: Observable<EncryptionVm>,
    state: Mutex<EncryptionVm>,
    account: Arc<AccountPage>,
    sign_out: Arc<SignOutShared>,
}

impl EncryptionShared {
    pub fn new(account: Arc<AccountPage>, sign_out: Arc<SignOutShared>) -> Self {
        Self {
            vm: Observable::new(EncryptionVm::default(), request_ui_wake),
            state: Mutex::new(EncryptionVm::default()),
            account,
            sign_out,
        }
    }

    pub const fn vm(&self) -> &Observable<EncryptionVm> {
        &self.vm
    }

    /// Change the view-model under one lock. `change` says whether it changed anything; only
    /// then is a new snapshot published.
    fn with<R>(&self, change: impl FnOnce(&mut EncryptionVm) -> (bool, R)) -> R {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let (changed, result) = change(&mut state);
        if changed {
            self.account.encryption(state.status.as_ref());
            self.sign_out.encryption(state.status.as_ref());
            self.vm.publish(state.clone());
        }
        result
    }

    /// Show whether this session is `verified`, when that changed.
    fn session_verified(&self, verified: Option<bool>) {
        self.with(|vm| {
            let changed = vm.session_verified != verified;
            vm.session_verified = verified;
            (changed, ())
        });
    }

    fn update(&self, change: impl FnOnce(&mut EncryptionVm)) {
        self.with(|vm| {
            change(vm);
            (true, ())
        });
    }

    pub(crate) fn reset(&self) {
        self.update(|vm| *vm = EncryptionVm::default());
    }

    fn apply(&self, update: VerificationUpdate) {
        self.update(|vm| match update {
            VerificationUpdate::Began {
                other_user_id,
                we_started,
                is_self,
            } => {
                vm.verification.starting = false;
                vm.verification.starting_room = None;
                vm.verification.error = None;
                vm.verification.session = Some(VerificationSession {
                    other_user_id,
                    we_started,
                    is_self,
                    state: VerificationState::Requested,
                });
            }
            VerificationUpdate::State(state) => {
                if let Some(session) = vm.verification.session.as_mut() {
                    session.state = without_qr_bytes(state);
                }
            }
        });
    }

    /// Show the open room's people whose identity changed.
    fn identities(&self, update: IdentitiesUpdate) {
        let room = RoomId::new(update.room_id);
        let mut people: Vec<_> = update
            .people
            .into_iter()
            .map(|person| ChangedIdentity {
                user: UserId::new(person.user_id),
                name: person.name.into(),
                was_verified: person.was_verified,
            })
            .collect();
        people.sort_by_key(|person| !person.was_verified);
        self.with(|vm| {
            let list = &mut vm.identities;
            if list.room.as_ref() == Some(&room) && *list.people == *people {
                return (false, ());
            }
            if list.room.as_ref() != Some(&room) {
                list.error = None;
            }
            list.room = Some(room);
            list.people = people.into();
            (true, ())
        });
    }

    fn recovery_failed(&self, error: &ClientPortError, operation: &'static str, log: &str) {
        let failure = failure_of(error, operation);
        tracing::warn!(%error, cause = ?error.source(), "{log}");
        self.update(|vm| {
            vm.recovery.busy = None;
            vm.recovery.error = Some(failure);
        });
    }
}

/// QR bytes carry a one-time secret and no GUI draws them yet, so they are dropped here and
/// only the fact that a code is ready is kept.
fn without_qr_bytes(state: VerificationState) -> VerificationState {
    match state {
        VerificationState::ShowingQr(_) => VerificationState::ShowingQr(Vec::new()),
        other => other,
    }
}

/// Name the cause of `error` for a GUI. `operation` stands for the causes with no name of
/// their own.
fn failure_of(error: &ClientPortError, operation: &'static str) -> EncryptionFailure {
    match error {
        ClientPortError::InvalidRecoveryKey => EncryptionFailure::InvalidRecoveryKey,
        ClientPortError::EmptyRecoveryKey => EncryptionFailure::EmptyRecoveryKey,
        ClientPortError::NoRecovery => EncryptionFailure::NoRecovery,
        ClientPortError::BackupExists => EncryptionFailure::BackupExists,
        ClientPortError::NoVerification => EncryptionFailure::NoVerification,
        ClientPortError::NotDirect { room_id } => EncryptionFailure::NotDirect {
            room_id: room_id.clone(),
        },
        ClientPortError::InvalidUserId { user_id } => EncryptionFailure::InvalidUserId {
            user_id: user_id.clone(),
        },
        ClientPortError::OwnUserId => EncryptionFailure::OwnUserId,
        ClientPortError::UnknownRoom { room_id } => EncryptionFailure::UnknownRoom {
            room_id: room_id.clone(),
        },
        ClientPortError::NotSignedIn => EncryptionFailure::NotSignedIn,
        ClientPortError::SessionEnded => EncryptionFailure::SessionEnded,
        ClientPortError::Failed { operation, .. } | ClientPortError::Unsupported { operation } => {
            EncryptionFailure::Failed { operation }
        }
        _ => EncryptionFailure::Failed { operation },
    }
}

impl<P: DevicesPort + EncryptionPort> EncryptionApi for Core<P> {
    fn encryption(&self) -> &Observable<EncryptionVm> {
        self.encryption.vm()
    }

    fn refresh_encryption(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        let shared = std::sync::Arc::clone(&self.encryption);
        let read = self.port.encryption_status();
        self.encryption.session_verified(self.port.session_verified());
        Box::pin(
            async move {
                match read.await {
                    Ok(status) => {
                        tracing::info!(?status, "encryption status read");
                        shared.update(|vm| vm.status = Some(status));
                    }
                    Err(error) => {
                        tracing::warn!(%error, cause = ?error.source(), "encryption status not read");
                        let failure = failure_of(&error, "Reading the encryption status");
                        shared.update(|vm| vm.recovery.error = Some(failure));
                    }
                }
            }
            .instrument(tracing::info_span!("encryption.refresh")),
        )
    }

    fn poll_encryption(&self, session: &Session<SignedIn>) {
        let _span = tracing::debug_span!("encryption.poll").entered();
        if let Some(status) = self.port.poll_encryption_status() {
            tracing::info!(?status, "encryption status changed");
            self.encryption.update(|vm| vm.status = Some(status));
        }
        self.encryption.session_verified(self.port.session_verified());
        while let Some(devices) = self.port.poll_new_devices() {
            let untold = self.new_sessions.found(devices);
            if let Some(words) = new_sessions_words(&untold) {
                self.events.notify_new_session(words);
            }
        }
        self.look_at_key_reminder(session);
        while let Some(update) = self.port.poll_changed_identities() {
            self.encryption.identities(update);
        }
        while let Some(update) = self.port.poll_verification() {
            self.encryption.apply(update);
        }
    }

    fn start_verification(&self, _: &Session<SignedIn>, with: VerifyWith) -> BoxFuture<()> {
        let shared = std::sync::Arc::clone(&self.encryption);
        let room = match &with {
            VerifyWith::OwnSessions | VerifyWith::OneSession(_) | VerifyWith::Person(_) => None,
            VerifyWith::DirectMessage { room_id } => Some(room_id.clone()),
        };
        let allowed = shared.with(|vm| {
            let running = vm
                .verification
                .session
                .as_ref()
                .is_some_and(|session| !session.state.is_terminal());
            if vm.verification.starting || running {
                return (false, false);
            }
            vm.verification.starting = true;
            vm.verification.starting_room.clone_from(&room);
            vm.verification.error = None;
            vm.verification.session = None;
            (true, true)
        });
        if !allowed {
            return Box::pin(async {});
        }
        let started = match with {
            VerifyWith::OwnSessions => self.port.start_verification(),
            VerifyWith::OneSession(device) => self.port.start_device_verification(device.to_string()),
            VerifyWith::DirectMessage { room_id } => self.port.start_user_verification(room_id),
            VerifyWith::Person(user) => self.port.start_person_verification(user.to_string()),
        };
        Box::pin(
            async move {
                if let Err(error) = started.await {
                    tracing::warn!(%error, cause = ?error.source(), "verification not started");
                    let failure = failure_of(&error, "Starting verification");
                    shared.update(|vm| {
                        vm.verification.starting = false;
                        vm.verification.starting_room = None;
                        vm.verification.error = Some(failure);
                    });
                }
            }
            .instrument(tracing::info_span!("encryption.start_verification")),
        )
    }

    fn accept_identity(&self, _: &Session<SignedIn>, user: &UserId) -> BoxFuture<()> {
        let shared = std::sync::Arc::clone(&self.encryption);
        let allowed = shared.with(|vm| {
            let list = &mut vm.identities;
            let listed = list.people.iter().any(|person| person.user == *user);
            if !listed || list.accepting.is_some() {
                return (false, false);
            }
            list.accepting = Some(user.clone());
            list.error = None;
            (true, true)
        });
        if !allowed {
            return Box::pin(async {});
        }
        let accept = self.port.accept_identity(user.to_string());
        Box::pin(
            async move {
                let answer = accept.await;
                if let Err(error) = &answer {
                    tracing::warn!(%error, cause = ?error.source(), "new identity not accepted");
                }
                shared.update(|vm| {
                    vm.identities.accepting = None;
                    vm.identities.error = answer
                        .err()
                        .map(|error| failure_of(&error, "Accepting the new identity"));
                });
            }
            .instrument(tracing::info_span!("encryption.accept_identity")),
        )
    }

    fn verification_step(
        &self,
        _: &Session<SignedIn>,
        command: VerificationCommand,
    ) -> BoxFuture<()> {
        let shared = std::sync::Arc::clone(&self.encryption);
        let allowed = shared.with(|vm| {
            if vm.verification.busy || vm.verification.session.is_none() {
                return (false, false);
            }
            vm.verification.busy = true;
            vm.verification.error = None;
            (true, true)
        });
        if !allowed {
            return Box::pin(async {});
        }
        let step = self.port.verification_command(command);
        Box::pin(
            async move {
                let result = step.await;
                if let Err(error) = &result {
                    tracing::warn!(%error, cause = ?error.source(), "verification step failed");
                }
                shared.update(|vm| {
                    vm.verification.busy = false;
                    if let Err(error) = &result {
                        vm.verification.error = Some(failure_of(error, "Verifying"));
                    }
                });
            }
            .instrument(tracing::info_span!("encryption.verification_step")),
        )
    }

    fn setup_recovery(
        &self,
        session: &Session<SignedIn>,
        passphrase: Option<RecoveryKey>,
    ) -> BoxFuture<Result<RecoveryKey, EncryptionFailure>> {
        let shared = std::sync::Arc::clone(&self.encryption);
        if !begin_recovery(&shared, RecoveryBusy::SettingUp) {
            return Box::pin(async { Err(EncryptionFailure::Busy) });
        }
        let setup = self.port.setup_recovery(passphrase);
        let key_check = std::sync::Arc::clone(&self.key_check);
        let user = session.user().user_id.clone();
        let refresh = self.port.encryption_status();
        Box::pin(
            async move {
                match setup.await {
                    Ok(key) => {
                        key_check.new_key(&user);
                        finish_recovery(&shared, refresh).await;
                        Ok(key)
                    }
                    Err(error) => {
                        shared.recovery_failed(
                            &error,
                            "Setting up the key backup",
                            "key backup not set up",
                        );
                        Err(failure_of(&error, "Setting up the key backup"))
                    }
                }
            }
            .instrument(tracing::info_span!("encryption.setup_recovery")),
        )
    }

    fn restore_recovery(
        &self,
        _: &Session<SignedIn>,
        key: RecoveryKey,
    ) -> BoxFuture<Result<(), EncryptionFailure>> {
        let shared = std::sync::Arc::clone(&self.encryption);
        if key.is_empty() {
            let failure = EncryptionFailure::EmptyRecoveryKey;
            shared.update(|vm| vm.recovery.error = Some(failure.clone()));
            return Box::pin(async { Err(failure) });
        }
        if !begin_recovery(&shared, RecoveryBusy::Restoring) {
            return Box::pin(async { Err(EncryptionFailure::Busy) });
        }
        let restore = self.port.restore_recovery(key);
        let refresh = self.port.encryption_status();
        Box::pin(
            async move {
                match restore.await {
                    Ok(()) => {
                        shared.update(|vm| {
                            vm.recovery.restored = vm.recovery.restored.saturating_add(1);
                        });
                        finish_recovery(&shared, refresh).await;
                        Ok(())
                    }
                    Err(error) => {
                        shared.recovery_failed(
                            &error,
                            "Restoring from the recovery key",
                            "restore from the recovery key failed",
                        );
                        Err(failure_of(&error, "Restoring from the recovery key"))
                    }
                }
            }
            .instrument(tracing::info_span!("encryption.restore_recovery")),
        )
    }

    fn forget_encryption(&self) {
        let _span = tracing::info_span!("encryption.forget").entered();
        self.encryption.reset();
    }
}

/// Mark a recovery operation as running; false while another one is.
fn begin_recovery(shared: &EncryptionShared, busy: RecoveryBusy) -> bool {
    shared.with(|vm| {
        if vm.recovery.busy.is_some() {
            return (false, false);
        }
        vm.recovery.busy = Some(busy);
        vm.recovery.error = None;
        (true, true)
    })
}

/// A recovery operation worked: it is no longer running and the status is read again.
async fn finish_recovery(
    shared: &EncryptionShared,
    refresh: photon_platform::BoxFuture<
        'static,
        Result<photon_client::EncryptionStatus, ClientPortError>,
    >,
) {
    let status = refresh.await;
    shared.update(|vm| {
        vm.recovery.busy = None;
        match status {
            Ok(status) => vm.status = Some(status),
            Err(ref error) => {
                tracing::warn!(%error, cause = ?error.source(), "encryption status not read");
                vm.recovery.error = Some(failure_of(error, "Reading the encryption status"));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::SettingsService;

    fn shared() -> EncryptionShared {
        let settings = Arc::new(SettingsService::in_memory(|| {}));
        EncryptionShared::new(
            Arc::new(AccountPage::new(settings)),
            Arc::new(SignOutShared::new()),
        )
    }

    #[test]
    fn qr_bytes_never_reach_the_view_model() {
        let shared = shared();
        shared.apply(VerificationUpdate::Began {
            other_user_id: String::new(),
            we_started: true,
            is_self: true,
        });
        shared.apply(VerificationUpdate::State(VerificationState::ShowingQr(
            vec![7, 7, 7],
        )));
        let session = shared.vm().snapshot().verification.session.clone();
        assert_eq!(
            session.map(|session| session.state),
            Some(VerificationState::ShowingQr(Vec::new()))
        );
    }

    #[test]
    fn a_state_with_no_flow_is_dropped() {
        let shared = shared();
        shared.apply(VerificationUpdate::State(VerificationState::Done));
        assert_eq!(shared.vm().snapshot().verification.session, None);
    }
}
