//! Photon's icon in the desktop's tray.

use std::sync::Arc;

/// What the icon says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrayState {
    /// The line shown when the pointer rests on the icon.
    pub label: String,
    /// The user is mentioned in a room they have not read.
    pub mentioned: bool,
    /// Something is unread.
    pub unread: bool,
}

/// What the user did with the icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayPress {
    /// Bring the window up. Also sent when the tray went away and took the icon with it, as a
    /// closed window has no other way back.
    Show,
    /// End the app.
    Quit,
}

/// Told what the user did, from any thread.
pub type OnTrayPress = Arc<dyn Fn(TrayPress) + Send + Sync>;

/// The desktop's tray. Every call returns at once.
pub trait Tray: Send + Sync {
    /// Tell `pressed` what the user does with the icon from now on.
    fn listen(&self, pressed: OnTrayPress);

    /// Show the icon as `state`, putting it in the tray if it is not there.
    fn show(&self, state: TrayState);

    /// Take the icon away.
    fn hide(&self);

    /// Whether the icon is in a tray now. A desktop may have none.
    fn is_visible(&self) -> bool;
}
