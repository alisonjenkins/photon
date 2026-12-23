//! The privacy page: who may reach the user.
//!
//! What it changes is kept by the homeserver, so its button asks the frontend to open a card
//! that talks to it.

use std::sync::Arc;

use photon_api::events::Surface;
use photon_api::settings::{Edit, Page, PageInfo, Row};
use photon_api::show_media::ShowMedia;

use crate::invite_block::{InviteBlock, InviteBlockShared, Offer};
use crate::settings::SettingsService;
use crate::show_media::{Choice, ShowMediaShared};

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

const COVERS: &str = "Other pictures stay covered, and are not downloaded, until you press them. Element uses the same choice.";

const BLOCKS: &str = "Your homeserver refuses every new invite, on all your devices. The person who invites you is told.";

/// The choice of which pictures show without asking.
pub const SHOW_MEDIA: &str = "show-media";

/// What the page is built from, to show it again as either part changes.
#[derive(Debug)]
pub struct PrivacyPage {
    pub settings: Arc<SettingsService>,
    pub invites: Arc<InviteBlockShared>,
    pub pictures: Arc<ShowMediaShared>,
}

impl PrivacyPage {
    /// Show the page as things now stand.
    pub fn show(&self) {
        self.settings
            .show(page(&self.invites.shown(), &self.pictures.choice()));
    }
}

/// The choice the edit `edit` of the [`SHOW_MEDIA`] row picks.
#[must_use]
pub fn picked(edit: &Edit) -> Option<ShowMedia> {
    match edit {
        Edit::Choose(at) => ShowMedia::ALL.get(*at).copied(),
        _ => None,
    }
}

/// The page, with the switch as `invites` stands and the choice as `pictures` does.
#[must_use]
pub fn page(invites: &InviteBlock, pictures: &Choice) -> Page {
    Page {
        info: PAGE,
        rows: vec![
            show_media(pictures),
            block_invites(invites),
            Row::note("ignored", "Ignored people")
                .hint("You see none of their messages or invites. Ignore someone from their profile.")
                .action(OPEN_IGNORED, "Manage…"),
        ],
    }
}

fn show_media(pictures: &Choice) -> Row {
    let options = ShowMedia::ALL.map(ShowMedia::label);
    let at = ShowMedia::ALL
        .iter()
        .position(|choice| Some(*choice) == pictures.now);
    // Past the end lights none: the choice is not known yet.
    let row = Row::choice(
        SHOW_MEDIA,
        "Show pictures",
        options,
        at.unwrap_or(options.len()),
    );
    match (&pictures.failure, pictures.busy) {
        (Some(failure), _) => row.hint(failure.to_string()),
        (None, true) => row.hint("Asking the server…"),
        (None, false) => row.hint(COVERS),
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
