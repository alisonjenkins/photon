//! Keeping the screen on while nobody touches the computer, as in a call.

/// Asks the desktop to keep the screen on.
pub trait StayAwake: Send + Sync {
    /// Keep the screen on from now on, or let it go off again. Returns at once; a desktop
    /// that refuses is logged by the implementation, as there is nothing else to do about it.
    fn set(&self, awake: bool);
}
