//! Desktop notifications for any front end.
//!
//! A front end hands each notice the core pushed to a [`Notifier`]; when the user clicks
//! one, the room it names comes back through the click callback so the front end can open it,
//! mark it read, or answer.
//! `notify-rust` stays in here: the iced and Bevy sides see only the trait and the closure.
//! The trait and the notice build everywhere, the browser included; only the desktop's
//! notifier is native.

use photon_text::tr;
use std::sync::Arc;

#[cfg(all(not(target_arch = "wasm32"), any(target_os = "android", test)))]
mod android;
#[cfg(target_os = "android")]
pub use android::AndroidNotifier;
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
mod desktop;
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub use desktop::DesktopNotifier;

/// One notification to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// The room to open when the notification is clicked.
    pub room_id: String,
    pub title: String,
    pub body: String,
    /// Offer to mark the room read: the notice is about messages.
    pub can_mark_read: bool,
    /// Offer a field to answer in, where the desktop has one.
    pub can_reply: bool,
}

/// What the user pressed on a notification.
#[derive(Clone, PartialEq, Eq)]
pub enum Pressed {
    /// The notification itself: open what it is about.
    Open,
    /// Its button that marks the room read.
    MarkRead,
    /// Its field to answer in, with what the user wrote.
    Reply(String),
}

// What the user wrote stays out of logs.
impl std::fmt::Debug for Pressed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Open => tr!("Open"),
            Self::MarkRead => "MarkRead",
            Self::Reply(_) => tr!("Reply"),
        })
    }
}

/// Shows notices. A front end takes one by injection and never names the service behind it.
pub trait Notifier: Send + Sync {
    /// Show `notice`; returns at once.
    fn show(&self, notice: Notice);
}

/// Called with the room id of a notification and what the user pressed on it, from a background
/// thread.
pub type OnClick = Arc<dyn Fn(String, Pressed) + Send + Sync>;

/// The notifier of this platform. `on_click` gets the room of a clicked notice; Android does not
/// say which room was tapped, so it is never called there.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
#[cfg_attr(target_os = "android", allow(clippy::needless_pass_by_value))]
pub fn platform_notifier(on_click: OnClick) -> Arc<dyn Notifier> {
    #[cfg(target_os = "android")]
    {
        let _ = on_click;
        Arc::new(AndroidNotifier)
    }
    #[cfg(not(target_os = "android"))]
    {
        Arc::new(DesktopNotifier::new(on_click))
    }
}
