//! Streamer mode: what others must not see while the screen is shown to them (backlog B118).

use crate::observable::Observable;

/// Shown in place of a personal detail while streamer mode hides them.
pub const HIDDEN: &str = "Hidden by streamer mode";

/// Tells whether personal details are to stay off the screen.
pub trait StreamerApi {
    /// Whether the GUI leaves out what it shows of the user's own: their Matrix address and a
    /// new recovery key. The core leaves out what is in its own view models.
    fn details_hidden(&self) -> &Observable<bool>;
}
