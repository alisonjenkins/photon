//! [`CallLockApi`](photon_api) for [`Core`].

use photon_api::UserId;
use photon_api::call_lock::CallLockApi;
use photon_api::calls::Call;
use photon_api::calls::Joined;
use photon_api::take_out::TakeOutApi as _;

use crate::Core;
use crate::call::controls::CallControlRequest;
use crate::call::door::DoorChange;

impl<P> CallLockApi for Core<P> {
    fn may_lock_call(&self) -> bool {
        self.may_take_out()
    }

    #[tracing::instrument(name = "call.lock", skip_all, fields(locked))]
    fn lock_call(&self, _call: &Call<Joined>, locked: bool) {
        let change = if locked {
            DoorChange::Lock
        } else {
            DoorChange::Unlock
        };
        self.calls.send(CallControlRequest::ChangeDoor(change));
    }

    #[tracing::instrument(name = "call.let_in", skip_all)]
    fn let_into_call(&self, _call: &Call<Joined>, user: &UserId) {
        let change = DoorChange::LetIn(user.as_str().to_owned());
        self.calls.send(CallControlRequest::ChangeDoor(change));
    }
}
