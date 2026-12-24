//! [`AccountNotifyApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use futures_util::future::Abortable;
use photon_api::Observable;
use photon_api::UserId;
use photon_api::account_notify::AccountNotifyApi;
use photon_api::account_notify::MutedVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort + Clone + Send + Sync + 'static> AccountNotifyApi for Core<P> {
    fn poll_account_notify(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let (generation, edited, stop) = self.account_notify.start()?.into_parts();
        let shared = Arc::clone(&self.account_notify);
        let port = self.port.clone();
        let work = async move { shared.run(port, generation, edited).await };
        Some(Box::pin(
            async move {
                // Aborted: the account signed out.
                let _ = Abortable::new(work, stop).await;
            }
            .instrument(tracing::info_span!("account_notify.follow")),
        ))
    }

    fn muted_people(&self) -> &Observable<MutedVm> {
        self.account_notify.muted()
    }

    fn mute_person(&self, session: &Session<SignedIn>, user: UserId, muted: bool) {
        if session.user().user_id == user {
            return;
        }
        tracing::info!(muted, "changing who is muted");
        self.account_notify.mute(&user, muted);
    }
}
