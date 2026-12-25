//! [`AddressesApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use photon_api::addresses::AddressEdit;
use photon_api::addresses::AddressFailure;
use photon_api::addresses::AddressesApi;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_client::AddressChange;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort + Clone + Send + 'static> AddressesApi for Core<P> {
    fn load_addresses(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let (generation, room) = self.room_info.start_addresses()?;
        let span = tracing::info_span!("room_info.addresses", %room);
        let read = self.port.room_addresses(room.to_string());
        let server = server_of(session);
        let shared = Arc::clone(&self.room_info);
        Some(Box::pin(
            async move { shared.addresses_read(generation, read.await, None, &server) }.instrument(span),
        ))
    }

    fn change_addresses(
        &self,
        session: &Session<SignedIn>,
        edit: AddressEdit,
    ) -> Option<BoxFuture<bool>> {
        let (generation, room, edit) = self.room_info.start_address_edit(edit)?;
        let span = tracing::info_span!("room_info.change_addresses", %room);
        let port = self.port.clone();
        let server = server_of(session);
        let shared = Arc::clone(&self.room_info);
        Some(Box::pin(
            async move {
                let failure = match port.change_addresses(room.to_string(), edit).await {
                    Ok(AddressChange::Made) => None,
                    Ok(AddressChange::Taken) => Some(AddressFailure::Taken),
                    Ok(AddressChange::Refused) => Some(AddressFailure::Refused),
                    Err(error) => {
                        tracing::warn!(%error, "room addresses not changed");
                        Some(AddressFailure::Failed)
                    }
                };
                // Read after a failure too: part of the change may have been made.
                let read = port.room_addresses(room.to_string()).await;
                shared.addresses_read(generation, read, failure, &server);
                failure.is_none()
            }
            .instrument(span),
        ))
    }
}

/// The server the account is on.
fn server_of(session: &Session<SignedIn>) -> String {
    let user = &session.user().user_id;
    let server = user.as_str().split_once(':').map(|(_, server)| server);
    server.unwrap_or_default().to_owned()
}
