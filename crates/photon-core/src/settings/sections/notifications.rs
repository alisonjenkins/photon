//! The notifications page: whether new messages show desktop notifications.

use photon_api::settings::{Edit, PageInfo, Row};
use serde::{Deserialize, Serialize};

use crate::settings::{Applied, Setting, SettingsPage};

/// The page's place in the list.
pub const PAGE: PageInfo = PageInfo {
    id: "notifications",
    title: "Notifications",
    order: 40,
};

/// What the notifications page keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationPrefs {
    /// Show a desktop notification for new messages in rooms the user is not reading.
    pub desktop: bool,
}

impl Default for NotificationPrefs {
    fn default() -> Self {
        Self { desktop: true }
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
            _ => Applied::NotMine,
        }
    }
}

/// The rows for `prefs`.
#[must_use]
pub fn rows(prefs: NotificationPrefs) -> Vec<Row> {
    vec![
        Row::toggle("desktop", "Desktop notifications", prefs.desktop).hint(
            "New messages, mentions and invites in rooms you are not reading. Your homeserver's \
             push rules decide which messages count.",
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::parse;

    #[test]
    fn a_file_in_the_current_format_reads_unchanged() {
        let on = parse::<NotificationPrefs>(b"{\n  \"desktop\": true\n}");
        let off = parse::<NotificationPrefs>(b"{\n  \"desktop\": false\n}");
        assert_eq!(on.ok(), Some(NotificationPrefs { desktop: true }));
        assert_eq!(off.ok(), Some(NotificationPrefs { desktop: false }));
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
