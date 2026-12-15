//! Joining and leaving a call, served through `CallApi`.

use std::sync::{Mutex, PoisonError};

use photon_api::calls::{
    Call, CallFailure, CallStatus, CallVm, Idle, JoinFailed, Joined, Joining, MuteVm,
};
use photon_api::{Observable, RoomId};

use crate::call::status::CallDetail;
use crate::client_port::CallPortError;
use crate::request_ui_wake;

/// What a running call reports beyond [`CallVm`], and how often it changed.
#[derive(Debug, Default)]
struct DetailSlot {
    /// Bumped on every write, so a reader copies only what changed.
    revision: u64,
    detail: CallDetail,
}

/// What the call service shares with the futures it hands out.
#[derive(Debug)]
pub struct CallShared {
    vm: Observable<CallVm>,
    /// A call is joining, joined or leaving; no second one starts until it ends.
    running: Mutex<bool>,
    /// The running call's tiles, members, controls and the rest; see [`CallDetail`].
    detail: Mutex<DetailSlot>,
}

impl Default for CallShared {
    fn default() -> Self {
        Self::new()
    }
}

impl CallShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(CallVm::default(), request_ui_wake),
            running: Mutex::new(false),
            detail: Mutex::new(DetailSlot::default()),
        }
    }

    /// Replaces what the running call reports, whole, and asks the UI for a frame. The one
    /// place a call task writes.
    pub fn publish_detail(&self, detail: CallDetail) {
        // A panic elsewhere cannot leave the detail half-written: it is replaced whole.
        let mut slot = self.detail.lock().unwrap_or_else(PoisonError::into_inner);
        slot.detail = detail;
        slot.revision = slot.revision.wrapping_add(1);
        drop(slot);
        request_ui_wake();
    }

    /// The latest detail and its revision; the revision changes with every
    /// [`Self::publish_detail`].
    pub fn detail(&self) -> (u64, CallDetail) {
        let slot = self.detail.lock().unwrap_or_else(PoisonError::into_inner);
        (slot.revision, slot.detail.clone())
    }

    pub const fn vm(&self) -> &Observable<CallVm> {
        &self.vm
    }

    fn update(&self, change: impl FnOnce(&mut CallVm)) {
        let mut vm = CallVm::clone(&self.vm.snapshot());
        change(&mut vm);
        self.vm.publish(vm);
    }

    fn set_running(&self, running: bool) {
        *self.running.lock().unwrap_or_else(PoisonError::into_inner) = running;
    }

    /// Claim the one call slot for a join in `room`; the idle call comes back when a call runs.
    ///
    /// # Errors
    /// [`JoinFailed`] with [`CallFailure::Busy`] while a call is joining, joined or leaving.
    pub fn begin(&self, call: Call<Idle>, room: &RoomId) -> Result<Call<Joining>, JoinFailed> {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        if *running {
            drop(running);
            tracing::warn!(%room, "join refused: a call is already running");
            return Err(JoinFailed {
                call,
                failure: CallFailure::Busy,
            });
        }
        *running = true;
        drop(running);
        self.update(|vm| {
            vm.status = CallStatus::Joining;
            vm.room = Some(room.clone());
            vm.mute = MuteVm::default();
        });
        Ok(call.begin())
    }

    /// Record how the join ended and give the call its next state.
    ///
    /// # Errors
    /// [`JoinFailed`] naming the failure when `result` is an error; the call slot is free again.
    pub fn join_finished(
        &self,
        joining: Call<Joining>,
        room: RoomId,
        result: Result<(), CallPortError>,
    ) -> Result<Call<Joined>, JoinFailed> {
        match result {
            Ok(()) => {
                tracing::info!(%room, "call joined");
                self.update(|vm| vm.status = CallStatus::Connected);
                Ok(joining.connected(room))
            }
            Err(error) => {
                let failure = failure_of(&error);
                tracing::warn!(%room, %error, "call join failed");
                self.set_running(false);
                self.update(|vm| vm.status = CallStatus::Failed(failure.clone()));
                Err(JoinFailed {
                    call: joining.failed(),
                    failure,
                })
            }
        }
    }

    pub fn leaving(&self) {
        self.update(|vm| vm.status = CallStatus::Leaving);
    }

    pub fn left(&self, call: Call<Joined>) -> Call<Idle> {
        tracing::info!(room = %call.room(), "call left");
        self.set_running(false);
        self.update(|vm| {
            vm.status = CallStatus::Idle;
            vm.mute = MuteVm::default();
            vm.participants = std::sync::Arc::default();
        });
        call.left()
    }

    pub fn microphone_muted(&self, muted: bool) {
        self.update(|vm| vm.mute.microphone_muted = muted);
    }

    pub fn camera_on(&self, on: bool) {
        self.update(|vm| vm.mute.camera_on = on);
    }
}

const fn failure_of(error: &CallPortError) -> CallFailure {
    match error {
        CallPortError::MembershipNotSent => CallFailure::MembershipNotSent,
        CallPortError::TokenRefused => CallFailure::TokenRefused,
        CallPortError::MediaServerUnreachable => CallFailure::MediaServerUnreachable,
        CallPortError::Unsupported => CallFailure::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call::state::CallState;
    use crate::call::status::CallStatus as CallStatusDetail;

    fn detail_in(room: &str) -> CallDetail {
        CallDetail {
            call: CallStatusDetail {
                room_id: Some(room.to_owned()),
                state: CallState::Connected,
                participants: 2,
            },
            ..CallDetail::default()
        }
    }

    #[test]
    fn a_published_detail_is_read_back_whole_with_a_new_revision() {
        let shared = CallShared::new();
        let (before, idle) = shared.detail();
        assert_eq!(idle.call.room_id, None);

        shared.publish_detail(detail_in("!room:example.org"));

        let (after, detail) = shared.detail();
        assert_ne!(before, after, "a write must change the revision");
        assert_eq!(detail.call.room_id.as_deref(), Some("!room:example.org"));
        assert_eq!(detail.call.participants, 2);
    }

    #[test]
    fn each_publish_replaces_the_last_detail_and_bumps_the_revision() {
        let shared = CallShared::new();
        shared.publish_detail(detail_in("!one:example.org"));
        let (first, _) = shared.detail();

        shared.publish_detail(detail_in("!two:example.org"));
        let (second, detail) = shared.detail();

        assert_ne!(first, second);
        assert_eq!(detail.call.room_id.as_deref(), Some("!two:example.org"));
    }
}
