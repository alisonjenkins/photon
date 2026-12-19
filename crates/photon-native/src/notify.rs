//! Desktop notifications for any front end.
//!
//! A front end hands each notice the core pushed to a [`Notifier`]; when the user clicks
//! one, the room it names comes back through the click callback so the front end can open it.
//! `notify-rust` stays in here: the iced and Bevy sides see only the trait and the closure.
//! The trait and the notice build everywhere, the browser included; only the desktop's
//! notifier is native.

use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
mod desktop;
#[cfg(not(target_arch = "wasm32"))]
pub use desktop::DesktopNotifier;

/// One notification to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// The room to open when the notification is clicked.
    pub room_id: String,
    pub title: String,
    pub body: String,
}

/// Shows notices. A front end takes one by injection and never names the service behind it.
pub trait Notifier: Send + Sync {
    /// Show `notice`; returns at once.
    fn show(&self, notice: Notice);
}

/// Called with the room id of a clicked notification, from a background thread.
pub type OnClick = Arc<dyn Fn(String) + Send + Sync>;
