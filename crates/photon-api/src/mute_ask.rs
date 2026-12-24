//! Asking someone in the call to mute their microphone (spec 021 B9).
//!
//! It is only ever asked: the other person decides, and nothing mutes them from afar.

use crate::calls::{Call, Joined};
use crate::ids::UserId;

/// What the core offers for asks to mute. Who asks this user shows in
/// [`CallVm::mute_asks`](crate::calls::CallVm::mute_asks).
pub trait MuteAskApi: Sized {
    /// Ask `user` to mute their microphone. Their client shows it if it is Photon; no answer
    /// comes back but their microphone going off.
    fn ask_to_mute(&self, call: &Call<Joined>, user: &UserId);

    /// Not now: the asks go without muting, and those who asked are not shown again for a
    /// while. Muting the microphone lets the asks go as well.
    fn dismiss_mute_asks(&self, call: &Call<Joined>);
}
