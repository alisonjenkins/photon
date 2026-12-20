//! [`MembersApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::members::MembersApi;
use photon_api::members::MembersVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort> MembersApi for Core<P> {
    fn members(&self) -> &Observable<Option<MembersVm>> {
        self.members.vm()
    }

    #[tracing::instrument(name = "members.open", skip_all)]
    fn open_members(&self, session: &Session<SignedIn>, room: RoomId) -> Option<BoxFuture<()>> {
        let read = self.port.room_members(room.as_str().to_owned());
        let generation = self.members.open(room);
        let own = session.user().user_id.clone();
        let shared = Arc::clone(&self.members);
        Some(Box::pin(
            async move {
                let answer = read.await;
                shared.arrived(generation, answer, &own);
            }
            .instrument(tracing::info_span!("members.read")),
        ))
    }

    #[tracing::instrument(name = "members.close", skip_all)]
    fn close_members(&self) {
        self.members.close();
    }
}
