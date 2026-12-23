//! The desktop's Do Not Disturb.

/// Asks the desktop whether the user wants to be left alone.
pub trait DoNotDisturb: Send + Sync {
    /// Run `act`, unless Do Not Disturb is on. Returns at once: asking can take a moment, so
    /// `act` may run later, on another thread. It runs too when the desktop does not say.
    fn unless_on(&self, act: Box<dyn FnOnce() + Send>);
}
