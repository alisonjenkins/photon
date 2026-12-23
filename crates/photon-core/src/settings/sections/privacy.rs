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
    /// Links in messages show what they lead to.
    pub link_previews: bool,
    /// So do links in encrypted rooms, which tells the homeserver of them.
    pub link_previews_encrypted: bool,
}

impl Default for PrivacyPrefs {
    fn default() -> Self {
        Self {
            read_receipts: true,
            link_previews: true,
            link_previews_encrypted: false,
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
            Row::toggle("link_previews", "Show previews of links", self.link_previews).hint(
                "Your homeserver reads the page and sends its title and picture, so the site \
                 does not learn about you.",
            ),
            Row::toggle(
                "link_previews_encrypted",
                "Show them in encrypted rooms too",
                self.link_previews_encrypted,
            )
            .hint(
                "Your homeserver cannot read encrypted messages. With this on, it learns which \
                 links are in them.",
            ),
        ]
    }

    fn apply(&mut self, row: &str, edit: &Edit) -> Applied {
        match (row, edit) {
            ("read_receipts", Edit::Toggle(on)) => Applied::of(&mut self.read_receipts, *on),
            ("link_previews", Edit::Toggle(on)) => Applied::of(&mut self.link_previews, *on),
            ("link_previews_encrypted", Edit::Toggle(on)) => {
                Applied::of(&mut self.link_previews_encrypted, *on)
            }
            _ => Applied::NotMine,
        }
    }
}
