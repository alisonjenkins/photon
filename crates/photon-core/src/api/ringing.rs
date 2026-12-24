//! [`RingingApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::CallsPort;
use crate::ringing::Attention;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::calls::CallStatus;
use photon_api::ringing::OutgoingCallVm;
use photon_api::ringing::RingingApi;
use photon_api::ringing::RingingVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_client::CallAlert;
use std::sync::Arc;
use tracing::Instrument;

impl<P: CallsPort> RingingApi for Core<P> {
    fn ringing(&self) -> &Observable<RingingVm> {
        self.ringing.vm()
    }

    fn outgoing_call(&self) -> &Observable<Option<OutgoingCallVm>> {
        self.outgoing.vm()
    }

    fn poll_ringing(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let me = &session.user().user_id;
        self.call_log.of(me);
        while let Some(alert) = self.port.poll_call_alert() {
            let reading = self.timeline.reading();
            let attention = Attention {
                focused: self.timeline.focused(),
                reading: reading.as_deref(),
            };
            let in_call = |room: &str| {
                self.rooms
                    .people_in_call(room)
                    .iter()
                    .any(|user| user == me.as_str())
            };
            if let CallAlert::Declined {
                room_id, user_id, ..
            } = &alert
                && user_id != me.as_str()
            {
                self.outgoing.declined(room_id);
            }
            self.ringing.heard(alert, me, in_call, attention);
        }
        self.ringing
            .follow(me, |room| self.rooms.people_in_call(room));
        self.ringing.offer_cut_off(self.cut_off.poll(
            me,
            self.ringing.now_ms(),
            |room| self.rooms.people_in_call(room),
            |room| self.rooms.name_of(room),
        ));
        self.outgoing
            .follow(me, |room| self.rooms.people_in_call(room));
        if matches!(
            self.calls.vm().snapshot().status,
            CallStatus::Idle | CallStatus::Failed(_)
        ) {
            self.call_log.left();
        } else {
            self.call_log.follow(|room| self.rooms.people_in_call(room));
        }
        let calls = Arc::clone(&self.calls);
        let busy = move || calls.vm().snapshot().status != CallStatus::Idle;
        let ringing = self.ringing.start(busy)?;
        Some(Box::pin(
            ringing.instrument(tracing::info_span!("call.ringing")),
        ))
    }

    fn decline_call(&self, _: &Session<SignedIn>, room: &RoomId) -> BoxFuture<()> {
        let Some(notification) = self.ringing.declined(room) else {
            tracing::debug!(%room, "nothing rings in this room; nothing to decline");
            return Box::pin(std::future::ready(()));
        };
        let sent = self.port.decline_call(room.to_string(), notification);
        Box::pin(
            async move {
                if let Err(error) = sent.await {
                    // It is quiet here; the caller just rings out.
                    tracing::warn!(%error, "the caller was not told of the decline");
                }
            }
            .instrument(tracing::info_span!("call.decline", %room)),
        )
    }

    #[tracing::instrument(name = "call.dismiss_cut_off", skip_all)]
    fn dismiss_cut_off_call(&self) {
        self.cut_off.forget();
        self.ringing.offer_cut_off(None);
    }
}
