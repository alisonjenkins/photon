//! The privacy page: what other people learn about this account, who may reach it, and who at
//! this computer may read along.
//!
//! Who is ignored is kept by the homeserver, so its button asks the frontend to open a card
//! that talks to it. The rows of the lock are [`crate::app_lock`]'s, shown below it.

use std::sync::Arc;

use photon_api::app_lock::PinChange;
use photon_api::events::Surface;
use photon_api::settings::Edit;
use photon_api::settings::PageGroup;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use photon_api::show_media::ShowMedia;
use photon_text::tr;
use serde::Deserialize;
use serde::Serialize;

use crate::hidden_emoji::HiddenEmoji;
use crate::hidden_words::HiddenWords;
use crate::invite_block::InviteBlock;
use crate::invite_block::InviteBlockShared;
use crate::invite_block::Offer;
use crate::settings::Applied;
use crate::settings::Setting;
use crate::settings::SettingsPage;
use crate::settings::SettingsService;
use crate::show_media::Choice;
use crate::show_media::ShowMediaShared;

/// The page's place in the list: after the account.
pub const PAGE: PageInfo = PageInfo {
    id: "privacy",
    title: "Privacy",
    group: PageGroup::Account,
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

const COVERS: &str = "Other pictures stay covered, and are not downloaded, until you press them. Element uses the same choice.";

const BLOCKS: &str = "Your homeserver refuses every new invite, on all your devices. The person who invites you is told.";

/// The choice of which pictures show without asking.
pub const SHOW_MEDIA: &str = "show-media";

/// The words that hide a message.
pub const HIDDEN_WORDS: &str = "hidden-words";

/// The custom emoji and stickers hidden one at a time, and the button that shows them again.
pub const HIDDEN_EMOJI: &str = "hidden-emoji";
pub const SHOW_EMOJI: &str = "show-emoji";

/// What the rows past the page's own are built from, to show them again as any part changes.
#[derive(Debug)]
pub struct MoreRows {
    pub settings: Arc<SettingsService>,
    pub invites: Arc<InviteBlockShared>,
    pub pictures: Arc<ShowMediaShared>,
}

impl MoreRows {
    /// Show the rows as things now stand.
    pub fn show(&self) {
        self.settings.show_more(
            PAGE.id,
            "people",
            more_rows(
                &self.invites.shown(),
                &self.pictures.choice(),
                &self.settings.value().unwrap_or_default(),
                &self.settings.value().unwrap_or_default(),
            ),
        );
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

/// The choice of pictures as `pictures` stands, the switch that refuses invites as `invites`
/// does, the `words` that hide a message, how many `emoji` are hidden, and the row of ignored
/// people, for a GUI that has their card.
fn more_rows(
    invites: &InviteBlock,
    pictures: &Choice,
    words: &HiddenWords,
    emoji: &HiddenEmoji,
) -> Vec<Row> {
    vec![
        show_media(pictures),
        block_invites(invites),
        Row::text(
            HIDDEN_WORDS,
            "Hide messages with these words",
            words.words.join(", "),
            "None",
        )
        .hint(
            "Put commas between them. What others write with one of them is covered until you \
             press Show. Search and lists such as pinned messages still show it. The words stay \
             on this computer.",
        ),
        hidden_emoji(emoji),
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
    /// Links in messages show what they lead to.
    pub link_previews: bool,
    /// So do links in encrypted rooms, which tells the homeserver of them.
    pub link_previews_encrypted: bool,
    /// Photos and videos go without the place, time and device they were made with.
    pub strip_photo_details: bool,
    /// Custom emoji are pictures in encrypted rooms too, which tells the homeserver of them.
    pub emoji_encrypted: bool,
}

impl Default for PrivacyPrefs {
    fn default() -> Self {
        Self {
            read_receipts: true,
            link_previews: true,
            link_previews_encrypted: false,
            strip_photo_details: true,
            emoji_encrypted: true,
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
            Row::toggle(
                "emoji_encrypted",
                "Load custom emoji in encrypted rooms",
                self.emoji_encrypted,
            )
            .hint(
                "Your homeserver learns which ones a message has, but not its words. When off, \
                 you see their names. This is about custom emoji only, not the usual ones.",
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
            ("link_previews", Edit::Toggle(on)) => Applied::of(&mut self.link_previews, *on),
            ("link_previews_encrypted", Edit::Toggle(on)) => {
                Applied::of(&mut self.link_previews_encrypted, *on)
            }
            ("emoji_encrypted", Edit::Toggle(on)) => Applied::of(&mut self.emoji_encrypted, *on),
            ("strip_photo_details", Edit::Toggle(on)) => {
                Applied::of(&mut self.strip_photo_details, *on)
            }
            _ => Applied::NotMine,
        }
    }
}

fn hidden_emoji(emoji: &HiddenEmoji) -> Row {
    let hidden = emoji.len();
    let label = "Hidden custom emoji and stickers";
    let row = Row::value(HIDDEN_EMOJI, label, hidden.to_string()).hint(
        "Their names show instead. To hide one, open the menu of a message that has it. A pack \
         you hid counts as one, and is only left out of the lists.",
    );
    if hidden == 0 {
        row
    } else {
        row.action(SHOW_EMOJI, "Show all again")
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
        Offer::Unknown => Row::value(BLOCK_INVITES, label, tr!("Not known yet")),
        Offer::Missing => Row::value(BLOCK_INVITES, label, tr!("Not offered by your homeserver")),
        Offer::Now(on) => Row::toggle(BLOCK_INVITES, label, on),
    };
    match (&invites.failure, invites.busy) {
        (Some(failure), _) => row.hint(failure.to_string()),
        (None, true) => row.hint("Asking the server…"),
        (None, false) => row.hint(BLOCKS),
    }
}
