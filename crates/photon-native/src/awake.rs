//! Keeping the screen on while a call runs: nobody touches the keyboard to listen.
//!
//! [`Awake`] asks the desktop not to turn the screen off or lock it for being idle, for as
//! long as it is held. On Linux that is the `org.freedesktop.ScreenSaver` service, which the
//! desktop or the compositor offers, and where there is none the portal's `Inhibit`. The
//! desktop is asked on a task of its own, so a call never waits for it, and one that refuses
//! only leaves the screen as it was.

use futures_channel::oneshot;

mod desktop;

/// What the desktop tells the person, where it says why the screen stays on.
const REASON: &str = "In a call";

/// Keeps the screen on until dropped.
#[derive(Debug)]
pub struct Awake {
    /// Dropped with this; the task that holds the desktop's promise ends then.
    _held: oneshot::Sender<()>,
}

impl Awake {
    /// Ask the desktop to keep the screen on. Must be called on the tokio runtime.
    #[must_use]
    pub fn keep() -> Self {
        let (held, released) = oneshot::channel();
        tokio::spawn(async move {
            match desktop::hold(REASON).await {
                Ok(promise) => {
                    tracing::info!("the screen stays on for the call");
                    // Errs once the sender is dropped, which is the news.
                    let _ = released.await;
                    promise.release().await;
                    tracing::info!("the screen may turn off again");
                }
                Err(error) => {
                    tracing::warn!(%error, "the desktop does not keep the screen on");
                }
            }
        });
        Self { _held: held }
    }
}
