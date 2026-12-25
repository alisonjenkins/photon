//! Locking the call, and letting people in.

use photon_api::PhotonCore;

use super::Shell;
use crate::call_lock::CallLockMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn call_lock(&self, message: &CallLockMsg) {
        let Some(call) = &self.joined else {
            tracing::debug!("call lock ignored: no call is up");
            return;
        };
        match message {
            CallLockMsg::LetIn(user) => self.core.let_into_call(call, user),
            CallLockMsg::Lock(locked) => self.core.lock_call(call, *locked),
        }
    }
}
