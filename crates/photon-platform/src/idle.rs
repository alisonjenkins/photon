//! Hearing when the person stops using the computer, and when they come back.
//!
//! Photon shows them as away once they have been idle a while (spec 018), the way other chat
//! apps do. Idle means the whole desktop, not only Photon's window, so someone playing a game
//! beside it does not look away. The desktop says so itself, as events, where it can (the
//! Wayland `ext-idle-notify-v1` protocol): nothing polls, so an idle app wakes for nothing. A
//! platform with no such events has no [`IdleWatch`].

/// Keeps a watch running until it is dropped. Shared between threads everywhere: the page in a
/// browser has no idle events, so nothing there has to be kept off them.
pub type IdleGuard = Box<dyn std::any::Any + Send + Sync>;

/// Why watching could not start.
#[derive(Debug, thiserror::Error)]
pub enum IdleWatchError {
    /// The desktop does not say when its user is idle (an X11 session, or a compositor
    /// without the protocol).
    #[error("the desktop does not say when its user is idle")]
    Unavailable(#[source] crate::BoxError),
}

/// Called with `true` once the person has been idle the whole wait, and `false` when they
/// come back. May run on any thread, so it must only hand the news on.
pub type IdleSink = std::sync::Arc<dyn Fn(bool) + Send + Sync>;

/// Tells the app when the person went idle and when they came back.
pub trait IdleWatch: Send + Sync {
    /// Starts watching and calls `on_change` with `true` once the person has not touched the
    /// computer for `after`, then with `false` when they do. Watching stops when the returned
    /// guard is dropped.
    ///
    /// # Errors
    /// [`IdleWatchError::Unavailable`] when the desktop does not say.
    fn watch(
        &self,
        after: std::time::Duration,
        on_change: IdleSink,
    ) -> Result<IdleGuard, IdleWatchError>;
}
