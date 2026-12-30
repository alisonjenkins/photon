//! The notifications page: whether new messages show desktop notifications, and when they
//! are held back.

use photon_api::settings::Edit;
use photon_api::settings::PageGroup;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use serde::{Deserialize, Serialize};

use crate::quiet_hours::QuietHours;
use crate::settings::{Applied, Setting, SettingsPage};

/// The page's place in the list.
pub const PAGE: PageInfo = PageInfo {
    id: "notifications",
    title: "Notifications",
    group: PageGroup::App,
    order: 40,
};

const MESSAGE_TEXT: &str = "message-text";
const OTHER_ACCOUNTS: &str = "other-accounts";
const REACTIONS: &str = "reactions";
const SILENCE: &str = "silence";

/// When pop-ups are held back by a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Silence {
    Never,
    /// While this device shares its screen, where everyone watching would read them.
    #[default]
    Sharing,
    /// All through a call.
    Calls,
}

impl Silence {
    const ALL: [(Self, &str); 3] = [
        (Self::Never, "Never"),
        (Self::Sharing, "While sharing my screen"),
        (Self::Calls, "In any call"),
    ];

    /// Whether a pop-up is held back while the call stands as `call` says.
    #[must_use]
    pub const fn holds(self, call: OwnCall) -> bool {
        match self {
            Self::Never => false,
            Self::Sharing => matches!(call, OwnCall::Sharing),
            Self::Calls => matches!(call, OwnCall::Sharing | OwnCall::Joined),
        }
    }
}

/// What this device does in a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OwnCall {
    #[default]
    None,
    Joined,
    /// In a call, and sending a screen or window to it.
    Sharing,
}

/// What the notifications page keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools, reason = "each is a switch on the page")]
pub struct NotificationPrefs {
    /// Show a desktop notification for new messages in rooms the user is not reading.
    pub desktop: bool,
    /// Say in it who wrote, and what.
    pub message_text: bool,
    /// Keep the accounts that are not in use syncing, and show one for their messages too.
    pub other_accounts: bool,
    /// The time of day when they are held back, with the sounds that ask for attention.
    pub quiet_hours: QuietHours,
    /// Show one, too, when someone reacts to a message of the user's.
    pub reactions: bool,
    /// When a call holds them back.
    pub silence: Silence,
}

impl Default for NotificationPrefs {
    fn default() -> Self {
        Self {
            desktop: true,
            message_text: true,
            other_accounts: true,
            quiet_hours: QuietHours::default(),
            reactions: false,
            silence: Silence::default(),
        }
    }
}

impl Setting for NotificationPrefs {
    const KEY: &'static str = "notifications";
}

impl SettingsPage for NotificationPrefs {
    const PAGE: PageInfo = PAGE;

    fn rows(&self) -> Vec<Row> {
        rows(*self)
    }

    fn apply(&mut self, row: &str, edit: &Edit) -> Applied {
        match (row, edit) {
            ("desktop", Edit::Toggle(on)) => Applied::of(&mut self.desktop, *on),
            (MESSAGE_TEXT, Edit::Toggle(on)) => Applied::of(&mut self.message_text, *on),
            (OTHER_ACCOUNTS, Edit::Toggle(on)) => Applied::of(&mut self.other_accounts, *on),
            (REACTIONS, Edit::Toggle(on)) => Applied::of(&mut self.reactions, *on),
            (SILENCE, Edit::Choose(index)) => Silence::ALL
                .get(*index)
                .map_or(Applied::NotMine, |(silence, _)| {
                    Applied::of(&mut self.silence, *silence)
                }),
            _ => self.quiet_hours.apply(row, edit),
        }
    }
}

/// The rows for `prefs`.
#[must_use]
pub fn rows(prefs: NotificationPrefs) -> Vec<Row> {
    let mut rows = vec![
        Row::toggle("desktop", "Desktop notifications", prefs.desktop).hint(
            "New messages, mentions and invites in rooms you are not reading. Your homeserver's \
             push rules decide which messages count.",
        ),
        Row::toggle(MESSAGE_TEXT, "Show who wrote and what they wrote", prefs.message_text).hint(
            "Others who can see your screen can read it. Off, a notification only says which \
             room has something new. While Photon is locked, nothing of a message shows.",
        ),
        Row::toggle(
            OTHER_ACCOUNTS,
            "Messages and calls to my other accounts",
            prefs.other_accounts,
        )
        .hint(
            "For accounts signed in on this computer that you are not using now. Off, they do \
             not connect until you switch to them.",
        ),
        Row::toggle(REACTIONS, "Reactions to my messages", prefs.reactions)
            .hint("Not in rooms you have muted. Your other devices do not follow this."),
        Row::choice(
            SILENCE,
            "Hold notifications back",
            Silence::ALL.map(|(_, label)| label),
            Silence::ALL
                .iter()
                .position(|(silence, _)| *silence == prefs.silence)
                .unwrap_or_default(),
        )
        .hint("They still count as unread in the room list. Sounds follow their own settings."),
    ];
    rows.extend(prefs.quiet_hours.rows());
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::parse;

    #[test]
    fn a_file_in_the_current_format_reads_unchanged() {
        let on = parse::<NotificationPrefs>(b"{\n  \"desktop\": true\n}");
        let off = parse::<NotificationPrefs>(b"{\n  \"desktop\": false\n}");
        assert_eq!(on.ok(), Some(NotificationPrefs::default()));
        assert_eq!(off.ok(), Some(NotificationPrefs {
                desktop: false,
                ..NotificationPrefs::default()
            }));
        assert_eq!(
            parse::<NotificationPrefs>(b"{}").ok(),
            Some(NotificationPrefs::default())
        );
    }

    #[test]
    fn the_key_names_the_same_file_as_before() {
        assert_eq!(NotificationPrefs::KEY, "notifications");
    }

    #[test]
    fn each_choice_holds_back_what_it_says() {
        let held = |silence: Silence| {
            [OwnCall::None, OwnCall::Joined, OwnCall::Sharing].map(|call| silence.holds(call))
        };
        assert_eq!(held(Silence::Never), [false, false, false]);
        assert_eq!(held(Silence::Sharing), [false, false, true]);
        assert_eq!(held(Silence::Calls), [false, true, true]);
    }

    #[test]
    fn only_a_silence_offered_is_taken() {
        let mut prefs = NotificationPrefs::default();
        assert_eq!(prefs.apply(SILENCE, &Edit::Choose(1)), Applied::Unchanged);
        assert_eq!(prefs.apply(SILENCE, &Edit::Choose(2)), Applied::Changed);
        assert_eq!(prefs.silence, Silence::Calls);
        assert_eq!(prefs.apply(SILENCE, &Edit::Choose(3)), Applied::NotMine);
        assert!(prefs.desktop);
    }

    #[test]
    fn only_the_desktop_toggle_is_taken() {
        let mut prefs = NotificationPrefs::default();
        assert_eq!(
            prefs.apply("desktop", &Edit::Toggle(false)),
            Applied::Changed
        );
        assert_eq!(
            prefs.apply("desktop", &Edit::Toggle(false)),
            Applied::Unchanged
        );
        assert_eq!(prefs.apply("desktop", &Edit::Number(1)), Applied::NotMine);
        assert_eq!(prefs.apply("other", &Edit::Toggle(true)), Applied::NotMine);
    }
}
