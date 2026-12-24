//! [`JoinApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use crate::join::Confirmed;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::join::JoinApi;
use photon_api::join::JoinFailure;
use photon_api::join::JoinVm;
use photon_api::join::Requests;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort> JoinApi for Core<P> {
    fn joining(&self) -> &Observable<Option<JoinVm>> {
        self.join.vm()
    }

    fn open_join(&self) {
        self.join.open();
    }

    fn look_up_room(&self, _: &Session<SignedIn>, address: &str) -> Option<BoxFuture<()>> {
        let (generation, address) = self.join.look_up(address)?;
        let answer = self.port.look_up_room(address.room, address.via);
        let shared = Arc::clone(&self.join);
        Some(Box::pin(
            async move { shared.found(generation, answer.await) }
                .instrument(tracing::info_span!("join.look_up")),
        ))
    }

    fn confirm_join(&self, _: &Session<SignedIn>) -> Option<BoxFuture<Option<RoomId>>> {
        let address = match self.join.confirm()? {
            Confirmed::AlreadyIn(room) => {
                self.join.close();
                return Some(Box::pin(async move { Some(room) }));
            }
            Confirmed::Join(address) => address,
        };
        let join = self.port.join_room(address.room, address.via);
        let shared = Arc::clone(&self.join);
        Some(Box::pin(
            async move {
                match join.await {
                    Ok(room) => {
                        shared.joined(Ok(()));
                        Some(RoomId::new(room))
                    }
                    Err(error) => {
                        tracing::warn!(%error, "room not joined");
                        shared.joined(Err(&error));
                        None
                    }
                }
            }
            .instrument(tracing::info_span!("join.room")),
        ))
    }

    fn ask_to_join(&self, _: &Session<SignedIn>, reason: &str) -> Option<BoxFuture<()>> {
        let (generation, address) = self.join.ask()?;
        let reason = Some(reason.trim())
            .filter(|reason| !reason.is_empty())
            .map(ToOwned::to_owned);
        let asked = self.port.ask_to_join(address.room, address.via, reason);
        let shared = Arc::clone(&self.join);
        Some(Box::pin(
            async move {
                let ended = match asked.await {
                    Ok(()) => Ok(Requests::Sent),
                    Err(error) => {
                        tracing::warn!(%error, "did not ask to join");
                        Err(JoinFailure::AskFailed)
                    }
                };
                shared.asked(generation, ended);
            }
            .instrument(tracing::info_span!("join.ask")),
        ))
    }

    fn take_back_request(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let (generation, room) = self.join.take_back()?;
        let taken = self.port.take_back_request(room.to_string());
        let shared = Arc::clone(&self.join);
        Some(Box::pin(
            async move {
                let ended = match taken.await {
                    Ok(()) => Ok(Requests::Open),
                    Err(error) => {
                        tracing::warn!(%error, "request to join not taken back");
                        Err(JoinFailure::TakeBackFailed)
                    }
                };
                shared.asked(generation, ended);
            }
            .instrument(tracing::info_span!("join.take_back")),
        ))
    }

    fn close_join(&self) {
        self.join.close();
    }
}
