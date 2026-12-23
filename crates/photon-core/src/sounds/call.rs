//! Which sound a change of the running call makes, besides people coming and going.

use photon_api::sounds::SoundId;

use super::call_change;
use crate::call::state::CallState;
use crate::call::status::CallDetail;

/// The sound for the call going from `before` to `after`, if it makes one.
///
/// At most one, and what matters most: that the call is lost, then who came and went, then a share that ended,
/// then the own microphone.
#[must_use]
pub fn sound_of(before: &CallDetail, after: &CallDetail) -> Option<SoundId> {
    if lost(&before.call.state, &after.call.state) {
        return Some(SoundId::CallDropped);
    }
    if let Some(moved) = call_change(&before.members, &after.members) {
        return Some(moved);
    }
    // The microphone and the shares of a call that starts or ends make no sound of their own.
    if !(is_up(&before.call.state) && is_up(&after.call.state)) {
        return None;
    }
    if share_ended(before, after) {
        return Some(SoundId::ShareEnded);
    }
    match (before.controls.microphone_live, after.controls.microphone_live) {
        (true, false) => Some(SoundId::Mute),
        (false, true) => Some(SoundId::Unmute),
        _ => None,
    }
}

const fn is_up(state: &CallState) -> bool {
    matches!(state, CallState::Connected)
}

/// The connection broke, or the call gave up getting it back.
const fn lost(before: &CallState, after: &CallState) -> bool {
    match after {
        CallState::Reconnecting { .. } => is_up(before),
        CallState::Failed(_) => is_up(before) || matches!(before, CallState::Reconnecting { .. }),
        _ => false,
    }
}

/// The own screen share ended, or one of the others'.
fn share_ended(before: &CallDetail, after: &CallDetail) -> bool {
    (before.controls.screen_live && !after.controls.screen_live)
        || before
            .remote
            .sharing
            .iter()
            .any(|user| !after.remote.sharing.contains(user))
}
