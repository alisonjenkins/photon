//! [`IdentityResetApi`](photon_api) for [`Core`].

use std::error::Error as _;
use std::sync::Arc;

use photon_api::Observable;
use photon_api::identity_reset::IdentityResetApi;
use photon_api::identity_reset::IdentityResetVm;
use photon_api::identity_reset::ResetAnswer;
use photon_api::identity_reset::ResetAsk;
use photon_api::session::BoxFuture;
use photon_api::session::Password;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use tracing::Instrument;

use crate::Core;
use crate::client_port::IdentityResetPort;
use crate::identity_reset::Next;

impl<P: IdentityResetPort + Clone + Send + 'static> IdentityResetApi for Core<P> {
    fn identity_reset(&self) -> &Observable<Option<IdentityResetVm>> {
        self.identity_reset.vm()
    }

    #[tracing::instrument(name = "identity_reset.ask", skip_all)]
    fn ask_identity_reset(&self) {
        self.identity_reset.open();
    }

    fn confirm_identity_reset(
        &self,
        _: &Session<SignedIn>,
        password: Option<Password>,
    ) -> Option<BoxFuture<ResetAnswer>> {
        let password = password.filter(|password| !password.is_empty());
        let (opened, ask) = self.identity_reset.confirm(password.is_some())?;
        let shared = Arc::clone(&self.identity_reset);
        let step = match ask {
            ResetAsk::Sure | ResetAsk::Nothing => self.port.start_identity_reset(),
            ResetAsk::Password | ResetAsk::Approve => self.port.finish_identity_reset(password),
        };
        let port = self.port.clone();
        let work = async move {
            match shared.stepped(opened, step.await) {
                Next::Shown => ResetAnswer::Shown,
                Next::Approve(page) => ResetAnswer::Approve(page),
                // Asked for only now: it deletes the old key backup.
                Next::RenewRecovery => match port.renew_recovery().await {
                    Ok(key) => {
                        tracing::info!("identity reset, with a new recovery key");
                        shared.close();
                        ResetAnswer::NewKey(key)
                    }
                    Err(error) => {
                        tracing::warn!(%error, cause = ?error.source(), "no new recovery key");
                        shared.no_new_key(opened);
                        ResetAnswer::Shown
                    }
                },
            }
        };
        Some(Box::pin(work.instrument(tracing::info_span!(
            "identity_reset.confirm",
            ?ask
        ))))
    }

    fn cancel_identity_reset(&self) -> BoxFuture<()> {
        if self.identity_reset.cancel() {
            self.port.cancel_identity_reset()
        } else {
            Box::pin(async {})
        }
    }
}
