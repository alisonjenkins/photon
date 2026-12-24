//! [`FindServerApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::SessionPort;
use crate::find_server::Wanted;
use photon_api::Observable;
use photon_api::find_server::FindServerApi;
use photon_api::find_server::FindServerFailure;
use photon_api::find_server::FindServerVm;
use photon_api::session::BoxFuture;
use std::sync::Arc;
use tracing::Instrument;

impl<P: SessionPort> FindServerApi for Core<P> {
    fn server_found(&self) -> &Observable<FindServerVm> {
        self.find_server.vm()
    }

    fn find_server(&self, typed: &str) -> Option<BoxFuture<()>> {
        let Some(wanted) = Wanted::read(typed) else {
            let failure = FindServerFailure::NotAServer;
            let _ = self.find_server.show(FindServerVm::Failed(failure));
            return None;
        };
        let search = self.find_server.show(FindServerVm::Finding);
        let answer = self.port.find_server(wanted.server.to_string());
        let shared = Arc::clone(&self.find_server);
        Some(Box::pin(
            async move { shared.answered(search, &wanted, answer.await) }
                .instrument(tracing::info_span!("find_server.ask")),
        ))
    }

    fn forget_server(&self) {
        let _ = self.find_server.show(FindServerVm::Asking);
    }

    fn last_server(&self) -> Option<Arc<str>> {
        let address = self.port.last_homeserver()?;
        Wanted::read(&address).map(|wanted| wanted.name())
    }
}
