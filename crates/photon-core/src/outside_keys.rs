//! Call controls pressed outside Photon's window: a key the desktop binds, a stream deck, a
//! script. They do what the call bar's buttons do, so they work while a game has the keyboard.

use crate::CallShared;
use crate::call::controls::CallControlRequest;
use crate::call::state::CallState;

/// What can be pressed from outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallKey {
    /// Mute the microphone, or unmute it.
    Mute,
    /// Hear nobody and mute the microphone, or undo it.
    Deafen,
    /// Save the last moments of the own screen share.
    SaveClip,
}

impl CallShared {
    /// `key` was pressed somewhere outside Photon. False when there is nothing for it to act
    /// on: no call, or no share to save.
    #[tracing::instrument(name = "call.outside_key", skip(self))]
    pub fn press(&self, key: CallKey) -> bool {
        let (_, detail) = self.detail();
        if !matches!(
            detail.call.state,
            CallState::Connected | CallState::Reconnecting { .. }
        ) {
            tracing::info!("ignored: no call is up");
            return false;
        }
        match key {
            CallKey::Mute => {
                self.send(CallControlRequest::SetMuted(detail.controls.microphone_live));
            }
            CallKey::Deafen => {
                self.send(CallControlRequest::SetDeafened(!detail.controls.deafened));
            }
            CallKey::SaveClip => return self.save_clip(),
        }
        true
    }
}
