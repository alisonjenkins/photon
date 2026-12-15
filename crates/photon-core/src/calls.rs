//! Joining and leaving a call, served through `CallApi`.

use std::sync::{Arc, Mutex, PoisonError};

use photon_api::calls::{
    Call, CallFailure, CallStatus, CallVm, Idle, JoinFailed, Joined, Joining, MuteVm,
    ParticipantRow,
};
use photon_api::{Observable, RoomId, UserId};

use crate::call::state::{CallError, CallState};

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
            vm.participants = Arc::default();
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

/// What frontends see of a call, read off what its task last reported. The only way a
/// [`CallVm`] is made, so the view model cannot disagree with the call task.
#[must_use]
pub fn vm_of(detail: &CallDetail) -> CallVm {
    CallVm {
        status: status_of(&detail.call.state),
        room: detail.call.room_id.as_deref().map(RoomId::new),
        participants: participants_of(detail),
        // Muted means not capturing: with no call nothing is live, so the microphone shows
        // muted and the camera off.
        mute: MuteVm {
            microphone_muted: !detail.controls.microphone_live,
            camera_on: detail.controls.camera_live,
        },
    }
}

fn status_of(state: &CallState) -> CallStatus {
    match state {
        CallState::Idle => CallStatus::Idle,
        CallState::Joining(_) => CallStatus::Joining,
        CallState::Connected => CallStatus::Connected,
        CallState::Reconnecting { attempt, .. } => CallStatus::Reconnecting { attempt: *attempt },
        CallState::Failed(error) => CallStatus::Failed(failure_from(error)),
        CallState::Leaving(_) => CallStatus::Leaving,
    }
}

const fn failure_from(error: &CallError) -> CallFailure {
    match error {
        CallError::MembershipNotSent { .. } => CallFailure::MembershipNotSent,
        CallError::JwtRefused { .. } => CallFailure::TokenRefused,
        CallError::SfuUnreachable { .. } => CallFailure::MediaServerUnreachable,
        CallError::ReconnectGaveUp { attempts } => CallFailure::ReconnectGaveUp {
            attempts: *attempts,
        },
    }
}

/// One row per person, this user first, then the others in the order they joined. A person
/// with two devices gets one row, speaking when either device speaks.
fn participants_of(detail: &CallDetail) -> Arc<[ParticipantRow]> {
    let mut rows: Vec<ParticipantRow> = Vec::new();
    let devices = detail.members.own.iter().chain(&detail.members.others);
    for device in devices {
        if rows.iter().any(|row| row.user.as_str() == device.user_id) {
            continue;
        }
        rows.push(ParticipantRow {
            user: UserId::new(device.user_id.as_str()),
            speaking: detail.speaking.user_is_speaking(&device.user_id),
            microphone_muted: detail.mic_muted.user_is_muted(&device.user_id),
        });
    }
    rows.into()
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
    use crate::call::members::{CallMembers, Speaking};
    use crate::call::mic_muted::MicMuted;
    use crate::call::state::{JoiningProgress, LeavingProgress, ReconnectPhase};
    use crate::call::status::CallStatus as CallStatusDetail;
    use elementium_platform::call_media::ParticipantId;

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

    fn device(user: &str, device: &str) -> ParticipantId {
        ParticipantId {
            user_id: user.to_owned(),
            device_id: device.to_owned(),
        }
    }

    fn in_state(state: CallState) -> CallDetail {
        CallDetail {
            call: CallStatusDetail {
                room_id: Some("!room:example.org".to_owned()),
                state,
                participants: 0,
            },
            ..CallDetail::default()
        }
    }

    #[test]
    fn each_call_state_shows_as_its_status() {
        let cases = [
            (CallState::Idle, CallStatus::Idle),
            (
                CallState::Joining(JoiningProgress::default()),
                CallStatus::Joining,
            ),
            (CallState::Connected, CallStatus::Connected),
            (
                CallState::Reconnecting {
                    attempt: 2,
                    phase: ReconnectPhase::InFlight,
                },
                CallStatus::Reconnecting { attempt: 2 },
            ),
            (
                CallState::Leaving(LeavingProgress::default()),
                CallStatus::Leaving,
            ),
        ];
        for (state, status) in cases {
            assert_eq!(vm_of(&in_state(state)).status, status);
        }
    }

    #[test]
    fn each_call_error_shows_as_its_failure() {
        let reason = || "refused".to_owned();
        let cases = [
            (
                CallError::MembershipNotSent { reason: reason() },
                CallFailure::MembershipNotSent,
            ),
            (
                CallError::JwtRefused { reason: reason() },
                CallFailure::TokenRefused,
            ),
            (
                CallError::SfuUnreachable { reason: reason() },
                CallFailure::MediaServerUnreachable,
            ),
            (
                CallError::ReconnectGaveUp { attempts: 5 },
                CallFailure::ReconnectGaveUp { attempts: 5 },
            ),
        ];
        for (error, failure) in cases {
            assert_eq!(
                vm_of(&in_state(CallState::Failed(error))).status,
                CallStatus::Failed(failure)
            );
        }
    }

    #[test]
    fn the_room_comes_from_the_detail() {
        assert_eq!(vm_of(&CallDetail::default()).room, None);
        assert_eq!(
            vm_of(&in_state(CallState::Connected)).room,
            Some(RoomId::new("!room:example.org"))
        );
    }

    #[test]
    fn the_mute_controls_come_from_what_is_live() {
        let mut detail = in_state(CallState::Connected);
        detail.controls.microphone_live = true;
        detail.controls.camera_live = true;
        assert_eq!(
            vm_of(&detail).mute,
            MuteVm {
                microphone_muted: false,
                camera_on: true
            }
        );
        // No call: nothing is captured, so the microphone shows muted and the camera off.
        assert_eq!(
            vm_of(&CallDetail::default()).mute,
            MuteVm {
                microphone_muted: true,
                camera_on: false
            }
        );
    }

    #[test]
    fn one_row_per_person_with_who_speaks_and_who_is_muted() {
        let mut detail = in_state(CallState::Connected);
        detail.members = CallMembers {
            own: Some(device("@me:example.org", "A")),
            others: vec![
                device("@bob:example.org", "B1"),
                device("@amy:example.org", "C"),
                device("@bob:example.org", "B2"),
            ],
        };
        detail.speaking = Speaking::new(vec![device("@bob:example.org", "B2")]);
        detail.mic_muted = MicMuted::new(vec!["@amy:example.org".to_owned()]);
        let row = |user: &str, speaking, microphone_muted| ParticipantRow {
            user: UserId::new(user),
            speaking,
            microphone_muted,
        };
        assert_eq!(
            *vm_of(&detail).participants,
            [
                row("@me:example.org", false, false),
                row("@bob:example.org", true, false),
                row("@amy:example.org", false, true),
            ]
        );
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
