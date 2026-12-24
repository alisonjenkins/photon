//! Being the app that the desktop opens `matrix:` links with.

/// The desktop's choice of app for `matrix:` links. The choice is the desktop's own, and other
/// programs change it too, so it is asked rather than remembered.
pub trait MatrixLinks: Send + Sync {
    /// Whether the desktop opens `matrix:` links in Photon.
    fn is_on(&self) -> bool;

    /// Open `matrix:` links in Photon from now on, or leave them to the app before it.
    ///
    /// # Errors
    /// The system's error when the choice could not be changed.
    fn set(&self, on: bool) -> std::io::Result<()>;
}
