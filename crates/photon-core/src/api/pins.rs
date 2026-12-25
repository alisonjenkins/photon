//! [`PinsApi`](photon_api) for [`Core`].

use std::sync::Arc;

use futures_util::future::Abortable;
use photon_api::EventId;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::pins::PinnedVm;
use photon_api::pins::PinsApi;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use tracing::Instrument;

use crate::Core;
use crate::client_port::RoomsPort;
use crate::pins::Follow;

impl<P: RoomsPort> PinsApi for Core<P> {
    fn pinned(&self) -> &Observable<Option<PinnedVm>> {
        self.pins.vm()
    }

    fn follow_pins(&self, _: &Session<SignedIn>, room: &RoomId) -> Option<BoxFuture<bool>> {
        let Follow {
            generation,
            known,
            stop,
        } = self.pins.follow(room)?;
        let next = Abortable::new(self.port.pins(room.to_string(), known), stop);
        let shared = Arc::clone(&self.pins);
        let forum = Arc::clone(&self.forum);
        Some(Box::pin(
            async move {
                // Aborted: another room is followed.
                let Ok(answer) = next.await else {
                    return false;
                };
                let goes_on = shared.arrived(generation, answer);
                if goes_on {
                    // A forum has its pinned posts first.
                    forum.use_pins(shared.vm().snapshot().as_ref().clone());
                }
                goes_on
            }
            .instrument(tracing::info_span!("pins.follow", %room)),
        ))
    }

    fn set_pinned(
        &self,
        _: &Session<SignedIn>,
        event: &EventId,
        pinned: bool,
    ) -> Option<BoxFuture<bool>> {
        let Some(room) = self.pins.may_change() else {
            tracing::warn!("pin ignored: the account may not pin messages here");
            return None;
        };
        let span = tracing::info_span!("pins.set", %room, %event, pinned);
        let changing = self
            .port
            .set_pinned(room.to_string(), event.to_string(), pinned);
        Some(Box::pin(
            async move {
                let changed = changing.await;
                if let Err(error) = &changed {
                    tracing::warn!(%error, "pinned messages not changed");
                }
                changed.is_ok()
            }
            .instrument(span),
        ))
    }
}
