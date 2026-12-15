//! Joining and leaving a call, served through `CallApi`.

use std::sync::{Mutex, PoisonError};

use photon_api::calls::{
    Call, CallFailure, CallStatus, CallVm, Idle, JoinFailed, Joined, Joining, MuteVm,
};
use photon_api::{Observable, RoomId};

use crate::client_port::CallPortError;
use crate::request_ui_wake;

/// What the call service shares with the futures it hands out.
#[derive(Debug)]
pub struct CallShared {
    vm: Observable<CallVm>,
    /// A call is joining, joined or leaving; no second one starts until it ends.
    running: Mutex<bool>,
}

impl CallShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(CallVm::default(), request_ui_wake),
            running: Mutex::new(false),
        }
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
