//! Starting Photon when the user logs in to the computer.

/// The desktop's list of programs to start at login. The list is the desktop's own, and other
/// programs change it too, so it is asked rather than remembered.
pub trait StartAtLogin: Send + Sync {
    /// Whether Photon starts at login.
    fn is_on(&self) -> bool;

    /// Start Photon at login from now on, or no longer.
    ///
    /// # Errors
    /// The system's error when the list could not be changed.
    fn set(&self, on: bool) -> std::io::Result<()>;
}
