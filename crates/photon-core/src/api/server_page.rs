//! [`ServerPageApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::server_page::ServerPage;
use photon_api::server_page::ServerPageApi;
use photon_api::server_page::ServerPageFailed;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_client::ServerPageFor;
use tracing::Instrument;

use crate::Core;
use crate::client_port::ServerPagePort;

impl<P: ServerPagePort> ServerPageApi for Core<P> {
    fn server_page(
        &self,
        _: &Session<SignedIn>,
        what: ServerPage,
    ) -> BoxFuture<Result<Arc<str>, ServerPageFailed>> {
        let asked = self.port.server_page(match what {
            ServerPage::Details => ServerPageFor::Details,
            ServerPage::CloseAccount => ServerPageFor::CloseAccount,
        });
        Box::pin(
            async move {
                match asked.await {
                    Ok(Some(page)) => Ok(Arc::from(page)),
                    Ok(None) => {
                        tracing::info!("the homeserver has no account page");
                        Err(ServerPageFailed::NoPage)
                    }
                    Err(error) => {
                        tracing::warn!(%error, cause = ?std::error::Error::source(&error), "account page not found");
                        Err(ServerPageFailed::Unreachable)
                    }
                }
            }
            .instrument(tracing::info_span!("server_page.find", ?what)),
        )
    }
}
