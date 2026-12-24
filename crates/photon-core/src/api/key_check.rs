//! [`KeyCheckApi`](photon_api) for [`Core`].

use std::error::Error as _;
use std::sync::Arc;

use photon_api::Observable;
use photon_api::encryption::RecoveryKey;
use photon_api::encryption::RecoveryStatus;
use photon_api::key_check::KeyCheckApi;
use photon_api::key_check::KeyCheckResult;
use photon_api::key_check::KeyCheckVm;
use photon_api::key_check::PutOff;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use tracing::Instrument;

use crate::Core;
use crate::client_port::ClientPortError;
use crate::client_port::EncryptionPort;

impl<P: EncryptionPort> KeyCheckApi for Core<P> {
    fn key_check(&self) -> &Observable<KeyCheckVm> {
        self.key_check.vm()
    }

    fn check_recovery_key(
        &self,
        session: &Session<SignedIn>,
        key: RecoveryKey,
    ) -> Option<BoxFuture<()>> {
        // A key is often pasted with the line's end.
        let key = RecoveryKey::new(key.expose().trim().to_owned());
        if key.is_empty() {
            self.key_check.refuse(KeyCheckResult::Missing);
            return None;
        }
        let round = self.key_check.begin()?;
        let shared = Arc::clone(&self.key_check);
        let user = session.user().user_id.clone();
        let check = self.port.check_recovery_key(key);
        let work = async move {
            let result = match check.await {
                Ok(true) => KeyCheckResult::Right,
                Ok(false) => KeyCheckResult::Wrong,
                Err(ClientPortError::NoRecovery) => KeyCheckResult::NoRecovery,
                Err(error) => {
                    tracing::warn!(%error, cause = ?error.source(), "recovery key not checked");
                    KeyCheckResult::Failed
                }
            };
            tracing::info!(?result, "recovery key checked");
            shared.finish(round, &user, result);
        };
        Some(Box::pin(
            work.instrument(tracing::info_span!("key_check.check_recovery_key")),
        ))
    }

    fn put_off_key_check(&self, session: &Session<SignedIn>, how: PutOff) {
        tracing::info!(?how, "reminder about the recovery key put off");
        self.key_check.put_off(&session.user().user_id, how);
    }

    fn clear_key_check(&self) {
        self.key_check.clear();
    }
}

impl<P> Core<P> {
    /// See whether it is time to remind the user to check their recovery key.
    pub(crate) fn look_at_key_reminder(&self, session: &Session<SignedIn>) {
        let has_key = self
            .encryption
            .vm()
            .snapshot()
            .status
            .as_ref()
            .is_some_and(|status| status.recovery == RecoveryStatus::Enabled);
        self.key_check.look(&session.user().user_id, has_key);
    }
}
