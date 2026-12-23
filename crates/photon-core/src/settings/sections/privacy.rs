//! The privacy page: who may reach the user.
//!
//! What it changes is kept by the homeserver, so its button asks the frontend to open a card
//! that talks to it.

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

/// The surface a button of this page opens; `None` for an id that is not one of its buttons.
#[must_use]
pub fn surface_of(action: &str) -> Option<Surface> {
    (action == OPEN_IGNORED).then_some(Surface::IgnoredPeople)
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
