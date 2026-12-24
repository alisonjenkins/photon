//! The privacy page: who may reach the user, and who at this computer may read along.
//!
//! Who is ignored is kept by the homeserver, so that button asks the frontend to open a card
//! that talks to it. The rows of the lock are [`crate::app_lock`]'s, shown below it.

use photon_api::app_lock::PinChange;
use photon_api::events::Surface;
use photon_api::settings::{Page, PageInfo, Row};

/// The page's place in the list: after the account.
pub const PAGE: PageInfo = PageInfo {
    id: "privacy",
    title: "Privacy",
    order: 15,
};

/// The button that opens the card of ignored people.
pub const OPEN_IGNORED: &str = "open-ignored";

/// The row about the PIN, and its buttons.
pub const PIN: &str = "pin";
pub const SET_PIN: &str = "set-pin";
pub const CHANGE_PIN: &str = "change-pin";
pub const REMOVE_PIN: &str = "remove-pin";
/// The row that says when Photon locks by itself.
pub const LOCK_AFTER: &str = "lock-after";
/// The row, and its button, that locks at once.
pub const LOCK_NOW: &str = "lock-now";

/// The surface a button of this page opens; `None` for an id that is not one of its buttons.
#[must_use]
pub fn surface_of(action: &str) -> Option<Surface> {
    match action {
        OPEN_IGNORED => Some(Surface::IgnoredPeople),
        SET_PIN => Some(Surface::Pin(PinChange::Set)),
        CHANGE_PIN => Some(Surface::Pin(PinChange::Replace)),
        REMOVE_PIN => Some(Surface::Pin(PinChange::TurnOff)),
        _ => None,
    }
}

/// The page.
#[must_use]
pub fn page() -> Page {
    Page {
        info: PAGE,
        rows: vec![
            Row::note("ignored", "Ignored people")
                .hint("You see none of their messages or invites. Ignore someone from their profile.")
                .action(OPEN_IGNORED, "Manage…"),
        ],
    }
}
