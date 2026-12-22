//! [`ExploreApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use crate::explore::Ask;
use photon_api::Observable;
use photon_api::explore::ExploreApi;
use photon_api::explore::ExploreVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort> ExploreApi for Core<P> {
    fn exploring(&self) -> &Observable<Option<ExploreVm>> {
        self.explore.vm()
    }

    fn browse_rooms(&self, _: &Session<SignedIn>, query: &str) -> BoxFuture<()> {
        read(self, self.explore.search(query))
    }

    fn more_rooms(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        self.explore.more().map(|ask| read(self, ask))
    }

    fn close_explore(&self) {
        self.explore.close();
    }
}

fn read<P: RoomsPort>(core: &Core<P>, ask: Ask) -> BoxFuture<()> {
    let answer = core.port.public_rooms(ask.query, ask.since);
    let shared = Arc::clone(&core.explore);
    let rooms = Arc::clone(&core.rooms);
    Box::pin(
        async move {
            let answer = answer.await;
            shared.arrived(ask.generation, answer, &rooms.list().snapshot());
        }
        .instrument(tracing::info_span!("explore.read")),
    )
}
