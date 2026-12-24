//! [`LiveStatsApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::CallsPort;
use photon_api::Observable;
use photon_api::calls::Call;
use photon_api::calls::CallStatus;
use photon_api::calls::Joined;
use photon_api::live_stats::LiveStatsApi;
use photon_api::live_stats::LiveStatsVm;

impl<P: CallsPort> LiveStatsApi for Core<P> {
    fn live_stats(&self) -> &Observable<LiveStatsVm> {
        self.calls.live_stats().vm()
    }

    fn show_live_stats(&self, _: &Call<Joined>, open: bool) {
        // The call may have ended by itself while the GUI still held it.
        let running = matches!(
            self.calls.vm().snapshot().status,
            CallStatus::Joining | CallStatus::Connected | CallStatus::Reconnecting { .. }
        );
        self.calls.live_stats().show(open && running);
    }
}
