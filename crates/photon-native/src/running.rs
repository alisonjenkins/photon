//! Starting Photon while it already runs: the second one hands over what it was started for,
//! such as a link, and ends.
//!
//! The one that holds the store's lock listens on a Unix socket beside the lock, so only a
//! Photon with the same data answers. The desktop's user alone may write to it. What comes
//! through is as little trusted as a link in a message.

#[cfg(unix)]
mod socket;
#[cfg(unix)]
pub use socket::hand_over;
#[cfg(unix)]
pub use socket::listen;

/// What another start of Photon asks of the one that runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// Come to the front.
    Show,
    /// Come to the front and open this link.
    Open(String),
}
