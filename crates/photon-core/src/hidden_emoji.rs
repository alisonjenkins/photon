//! Which custom emoji and stickers show their name instead (spec 021 M21).

use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

use photon_api::formatted::Block;
use photon_api::formatted::Emoticon;
use photon_api::formatted::FormattedBody;
use photon_api::formatted::Table;
use photon_api::formatted::TextRun;
use photon_api::media::MediaKey;
use photon_api::timeline::Attachment;
use photon_api::timeline::TimelineRow;
use photon_client::Decryption;
use photon_client::ItemBody;
use photon_client::TimelineItem;
use serde::Deserialize;
use serde::Serialize;

use crate::settings::Setting;
use crate::settings::SettingsService;
use crate::settings::sections::privacy::PrivacyPrefs;

/// The most that are remembered. The ones hidden longest ago go first.
const MOST: usize = 1000;

/// The pictures the user hid, as the settings keep them: the last one hidden at the end.
#[derive(Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HiddenEmoji {
    pictures: Vec<String>,
    /// The packs not offered: the room of each, and its key there.
    packs: Vec<(String, String)>,
}

// Which pictures someone saw stays out of logs.
impl fmt::Debug for HiddenEmoji {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HiddenEmoji")
            .field("pictures", &self.pictures.len())
            .field("packs", &self.packs.len())
            .finish()
    }
}

impl Setting for HiddenEmoji {
    const KEY: &'static str = "hidden_emoji";
}

impl HiddenEmoji {
    /// Hide `picture` too.
    pub fn add(&mut self, picture: &MediaKey) {
        let picture = picture.as_str();
        self.pictures.retain(|kept| kept != picture);
        self.pictures.push(picture.to_owned());
        let over = self.pictures.len().saturating_sub(MOST);
        self.pictures.drain(..over);
    }

    /// Offer the pack `key` of `room` no more.
    pub fn add_pack(&mut self, room: &str, key: &str) {
        if self.has_pack(room, key) {
            return;
        }
        self.packs.push((room.to_owned(), key.to_owned()));
        let over = self.packs.len().saturating_sub(MOST);
        self.packs.drain(..over);
    }

    /// Whether the pack `key` of `room` is not to be offered.
    pub fn has_pack(&self, room: &str, key: &str) -> bool {
        self.packs.iter().any(|(at, kept)| at == room && kept == key)
    }

    /// Whether `picture` is hidden.
    pub fn has(&self, picture: &MediaKey) -> bool {
        self.pictures.iter().any(|kept| kept == picture.as_str())
    }

    /// How many are hidden, a pack as one.
    pub const fn len(&self) -> usize {
        self.pictures.len().saturating_add(self.packs.len())
    }
}

/// What shows its name, in one list of messages.
#[derive(Clone, PartialEq, Eq)]
pub struct Covers {
    hidden: Arc<HashSet<MediaKey>>,
    /// Custom emoji are pictures in encrypted rooms too.
    in_encrypted: bool,
}

impl Default for Covers {
    fn default() -> Self {
        Self {
            hidden: Arc::default(),
            in_encrypted: true,
        }
    }
}

impl fmt::Debug for Covers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Covers")
            .field("hidden", &self.hidden.len())
            .field("in_encrypted", &self.in_encrypted)
            .finish()
    }
}

impl Covers {
    /// What `settings` say.
    pub fn chosen(settings: &SettingsService) -> Self {
        let hidden: HiddenEmoji = settings.value().unwrap_or_default();
        let prefs: PrivacyPrefs = settings.value().unwrap_or_default();
        Self {
            hidden: Arc::new(
                hidden
                    .pictures
                    .iter()
                    .map(|key| MediaKey::new(&**key))
                    .collect(),
            ),
            in_encrypted: prefs.emoji_encrypted,
        }
    }

    /// Put names in place of pictures in `rows`, which were built from `items`.
    pub fn cover(&self, rows: &mut [TimelineRow], items: &[TimelineItem]) {
        let all = !self.in_encrypted && is_encrypted(items);
        if !all && self.hidden.is_empty() {
            return;
        }
        let hides = |emoji: &Emoticon| all || self.hidden.contains(&emoji.picture);
        for row in rows {
            if let Some(body) = &mut row.formatted
                && has_one(body, &hides)
            {
                body.blocks = named(&body.blocks, &hides);
            }
            // Its body names it.
            if let Some(Attachment::Sticker { key, .. }) = &row.attachment
                && self.hidden.contains(&MediaKey::new(Arc::clone(key)))
            {
                row.attachment = None;
            }
        }
    }
}

/// Whether the room that `items` are from is encrypted, as far as they tell.
fn is_encrypted(items: &[TimelineItem]) -> bool {
    items.iter().any(|item| match &item.body {
        ItemBody::Event(event) => event.decryption != Decryption::Plain,
        _ => false,
    })
}

fn has_one(body: &FormattedBody, hides: &impl Fn(&Emoticon) -> bool) -> bool {
    let mut found = false;
    body.for_each_run(&mut |run| found |= run.emoticon.as_ref().is_some_and(hides));
    found
}

/// `blocks` with the words alone of the emoji that `hides` names.
fn named(blocks: &[Block], hides: &impl Fn(&Emoticon) -> bool) -> Arc<[Block]> {
    let runs = |runs: &[TextRun]| -> Arc<[TextRun]> {
        let named = runs.iter().cloned().map(|run| TextRun {
            emoticon: run.emoticon.filter(|emoji| !hides(emoji)),
            ..run
        });
        named.collect()
    };
    let block = |block: &Block| match block {
        Block::Paragraph(text) => Block::Paragraph(runs(text)),
        Block::Heading { level, text } => Block::Heading {
            level: *level,
            text: runs(text),
        },
        Block::Quote(blocks) => Block::Quote(named(blocks, hides)),
        Block::List { start, items } => Block::List {
            start: *start,
            items: items.iter().map(|item| named(item, hides)).collect(),
        },
        Block::Table(table) => Block::Table(Table {
            rows: table
                .rows
                .iter()
                .map(|row| row.iter().map(|cell| runs(cell)).collect())
                .collect(),
        }),
        Block::Code(_) | Block::Rule => block.clone(),
    };
    blocks.iter().map(block).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ones_hidden_longest_ago_go_first() {
        let mut hidden = HiddenEmoji::default();
        for index in 0..=MOST {
            hidden.add(&MediaKey::new(format!("mxc://example.org/{index}")));
        }
        assert_eq!(hidden.len(), MOST);
        let last = format!("mxc://example.org/{MOST}");
        assert_eq!(
            hidden.pictures.first().map(String::as_str),
            Some("mxc://example.org/1")
        );
        assert_eq!(hidden.pictures.last(), Some(&last));
    }

    #[test]
    fn one_hidden_twice_is_kept_once() {
        let mut hidden = HiddenEmoji::default();
        for id in ["a", "b", "a"] {
            hidden.add(&MediaKey::new(id));
        }
        assert_eq!(hidden.pictures, ["b", "a"]);
    }
}
