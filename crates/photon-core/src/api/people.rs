//! [`PeopleApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::ProfilesPort;
use crate::people::LIMIT;
use crate::runtime;
use photon_api::Observable;
use photon_api::people::PeopleApi;
use photon_api::people::PeopleVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use std::time::Duration;
use tracing::Instrument;

impl<P: ProfilesPort + Clone + Send + 'static> PeopleApi for Core<P> {
    fn people(&self) -> &Observable<PeopleVm> {
        self.people.vm()
    }

    fn find_people(&self, session: &Session<SignedIn>, query: &str) -> Option<BoxFuture<()>> {
        let own = session.user().user_id.clone();
        let generation = self.people.search(query, &own)?;
        let pause = self.people.pause();
        let shared = Arc::clone(&self.people);
        let port = self.port.clone();
        Some(Box::pin(
            async move {
                // Read once per opened search, and from this device, so they show at once.
                if shared.wants_partners() {
                    let partners = port.chat_partners().await.unwrap_or_else(|error| {
                        tracing::warn!(%error, "who the account chats with was not read");
                        Vec::new()
                    });
                    shared.partners_read(generation, &partners, &own);
                }
                if !pause.is_zero() {
                    runtime::sleep(pause).await;
                }
                // Typed on since: the newer search asks.
                let Some(term) = shared.wanted(generation) else {
                    return;
                };
                let answer = port.find_people(term.to_string(), LIMIT).await;
                shared.answered(generation, answer, &own);
            }
            .instrument(tracing::info_span!("people.search")),
        ))
    }

    fn forget_people(&self) {
        self.people.forget();
    }
}

impl<P> Core<P> {
    /// Wait `pause`, not a quarter of a second, for the typing to pause before each people
    /// search.
    pub fn set_people_pause(&self, pause: Duration) {
        self.people.set_pause(pause);
    }
}
