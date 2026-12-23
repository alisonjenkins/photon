//! The privacy page: who may reach the user.
//!
//! What it changes is kept by the homeserver, so its button asks the frontend to open a card
//! that talks to it.

use photon_api::events::Surface;
use photon_api::settings::{Page, PageInfo, Row};

use crate::invite_block::{InviteBlock, Offer};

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

/// The switch that refuses every invite.
pub const BLOCK_INVITES: &str = "block-invites";

const BLOCKS: &str = "Your homeserver refuses every new invite, on all your devices. The person who invites you is told.";

/// The page, with the switch as `invites` stands.
#[must_use]
pub fn page(invites: &InviteBlock) -> Page {
    Page {
        info: PAGE,
        rows: vec![
            block_invites(invites),
            Row::note("ignored", "Ignored people")
                .hint("You see none of their messages or invites. Ignore someone from their profile.")
                .action(OPEN_IGNORED, "Manage…"),
        ],
    }
}

fn block_invites(invites: &InviteBlock) -> Row {
    let label = "Block invites";
    let row = match invites.offer {
        Offer::Unknown => Row::value(BLOCK_INVITES, label, "Not known yet"),
        Offer::Missing => Row::value(BLOCK_INVITES, label, "Not offered by your homeserver"),
        Offer::Now(on) => Row::toggle(BLOCK_INVITES, label, on),
    };
    match (&invites.failure, invites.busy) {
        (Some(failure), _) => row.hint(failure.to_string()),
        (None, true) => row.hint("Asking the server…"),
        (None, false) => row.hint(BLOCKS),
    }
}
