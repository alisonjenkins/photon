//! [`SpacesApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use crate::rooms::checked_room;
use crate::rooms::failure_of;
use crate::rooms::port_room;
use crate::rooms::refused;
use photon_api::RoomId;
use photon_api::rooms::NewRoom;
use photon_api::rooms::RoomsFailure;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::spaces::SpacesApi;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort> SpacesApi for Core<P> {
    fn create_space(
        &self,
        _: &Session<SignedIn>,
        space: NewRoom,
    ) -> BoxFuture<Result<RoomId, RoomsFailure>> {
        let shared = Arc::clone(&self.rooms);
        if !shared.begin(|vm| &mut vm.create) {
            return Box::pin(std::future::ready(Err(RoomsFailure::Busy)));
        }
        let space = match checked_room(space) {
            Ok(space) => space,
            Err(failure) => {
                tracing::info!(%failure, "space not created");
                return refused(&shared, |vm| &mut vm.create, failure);
            }
        };
        let attempt = self.port.create_space(port_room(space));
        Box::pin(
            async move {
                let result = attempt
                    .await
                    .map(RoomId::new)
                    .map_err(|error| failure_of(&error, "Creating the space"));
                if let Ok(space) = &result {
                    tracing::info!(%space, "space created");
                    shared.show_space_once_listed(space.clone());
                }
                shared.end(|vm| &mut vm.create, &result);
                result
            }
            .instrument(tracing::info_span!("spaces.create")),
        )
    }
}
