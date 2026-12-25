//! The mouse and keyboard of a monitor being shared, for whoever its user lets control it
//! (spec 021 B41).
//!
//! On Linux under Wayland, through the virtual pointer and keyboard that niri, Sway and other
//! desktops give applications. Elsewhere there is none yet, and nobody can ask for control.

use std::sync::Arc;

use photon_platform::ScreenInput;
use photon_screen::share::MonitorPlace;

mod modifiers;
mod place;
mod wayland;

/// The mouse and keyboard of the monitor at `place`; `None` when this desktop lets no
/// application use them, or it does not say which of its monitors that is. Asks the desktop,
/// so it can take a moment.
#[must_use]
pub fn of_monitor(place: MonitorPlace) -> Option<Arc<dyn ScreenInput>> {
    match wayland::WaylandInput::find(place) {
        Ok(input) => Some(Arc::new(input)),
        Err(error) => {
            tracing::info!(%error, "nobody can control the shared screen");
            None
        }
    }
}
