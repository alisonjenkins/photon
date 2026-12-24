//! The privacy page: what other people learn about this account, and who may reach it.
//!
//! Who is ignored is kept by the homeserver, so its button asks the frontend to open a card
//! that talks to it.

use photon_api::events::Surface;
use photon_api::settings::Edit;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use serde::Deserialize;
use serde::Serialize;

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

/// The surface a button of this page opens; `None` for an id that is not one of its buttons.
#[must_use]
pub fn surface_of(action: &str) -> Option<Surface> {
    (action == OPEN_IGNORED).then_some(Surface::IgnoredPeople)
}

/// The row of ignored people, for a GUI that has their card.
#[must_use]
pub fn ignored_rows() -> Vec<Row> {
    vec![
        Row::note("ignored", "Ignored people")
            .hint("You see none of their messages or invites. Ignore someone from their profile.")
            .action(OPEN_IGNORED, "Manage…"),
    ]
}

/// What the privacy page keeps.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each is a choice of its own on the page"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacyPrefs {
    /// Other people see how far this account has read.
    pub read_receipts: bool,
    /// Photos and videos go without the place, time and device they were made with.
    pub strip_photo_details: bool,
}

impl Default for PrivacyPrefs {
    fn default() -> Self {
        Self {
            read_receipts: true,
            strip_photo_details: true,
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
            Row::toggle(
                "strip_photo_details",
                "Remove location from photos and videos",
                self.strip_photo_details,
            )
            .hint(
                "Phones save where and when a photo was taken, and with what. Photon takes that \
                 out before sending, and the picture looks the same. A video also loses its \
                 subtitles, as some cameras write the place there. Works on JPEG, PNG, WebP, \
                 HEIC, AVIF, MP4 and MOV files. Any other kind goes as it is, such as TIFF, \
                 camera RAW, GIF, WebM and MKV.",
            ),
        ]
    }

    fn apply(&mut self, row: &str, edit: &Edit) -> Applied {
        match (row, edit) {
            ("read_receipts", Edit::Toggle(on)) => Applied::of(&mut self.read_receipts, *on),
            ("strip_photo_details", Edit::Toggle(on)) => {
                Applied::of(&mut self.strip_photo_details, *on)
            }
            _ => Applied::NotMine,
        }
    }
}
