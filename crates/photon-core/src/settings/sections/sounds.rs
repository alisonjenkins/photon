//! The sounds page: which sound effects play, and how loud.

use photon_api::settings::{Edit, PageInfo, Row};
use photon_api::sounds::SoundId;
use serde::{Deserialize, Serialize};

use crate::settings::{Applied, Setting, SettingsPage};

/// The page's place in the list: after notifications.
pub const PAGE: PageInfo = PageInfo {
    id: "sounds",
    title: "Sounds",
    order: 45,
};

/// The row and action of the page's "Play" button, which plays a sample sound.
pub const TEST_ROW: &str = "enabled";
/// See [`TEST_ROW`].
pub const TEST_ACTION: &str = "test";
/// The row that says whether the desktop's Do Not Disturb silences Photon too.
pub const FOLLOW_DESKTOP: &str = "follow-desktop";
/// The sound the "Play" button plays.
pub const TEST_SOUND: SoundId = SoundId::Mention;

/// What the sounds page keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each one is a switch of its own on the page"
)]
pub struct SoundPrefs {
    /// Every sound at once.
    pub enabled: bool,
    /// Someone joining or leaving the call.
    pub calls: bool,
    /// The call losing its connection, and a screen share ending.
    pub interruptions: bool,
    /// Muting and unmuting your microphone in a call.
    pub microphone: bool,
    /// The desktop's Do Not Disturb silences mentions and incoming calls.
    pub follow_desktop: bool,
    /// Someone mentioning you.
    pub mentions: bool,
    /// Someone calling you.
    pub ringtone: bool,
    /// Loudness, 0 to 100 percent of the sound as made.
    pub volume: u8,
}

impl Default for SoundPrefs {
    fn default() -> Self {
        Self {
            enabled: true,
            calls: true,
            interruptions: true,
            microphone: true,
            follow_desktop: true,
            mentions: true,
            ringtone: true,
            volume: 60,
        }
    }
}

impl SoundPrefs {
    /// The volume as a factor, 0.0 to 1.0.
    #[must_use]
    pub fn gain(self) -> f32 {
        f32::from(self.volume.min(100)) / 100.0
    }

    /// Whether the user wants to hear `sound`.
    #[must_use]
    pub const fn wants(self, sound: SoundId) -> bool {
        self.enabled
            && match sound {
                SoundId::CallJoin | SoundId::CallLeave | SoundId::Ringback => self.calls,
                SoundId::CallDropped | SoundId::ShareEnded => self.interruptions,
                SoundId::Mute | SoundId::Unmute => self.microphone,
                SoundId::Mention => self.mentions,
                SoundId::Ring => self.ringtone,
                SoundId::Board(_) => true,
            }
    }
}

impl Setting for SoundPrefs {
    const KEY: &'static str = "sounds";
}

impl SettingsPage for SoundPrefs {
    const PAGE: PageInfo = PAGE;

    fn rows(&self) -> Vec<Row> {
        rows(*self)
    }

    fn apply(&mut self, row: &str, edit: &Edit) -> Applied {
        match (row, edit) {
            ("enabled", Edit::Toggle(on)) => Applied::of(&mut self.enabled, *on),
            ("calls", Edit::Toggle(on)) => Applied::of(&mut self.calls, *on),
            ("interruptions", Edit::Toggle(on)) => Applied::of(&mut self.interruptions, *on),
            ("microphone", Edit::Toggle(on)) => Applied::of(&mut self.microphone, *on),
            (FOLLOW_DESKTOP, Edit::Toggle(on)) => Applied::of(&mut self.follow_desktop, *on),
            ("mentions", Edit::Toggle(on)) => Applied::of(&mut self.mentions, *on),
            ("ringtone", Edit::Toggle(on)) => Applied::of(&mut self.ringtone, *on),
            ("volume", Edit::Number(value)) => {
                let volume = u8::try_from((*value).clamp(0, 100)).unwrap_or(100);
                Applied::of(&mut self.volume, volume)
            }
            _ => Applied::NotMine,
        }
    }
}

/// The rows for `prefs`.
#[must_use]
pub fn rows(prefs: SoundPrefs) -> Vec<Row> {
    let mut rows = vec![
        Row::toggle("enabled", "Sound effects", prefs.enabled)
            .hint("Turns every sound below on or off.")
            .action(TEST_ACTION, "Play"),
        Row::toggle("ringtone", "Incoming calls", prefs.ringtone)
            .hint("Rings when someone calls you in a direct chat."),
        Row::toggle("calls", "People joining and leaving calls", prefs.calls)
            .hint("Also when you join or leave a call yourself."),
        Row::toggle("interruptions", "Dropped calls and ended shares", prefs.interruptions)
            .hint("When a call loses its connection, or a screen share in it ends."),
        Row::toggle("microphone", "Muting and unmuting", prefs.microphone)
            .hint("Tells you which it was when you press the key without looking."),
        Row::toggle("mentions", "Mentions", prefs.mentions)
            .hint("When someone mentions you in a room you are not reading."),
    ];
    // Only there can Photon ask the desktop.
    if cfg!(target_os = "linux") {
        rows.push(
            Row::toggle(
                FOLLOW_DESKTOP,
                "Quiet in Do Not Disturb",
                prefs.follow_desktop,
            )
            .hint("Mentions and incoming calls make no sound while your desktop's Do Not Disturb is on."),
        );
    }
    rows.push(Row::number(
        "volume",
        "Volume (%)",
        i64::from(prefs.volume),
        0..=100,
    ));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::parse;

    #[test]
    fn every_sound_is_on_at_a_moderate_volume_by_default() {
        let prefs = SoundPrefs::default();
        assert!(SoundId::ALL.iter().all(|sound| prefs.wants(*sound)));
        assert!((prefs.gain() - 0.6).abs() < 1e-6);
    }

    #[test]
    fn the_key_names_the_same_file_as_before() {
        assert_eq!(SoundPrefs::KEY, "sounds");
    }

    #[test]
    fn a_saved_file_missing_fields_keeps_their_defaults() {
        assert_eq!(
            parse::<SoundPrefs>(br#"{"mentions":false}"#).ok(),
            Some(SoundPrefs {
                mentions: false,
                ..SoundPrefs::default()
            })
        );
    }

    #[test]
    fn volume_past_full_is_full() {
        let prefs = SoundPrefs {
            volume: 250,
            ..SoundPrefs::default()
        };
        assert!((prefs.gain() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn each_switch_covers_its_own_sounds_and_the_master_covers_all() {
        let no_calls = SoundPrefs {
            calls: false,
            ..SoundPrefs::default()
        };
        assert!(!no_calls.wants(SoundId::CallJoin) && !no_calls.wants(SoundId::CallLeave));
        assert!(no_calls.wants(SoundId::Mention) && no_calls.wants(SoundId::Ring));
        let no_ringtone = SoundPrefs {
            ringtone: false,
            ..SoundPrefs::default()
        };
        assert!(!no_ringtone.wants(SoundId::Ring) && no_ringtone.wants(SoundId::CallJoin));
        let no_microphone = SoundPrefs {
            microphone: false,
            ..SoundPrefs::default()
        };
        assert!(!no_microphone.wants(SoundId::Mute) && !no_microphone.wants(SoundId::Unmute));
        assert!(no_microphone.wants(SoundId::CallDropped));
        let no_interruptions = SoundPrefs {
            interruptions: false,
            ..SoundPrefs::default()
        };
        assert!(!no_interruptions.wants(SoundId::CallDropped));
        assert!(!no_interruptions.wants(SoundId::ShareEnded));
        assert!(no_interruptions.wants(SoundId::Mute));
        let none = SoundPrefs {
            enabled: false,
            ..SoundPrefs::default()
        };
        assert!(SoundId::ALL.iter().all(|sound| !none.wants(*sound)));
    }

    #[test]
    fn edits_change_the_prefs_and_the_volume_is_clamped() {
        let mut prefs = SoundPrefs::default();
        assert_eq!(prefs.apply("calls", &Edit::Toggle(false)), Applied::Changed);
        assert_eq!(
            prefs.apply("ringtone", &Edit::Toggle(false)),
            Applied::Changed
        );
        assert!(!prefs.ringtone);
        assert_eq!(prefs.apply("volume", &Edit::Number(300)), Applied::Changed);
        assert_eq!(prefs.volume, 100);
        assert_eq!(prefs.apply("volume", &Edit::Number(-5)), Applied::Changed);
        assert_eq!(prefs.volume, 0);
        assert_eq!(
            prefs.apply(TEST_ROW, &Edit::Action(TEST_ACTION)),
            Applied::NotMine
        );
    }
}
