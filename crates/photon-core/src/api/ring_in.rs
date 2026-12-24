//! [`RingInApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::CallsPort;
use photon_api::Observable;
use photon_api::UserId;
use photon_api::calls::Call;
use photon_api::calls::Joined;
use photon_api::ring_in::RingIn;
use photon_api::ring_in::RingInApi;
use photon_api::ring_in::RingInVm;
use photon_api::ringing::CallKind;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_client::CallIntent;
use std::sync::Arc;
use tracing::Instrument;

impl<P: CallsPort> RingInApi for Core<P> {
    fn ring_in(&self) -> &Observable<RingInVm> {
        self.ring_in.vm()
    }

    fn ring_person(
        &self,
        _: &Session<SignedIn>,
        call: &Call<Joined>,
        user: UserId,
    ) -> BoxFuture<()> {
        if self.ring_in.is_ringing(&user) {
            tracing::debug!("they ring already");
            return Box::pin(std::future::ready(()));
        }
        let room = call.room().to_string();
        let span = tracing::info_span!("call.ring_person", %room);
        let intent = match self.calls.call_start().kind {
            CallKind::Voice => CallIntent::Audio,
            CallKind::Video => CallIntent::Video,
        };
        self.ring_in.set(&user, Some(RingIn::Ringing));
        let sent = self.port.ring_person(room, user.to_string(), intent);
        let shared = Arc::clone(&self.ring_in);
        Box::pin(
            async move {
                if let Err(error) = sent.await {
                    tracing::warn!(%error, "they were not rung");
                    shared.set(&user, Some(RingIn::Failed));
                    return;
                }
                shared.ring_out().await;
                shared.set(&user, None);
            }
            .instrument(span),
        )
    }
}
