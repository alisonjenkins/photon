//! [`TakeOutApi`](photon_api) for [`Core`].

use photon_api::UserId;
use photon_api::calls::Call;
use photon_api::calls::Joined;
use photon_api::take_out::TakeOutApi;

use crate::Core;
use crate::call::controls::CallControlRequest;

impl<P> TakeOutApi for Core<P> {
    fn may_take_out(&self) -> bool {
        let call = self.calls.vm().snapshot();
        call.room
            .as_ref()
            .is_some_and(|room| self.rooms.moderate_in(room.as_str()))
    }

    #[tracing::instrument(name = "call.take_out", skip_all)]
    fn take_out(&self, _call: &Call<Joined>, user: &UserId) {
        let user_id = user.as_str().to_owned();
        self.calls.send(CallControlRequest::TakeOut { user_id });
    }
}
