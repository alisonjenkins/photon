//! The privacy page: what other people learn about this account, who may reach it, and who at
//! this computer may read along.
//!
//! Who is ignored is kept by the homeserver, so its button asks the frontend to open a card
//! that talks to it. The rows of the lock are [`crate::app_lock`]'s, shown below it.

use photon_api::app_lock::PinChange;
use photon_api::events::Surface;
use photon_api::settings::Edit;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use serde::Deserialize;
use serde::Serialize;

use crate::invite_block::InviteBlock;
use crate::invite_block::Offer;
use crate::settings::Applied;
use crate::settings::Setting;
use crate::settings::SettingsPage;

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

/// The switch that refuses every invite.
pub const BLOCK_INVITES: &str = "block-invites";

const BLOCKS: &str = "Your homeserver refuses every new invite, on all your devices. The person who invites you is told.";

/// The switch that refuses invites, as `invites` stands, and the row of ignored people, for a
/// GUI that has their card.
#[must_use]
pub fn more_rows(invites: &InviteBlock) -> Vec<Row> {
    vec![
        block_invites(invites),
        Row::note("ignored", "Ignored people")
            .hint("You see none of their messages or invites. Ignore someone from their profile.")
            .action(OPEN_IGNORED, "Manage…"),
    ]
}

/// What the privacy page keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacyPrefs {
    /// Other people see how far this account has read.
    pub read_receipts: bool,
}

impl Default for PrivacyPrefs {
    fn default() -> Self {
        Self {
            read_receipts: true,
        }
    }
}

impl Setting for PrivacyPrefs {
    const KEY: &'static str = "privacy";
}

impl SettingsPage for PrivacyPrefs {
    const PAGE: PageInfo = PAGE;

    fn rows(&self) -> Vec<Row> {
        vec![
            Row::toggle(
                "read_receipts",
                "Show others what you have read",
                self.read_receipts,
            )
            .hint(
                "When off, only your homeserver knows, so your own devices still agree on what \
                 is unread. You still see what others have read.",
            ),
        ]
    }

    fn apply(&mut self, row: &str, edit: &Edit) -> Applied {
        match (row, edit) {
            ("read_receipts", Edit::Toggle(on)) => Applied::of(&mut self.read_receipts, *on),
            _ => Applied::NotMine,
        }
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
