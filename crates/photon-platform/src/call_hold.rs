//! Letting a call go on while the app is not in front, as on a locked phone.

/// Asks the system to leave a call its microphone, sound and network.
pub trait HoldCall: Send + Sync {
    /// A call goes on from now on, or has ended. Returns at once and does not call back into the
    /// core; a system that refuses is logged by the implementation.
    fn set_in_call(&self, in_call: bool);
}
