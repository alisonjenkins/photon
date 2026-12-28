//! The appearance page.
//!
//! It chooses the colours of the window, how large text is, how close messages are, whether
//! names are coloured, what Enter does, the skin tone emoji start with, and which changes in a
//! room show between messages.

use emojis::SkinTone;
use photon_api::accent::Accent;
use photon_api::emoji::QUICK_REACTIONS;
use photon_api::looks::LookChoice;
use photon_api::settings::Appearance;
use photon_api::settings::Edit;
use photon_api::settings::PageGroup;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use serde::{Deserialize, Serialize};

use crate::own_reactions::OwnReactions;
use crate::present::HiddenNotices;
use crate::settings::{Applied, Setting, SettingsPage, SettingsService};

/// The page's place in the list.
pub const PAGE: PageInfo = PageInfo {
    id: "appearance",
    title: "Appearance",
    group: PageGroup::App,
    order: 20,
};

const ACCENT: &str = "accent";
const COMPACT: &str = "compact";
const DELETED: &str = "deleted";
const ENTER_SENDS: &str = "enter-sends";
const MOVING_EMOJI: &str = "moving-emoji";
const JOINS: &str = "joins";
const LOOK: &str = "look";
const OWN_MESSAGES: &str = "own-messages";
const OWN_REACTIONS: &str = "own-reactions";
const MESSAGE_SIZE: &str = "message-size";
const NAME_COLOURS: &str = "name-colours";
const REPLIES: &str = "thread-replies";
const PROFILES: &str = "profile-changes";
const SKIN_TONE: &str = "skin-tone";
const TEXT_SIZE: &str = "text-size";
const UNKNOWN: &str = "unknown";

/// The sizes offered, in percent, with their names.
const SIZES: [(u16, &str); 6] = [
    (80, "80%"),
    (90, "90%"),
    (100, "100%"),
    (110, "110%"),
    (125, "125%"),
    (150, "150%"),
];

/// The skin tones offered, with their names.
const TONES: [(SkinTone, &str); 6] = [
    (SkinTone::Default, "👋 Yellow"),
    (SkinTone::Light, "👋🏻 Light"),
    (SkinTone::MediumLight, "👋🏼 Medium light"),
    (SkinTone::Medium, "👋🏽 Medium"),
    (SkinTone::MediumDark, "👋🏾 Medium dark"),
    (SkinTone::Dark, "👋🏿 Dark"),
];

/// What the appearance page keeps.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, each with its own row"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearancePrefs {
    /// The colours of the window.
    #[serde(with = "look_id")]
    pub look: LookChoice,
    /// The colour of buttons, selections and highlights.
    #[serde(with = "accent_id")]
    pub accent: Accent,
    /// Messages take as little room as they can.
    pub compact: bool,
    /// Show that a message was deleted.
    pub show_deleted: bool,
    /// Each person's name has their own colour.
    pub name_colours: bool,
    /// The account's own messages stand out from the others.
    pub own_messages: bool,
    /// The reactions that a message always offers first.
    pub own_reactions: OwnReactions,
    /// Enter sends the message being written, rather than adding a line to it.
    pub enter_sends: bool,
    /// Custom emoji and stickers that move do so.
    pub moving_emoji: bool,
    /// Show people joining and leaving a room.
    pub show_joins: bool,
    /// Show the replies in threads among a room's other messages too.
    pub show_replies: bool,
    /// Show people changing their name or picture.
    pub show_profile_changes: bool,
    /// The place in [`TONES`] of the skin tone emoji start with.
    pub skin_tone: usize,
    /// Say where a message is that Photon can't show.
    pub show_unknown: bool,
    /// In percent of the usual.
    pub text_size: u16,
    /// The words of messages, in percent of the size the rest has.
    pub message_size: u16,
}

impl Default for AppearancePrefs {
    fn default() -> Self {
        Self {
            look: LookChoice::default(),
            accent: Accent::default(),
            compact: Appearance::default().compact,
            show_deleted: true,
            name_colours: Appearance::default().name_colours,
            own_messages: Appearance::default().own_messages,
            own_reactions: OwnReactions::default(),
            enter_sends: Appearance::default().enter_sends,
            moving_emoji: Appearance::default().moving_emoji,
            show_joins: true,
            show_replies: false,
            show_profile_changes: true,
            skin_tone: 0,
            show_unknown: true,
            text_size: Appearance::default().text_size,
            message_size: Appearance::default().message_size,
        }
    }
}

/// Which of [`SIZES`] `percent` is: the nearest, for a file that names another.
fn size_of(percent: u16) -> usize {
    SIZES
        .iter()
        .enumerate()
        .min_by_key(|(_, (size, _))| size.abs_diff(percent))
        .map_or(0, |(index, _)| index)
}

/// The size offered that is nearest to `percent`.
fn nearest(percent: u16) -> u16 {
    SIZES
        .get(size_of(percent))
        .map_or(percent, |(size, _)| *size)
}

impl AppearancePrefs {
    /// Which of [`TONES`] is used: the first, for a file that names none of them.
    const fn tone(self) -> usize {
        if self.skin_tone < TONES.len() {
            self.skin_tone
        } else {
            0
        }
    }
}

/// How `settings` say the window looks.
pub fn chosen(settings: &SettingsService) -> Appearance {
    let prefs = settings.value::<AppearancePrefs>().unwrap_or_default();
    Appearance {
        look: prefs.look,
        accent: prefs.accent,
        text_size: nearest(prefs.text_size),
        message_size: nearest(prefs.message_size),
        compact: prefs.compact,
        name_colours: prefs.name_colours,
        own_messages: prefs.own_messages,
        enter_sends: prefs.enter_sends,
        moving_emoji: prefs.moving_emoji,
    }
}

/// The skin tone that `settings` give emoji which come in several.
pub fn skin_tone(settings: &SettingsService) -> SkinTone {
    let prefs = settings.value::<AppearancePrefs>().unwrap_or_default();
    TONES
        .get(prefs.tone())
        .map_or(SkinTone::Default, |(tone, _)| *tone)
}

/// The reactions that `settings` offer before any others.
pub fn own_reactions(settings: &SettingsService) -> OwnReactions {
    let prefs = settings.value::<AppearancePrefs>().unwrap_or_default();
    prefs.own_reactions
}

/// The changes in a room that `settings` leave out.
pub fn hidden(settings: &SettingsService) -> HiddenNotices {
    let prefs = settings.value::<AppearancePrefs>().unwrap_or_default();
    HiddenNotices {
        deleted: !prefs.show_deleted,
        joins: !prefs.show_joins,
        profiles: !prefs.show_profile_changes,
        unknown: !prefs.show_unknown,
    }
}

/// Whether `settings` show the replies in threads among a room's messages.
pub fn shows_replies(settings: &SettingsService) -> bool {
    let prefs = settings.value::<AppearancePrefs>().unwrap_or_default();
    prefs.show_replies
}

impl Setting for AppearancePrefs {
    const KEY: &'static str = "appearance";
}

impl SettingsPage for AppearancePrefs {
    const PAGE: PageInfo = PAGE;

    fn rows(&self) -> Vec<Row> {
        vec![
            Row::choice(
                TEXT_SIZE,
                "Text size",
                SIZES.map(|(_, label)| label),
                size_of(self.text_size),
            )
            .hint("Buttons, pictures and spacing grow with the text."),
            Row::choice(
                MESSAGE_SIZE,
                "Size of messages",
                SIZES.map(|(_, label)| label),
                size_of(self.message_size),
            )
            .hint("Only the words people write, on top of the text size."),
            Row::choice(
                LOOK,
                "Look",
                LookChoice::ALL.map(LookChoice::label),
                LookChoice::ALL
                    .iter()
                    .position(|look| *look == self.look)
                    .unwrap_or(0),
            )
            .hint(
                "The colours of the window. High contrast is white on black, with clear edges. Black \
                 is the dark look with nothing lit behind it, which saves power on an OLED screen.",
            ),
            Row::choice(
                ACCENT,
                "Accent colour",
                Accent::ALL.map(Accent::label),
                Accent::ALL
                    .iter()
                    .position(|accent| *accent == self.accent)
                    .unwrap_or(0),
            )
            .hint("The colour of buttons, selections and highlights."),
            Row::toggle(COMPACT, "Compact messages", self.compact)
                .hint("Fits more on the screen: no profile pictures, and names beside the words."),
            Row::toggle(NAME_COLOURS, "Colour people's names", self.name_colours)
                .hint("Off, every name is the colour of the words."),
            Row::toggle(OWN_MESSAGES, "Make my own messages stand out", self.own_messages)
                .hint("Puts a tint behind them, in the accent colour."),
            Row::toggle(ENTER_SENDS, "Enter sends the message", self.enter_sends)
                .hint("When off, Enter adds a line, as it always does in a code block. Ctrl+Enter sends."),
            Row::toggle(JOINS, "Show joins and leaves", self.show_joins)
                .hint("Invites, removals and bans show either way."),
            Row::toggle(
                PROFILES,
                "Show name and picture changes",
                self.show_profile_changes,
            ),
            Row::toggle(REPLIES, "Show replies in threads among the messages", self.show_replies)
                .hint("Each leads to its thread. An open room shows them once you open it again."),
            Row::toggle(MOVING_EMOJI, "Play moving emoji and stickers", self.moving_emoji)
                .hint("Only while you use the window, to save power. When off, they move only while you point at them."),
            Row::choice(
                SKIN_TONE,
                "Emoji skin tone",
                TONES.map(|(_, label)| label),
                self.tone(),
            )
            .hint("For emoji you pick from the list or type by name."),
            Row::text(
                OWN_REACTIONS,
                "My quick reactions",
                self.own_reactions.text(),
                QUICK_REACTIONS.join(" "),
            )
            .hint("Up to six emoji that a message always offers first, typed or as names such as :rocket:. The other places go to the ones used last."),
            Row::toggle(DELETED, "Show deleted messages", self.show_deleted)
                .hint("As a line in their place. One with replies in a thread shows either way."),
            Row::toggle(UNKNOWN, "Show what Photon does not know", self.show_unknown)
                .hint("As a line where another app sent something Photon can't show yet."),
        ]
    }

    fn apply(&mut self, row: &str, edit: &Edit) -> Applied {
        match (row, edit) {
            (TEXT_SIZE, Edit::Choose(index)) => SIZES
                .get(*index)
                .map_or(Applied::NotMine, |(size, _)| {
                    Applied::of(&mut self.text_size, *size)
                }),
            (MESSAGE_SIZE, Edit::Choose(index)) => SIZES
                .get(*index)
                .map_or(Applied::NotMine, |(size, _)| {
                    Applied::of(&mut self.message_size, *size)
                }),
            (LOOK, Edit::Choose(index)) => LookChoice::ALL
                .get(*index)
                .map_or(Applied::NotMine, |look| Applied::of(&mut self.look, *look)),
            (ACCENT, Edit::Choose(index)) => Accent::ALL
                .get(*index)
                .map_or(Applied::NotMine, |accent| {
                    Applied::of(&mut self.accent, *accent)
                }),
            (COMPACT, Edit::Toggle(compact)) => Applied::of(&mut self.compact, *compact),
            (NAME_COLOURS, Edit::Toggle(on)) => Applied::of(&mut self.name_colours, *on),
            (OWN_MESSAGES, Edit::Toggle(on)) => Applied::of(&mut self.own_messages, *on),
            (ENTER_SENDS, Edit::Toggle(sends)) => Applied::of(&mut self.enter_sends, *sends),
            (MOVING_EMOJI, Edit::Toggle(moving)) => Applied::of(&mut self.moving_emoji, *moving),
            (JOINS, Edit::Toggle(show)) => Applied::of(&mut self.show_joins, *show),
            (REPLIES, Edit::Toggle(show)) => Applied::of(&mut self.show_replies, *show),
            (PROFILES, Edit::Toggle(show)) => Applied::of(&mut self.show_profile_changes, *show),
            (SKIN_TONE, Edit::Choose(index)) if *index < TONES.len() => {
                Applied::of(&mut self.skin_tone, *index)
            }
            (OWN_REACTIONS, Edit::Text(typed)) => {
                Applied::of(&mut self.own_reactions, OwnReactions::typed(typed))
            }
            (DELETED, Edit::Toggle(show)) => Applied::of(&mut self.show_deleted, *show),
            (UNKNOWN, Edit::Toggle(show)) => Applied::of(&mut self.show_unknown, *show),
            _ => Applied::NotMine,
        }
    }
}

/// An accent is kept by its id. One this version does not know is Photon's own colour, so
/// that the page's other choices still count.
mod accent_id {
    use photon_api::accent::Accent;
    use serde::{Deserialize, Deserializer, Serializer};

    #[allow(clippy::trivially_copy_pass_by_ref, reason = "serde passes a reference")]
    pub(super) fn serialize<S: Serializer>(accent: &Accent, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(accent.id())
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Accent, D::Error> {
        let id = String::deserialize(from)?;
        Ok(Accent::of_id(&id).unwrap_or_default())
    }
}

/// A look is kept by its id. One this version does not know is the usual one,
/// so that the page's other choices still count.
mod look_id {
    use photon_api::looks::LookChoice;
    use serde::{Deserialize, Deserializer, Serializer};

    #[allow(clippy::trivially_copy_pass_by_ref, reason = "serde passes a reference")]
    pub(super) fn serialize<S: Serializer>(look: &LookChoice, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(look.id())
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<LookChoice, D::Error> {
        let id = String::deserialize(from)?;
        Ok(LookChoice::of_id(&id).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photon_api::settings::Control;

    fn selected(text_size: u16) -> Option<usize> {
        let prefs = AppearancePrefs {
            text_size,
            ..AppearancePrefs::default()
        };
        prefs.rows().into_iter().find_map(|row| match row.control {
            Control::Choice { selected, .. } => Some(selected),
            _ => None,
        })
    }

    #[test]
    fn the_size_kept_is_lit_and_another_lights_the_nearest() {
        assert_eq!(selected(100), Some(2));
        assert_eq!(selected(150), Some(5));
        assert_eq!(selected(0), Some(0));
        assert_eq!(selected(140), Some(5));
        assert_eq!(selected(u16::MAX), Some(5));
    }

    #[test]
    fn a_tone_kept_that_is_not_offered_is_the_first() {
        let prefs = AppearancePrefs {
            skin_tone: TONES.len(),
            ..AppearancePrefs::default()
        };
        assert_eq!(prefs.tone(), 0);
    }

    #[test]
    fn each_tone_is_named_beside_an_emoji_that_has_it() {
        for (tone, label) in TONES {
            let shown = label.split(' ').next().and_then(emojis::get);
            assert_eq!(shown.and_then(emojis::Emoji::skin_tone), Some(tone), "{label}");
        }
    }

    #[test]
    fn only_a_size_offered_is_taken() {
        let mut prefs = AppearancePrefs::default();
        assert_eq!(prefs.apply(TEXT_SIZE, &Edit::Choose(4)), Applied::Changed);
        assert_eq!(prefs.text_size, 125);
        assert_eq!(prefs.apply(TEXT_SIZE, &Edit::Choose(4)), Applied::Unchanged);
        assert_eq!(prefs.apply(TEXT_SIZE, &Edit::Choose(6)), Applied::NotMine);
        assert_eq!(prefs.apply(SKIN_TONE, &Edit::Choose(5)), Applied::Changed);
        assert_eq!(prefs.apply(SKIN_TONE, &Edit::Choose(6)), Applied::NotMine);
        assert_eq!(prefs.skin_tone, 5);
        assert_eq!(prefs.apply("other", &Edit::Choose(0)), Applied::NotMine);
        assert_eq!(prefs.text_size, 125);
    }
}
