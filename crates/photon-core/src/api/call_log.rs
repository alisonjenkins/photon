//! [`CallLogApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::CallsPort;
use photon_api::call_log::CallLogApi;
use photon_api::call_log::PastCallVm;
use photon_api::session::Session;
use photon_api::session::SignedIn;

impl<P: CallsPort> CallLogApi for Core<P> {
    fn past_calls(&self, session: &Session<SignedIn>) -> Vec<PastCallVm> {
        self.call_log.of(&session.user().user_id);
        self.call_log.shown(|room| self.rooms.name_of(room))
    }

    #[tracing::instrument(name = "call.clear_past", skip_all)]
    fn clear_past_calls(&self, session: &Session<SignedIn>) {
        self.call_log.of(&session.user().user_id);
        self.call_log.clear();
    }
}
