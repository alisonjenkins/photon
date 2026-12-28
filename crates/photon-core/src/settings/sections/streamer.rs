//! The streamer mode page: when it is on, and what it does (backlog B118).

use photon_api::settings::Edit;
use photon_api::settings::PageGroup;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use serde::{Deserialize, Serialize};

use crate::settings::sections::notifications::OwnCall;
use crate::settings::{Applied, Setting, SettingsPage};

/// The page's place in the list: after the notifications.
pub const PAGE: PageInfo = PageInfo {
    id: "streamer",
    title: "Streamer mode",
    group: PageGroup::Calls,
    order: 42,
};

const DETAILS: &str = "details";
const SILENCE: &str = "silence";
const WHEN: &str = "when";

/// When streamer mode is on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum When {
    #[default]
    Off,
    /// While this device shares its screen in a call.
    Sharing,
    On,
}

const WHENS: [(When, &str); 3] = [
    (When::Off, "Off"),
    (When::Sharing, "While sharing my screen"),
    (When::On, "On"),
];

/// What the streamer mode page keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StreamerPrefs {
    pub when: When,
    /// It hides personal details.
    pub details: bool,
    /// It holds back pop-ups and the sounds that call for attention.
    pub silence: bool,
}

impl Default for StreamerPrefs {
    fn default() -> Self {
        Self {
            when: When::Off,
            details: true,
            silence: true,
        }
    }
}

impl StreamerPrefs {
    /// Whether streamer mode is on while this device does `call`.
    const fn is_on(self, call: OwnCall) -> bool {
        match self.when {
            When::Off => false,
            When::Sharing => matches!(call, OwnCall::Sharing),
            When::On => true,
        }
    }

    /// Whether personal details are hidden while this device does `call`.
    #[must_use]
    pub const fn hides(self, call: OwnCall) -> bool {
        self.details && self.is_on(call)
    }

    /// Whether pop-ups and calling sounds are held back while this device does `call`.
    #[must_use]
    pub const fn silences(self, call: OwnCall) -> bool {
        self.silence && self.is_on(call)
    }
}

impl Setting for StreamerPrefs {
    const KEY: &'static str = "streamer";
}

impl SettingsPage for StreamerPrefs {
    const PAGE: PageInfo = PAGE;

    fn rows(&self) -> Vec<Row> {
        let when = WHENS
            .iter()
            .position(|(when, _)| *when == self.when)
            .unwrap_or_default();
        vec![
            Row::choice(WHEN, "Streamer mode", WHENS.map(|(_, label)| label), when).hint(
                "For when others see your screen. If you stream with another program, such as \
                 OBS, pick On.",
            ),
            Row::toggle(DETAILS, "Hide my personal details", self.details).hint(
                "Your Matrix address, the IP addresses in your list of sessions, and a new \
                 recovery key. Your rooms and messages still show.",
            ),
            Row::toggle(SILENCE, "Hold back pop-ups and sounds", self.silence).hint(
                "No notifications, mention sounds or ringing. What you missed still counts as \
                 unread.",
            ),
        ]
    }

    fn apply(&mut self, row: &str, edit: &Edit) -> Applied {
        match (row, edit) {
            (WHEN, Edit::Choose(index)) => {
                WHENS.get(*index).map_or(Applied::NotMine, |(when, _)| {
                    Applied::of(&mut self.when, *when)
                })
            }
            (DETAILS, Edit::Toggle(on)) => Applied::of(&mut self.details, *on),
            (SILENCE, Edit::Toggle(on)) => Applied::of(&mut self.silence, *on),
            _ => Applied::NotMine,
        }
    }
}
