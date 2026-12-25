//! [`MuteAskApi`](photon_api) for [`Core`].

use photon_api::UserId;
use photon_api::calls::Call;
use photon_api::calls::Joined;
use photon_api::mute_ask::MuteAskApi;

use crate::Core;
use crate::call::controls::CallControlRequest;

impl<P> MuteAskApi for Core<P> {
    #[tracing::instrument(name = "call.ask_to_mute", skip_all)]
    fn ask_to_mute(&self, _call: &Call<Joined>, user: &UserId) {
        let user_id = user.as_str().to_owned();
        self.calls.send(CallControlRequest::AskToMute { user_id });
    }

    #[tracing::instrument(name = "call.dismiss_mute_asks", skip_all)]
    fn dismiss_mute_asks(&self, _call: &Call<Joined>) {
        self.calls.send(CallControlRequest::DismissMuteAsks);
    }
}
