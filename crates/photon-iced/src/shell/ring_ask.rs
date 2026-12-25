//! Asking before a call that rings someone: the card over the window, and what its buttons do.

use std::sync::Arc;

use iced::Task;
use photon_api::PhotonCore;
use photon_api::RoomId;
use photon_api::ringing::CallKind;

use super::Held;
use super::Message;
use super::Shell;
use crate::ring_ask::RingAskMsg;
use crate::ring_ask::WaitingCall;

impl<C: PhotonCore> Shell<C> {
    /// Who a call started in `room` now would ring.
    pub(super) fn who_rings(&self, room: &RoomId) -> Option<Arc<str>> {
        let Held::SignedIn(session) = &self.session else {
            return None;
        };
        self.core.who_rings(session, room)
    }

    /// Join the call of `room`, asking first where that rings someone and the user wants to be
    /// asked.
    pub(super) fn join_or_ask(&mut self, room: RoomId, kind: CallKind) -> Task<Message> {
        let rings = (self.idle.is_some() && self.core.asks_before_ringing())
            .then(|| self.who_rings(&room))
            .flatten();
        let Some(name) = rings else {
            return self.join_call_in(room, kind);
        };
        tracing::info!(%room, "asking before the call rings");
        self.gui.ring_ask.ask(WaitingCall { room, kind, name });
        self.refresh();
        Task::none()
    }

    pub(super) fn ring_ask(&mut self, message: RingAskMsg) -> Task<Message> {
        let waiting = self.gui.ring_ask.take();
        match (message, waiting) {
            (RingAskMsg::Call, Some(call)) => self.join_call_in(call.room, call.kind),
            (RingAskMsg::Call | RingAskMsg::Cancel, _) => Task::none(),
        }
    }
}
