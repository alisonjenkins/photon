//! The privacy page: what other people learn about this account.

use photon_api::settings::Edit;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use serde::Deserialize;
use serde::Serialize;

use crate::settings::Applied;
use crate::settings::Setting;
use crate::settings::SettingsPage;

/// The page's place in the list.
pub const PAGE: PageInfo = PageInfo {
    id: "privacy",
    title: "Privacy",
    order: 47,
};

/// What the privacy page keeps.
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
                 out before sending, and the picture looks the same. Works on JPEG, PNG, WebP, \
                 HEIC, AVIF, MP4 and MOV files.",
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
