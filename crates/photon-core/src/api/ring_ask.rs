//! [`RingAskApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::RoomId;
use photon_api::ring_ask::RingAskApi;
use photon_api::session::Session;
use photon_api::session::SignedIn;

use crate::Core;

impl<P> RingAskApi for Core<P> {
    fn who_rings(&self, session: &Session<SignedIn>, room: &RoomId) -> Option<Arc<str>> {
        self.rooms.rung_by_call(room.as_str(), session.user().user_id.as_str())
    }

    fn asks_before_ringing(&self) -> bool {
        self.calls_page.asks_before_ringing()
    }
}
