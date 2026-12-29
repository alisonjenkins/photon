//! The date and time page: the zone message times are told in, and a 12 or 24 hour clock.

use jiff::tz::TimeZone;
use photon_api::settings::Edit;
use photon_api::settings::PageGroup;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use photon_text::tr;
use serde::{Deserialize, Serialize};

use crate::local_time::{Clock, system_zone};
use crate::settings::{Applied, Setting, SettingsPage};

/// The page's place in the list.
pub const PAGE: PageInfo = PageInfo {
    id: "time",
    title: "Date and time",
    group: PageGroup::App,
    order: 50,
};

const HOURS: &str = "hours";
const NAME: &str = "zone-name";
const ZONE: &str = "zone";

/// A zone's name is no longer than this; more is not a name.
const MAX_NAME: usize = 64;

/// Whose time messages are shown in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ZoneChoice {
    /// The zone this computer is set to, wherever it goes.
    #[default]
    Computer,
    Utc,
    /// The zone in [`TimePrefs::zone_name`].
    Named,
}

const ZONES: [(ZoneChoice, &str); 3] = [
    (ZoneChoice::Computer, "This computer's"),
    (ZoneChoice::Utc, "UTC"),
    (ZoneChoice::Named, "Another"),
];

/// What the date and time page keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimePrefs {
    pub zone: ZoneChoice,
    /// The other zone, such as `Europe/London`; kept while another choice is made.
    pub zone_name: String,
    /// `2:32 pm` rather than `14:32`.
    pub twelve_hour: bool,
}

impl TimePrefs {
    /// How these choices tell the time. A named zone nobody knows is this computer's.
    #[must_use]
    pub fn clock(&self) -> Clock {
        let zone = match self.zone {
            ZoneChoice::Computer => system_zone(),
            ZoneChoice::Utc => TimeZone::UTC,
            ZoneChoice::Named => named(&self.zone_name).unwrap_or_else(system_zone),
        };
        Clock::new(zone, self.twelve_hour)
    }
}

/// The zone called `name`, in any case.
fn named(name: &str) -> Option<TimeZone> {
    TimeZone::get(name).ok()
}

impl Setting for TimePrefs {
    const KEY: &'static str = "time";
}

impl SettingsPage for TimePrefs {
    const PAGE: PageInfo = PAGE;

    fn rows(&self) -> Vec<Row> {
        rows(self)
    }

    fn apply(&mut self, row: &str, edit: &Edit) -> Applied {
        match (row, edit) {
            (ZONE, Edit::Choose(index)) => ZONES
                .get(*index)
                .map_or(Applied::NotMine, |(zone, _)| Applied::of(&mut self.zone, *zone)),
            (NAME, Edit::Text(name)) => {
                let name = name.trim();
                let known = named(name);
                let name = known
                    .as_ref()
                    .and_then(TimeZone::iana_name)
                    .map_or_else(|| name.chars().take(MAX_NAME).collect(), str::to_owned);
                Applied::of(&mut self.zone_name, name)
            }
            (HOURS, Edit::Choose(index @ (0 | 1))) => Applied::of(&mut self.twelve_hour, *index == 1),
            _ => Applied::NotMine,
        }
    }
}

/// The rows for `prefs`.
#[must_use]
pub fn rows(prefs: &TimePrefs) -> Vec<Row> {
    let zone = ZONES
        .iter()
        .position(|(zone, _)| *zone == prefs.zone)
        .unwrap_or_default();
    let mut rows = vec![
        Row::choice(ZONE, "Time zone", ZONES.map(|(_, label)| label), zone)
            .hint("The zone message times and days are shown in."),
    ];
    if prefs.zone == ZoneChoice::Named {
        let name = &prefs.zone_name;
        let hint = if name.is_empty() {
            "Type a zone and press Enter. Until then times are this computer's.".to_owned()
        } else if named(name).is_none() {
            tr!("There is no zone called “{name}”, so times are this computer's.", name = name)
        } else {
            "Type another zone and press Enter to change it.".to_owned()
        };
        rows.push(Row::text(NAME, "Zone", name.as_str(), "Europe/London").hint(hint));
    }
    rows.push(Row::choice(
        HOURS,
        "Clock",
        ["24-hour (14:32)", "12-hour (2:32 pm)"],
        usize::from(prefs.twelve_hour),
    ));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::parse;

    /// 2026-07-01 12:34:56 UTC, in British summer time.
    const SUMMER: u64 = 1_782_909_296_000;

    fn told(prefs: &TimePrefs) -> String {
        prefs.clock().time(SUMMER)
    }

    fn ids(prefs: &TimePrefs) -> Vec<&'static str> {
        rows(prefs).iter().map(|row| row.id).collect()
    }

    #[test]
    fn a_file_with_nothing_in_it_is_this_computers_24_hour_time() {
        let prefs = parse::<TimePrefs>(b"{}").ok();
        assert_eq!(prefs, Some(TimePrefs::default()));
        assert_eq!(
            TimePrefs::default().clock(),
            Clock::new(system_zone(), false)
        );
    }

    #[test]
    fn a_zone_is_named_only_when_another_is_chosen() {
        let mut prefs = TimePrefs::default();
        assert_eq!(ids(&prefs), [ZONE, HOURS]);
        assert_eq!(prefs.apply(ZONE, &Edit::Choose(2)), Applied::Changed);
        assert_eq!(ids(&prefs), [ZONE, NAME, HOURS]);
        let typed = Edit::Text(" europe/london ".to_owned());
        assert_eq!(prefs.apply(NAME, &typed), Applied::Changed);
        assert_eq!(prefs.zone_name, "Europe/London");
        assert_eq!(told(&prefs), "13:34");
        assert_eq!(prefs.apply(ZONE, &Edit::Choose(1)), Applied::Changed);
        assert_eq!(told(&prefs), "12:34");
    }

    #[test]
    fn a_zone_nobody_knows_is_said_and_times_are_this_computers() {
        let mut prefs = TimePrefs {
            zone: ZoneChoice::Named,
            ..TimePrefs::default()
        };
        let typed = Edit::Text("Mars/Olympus_Mons".to_owned());
        assert_eq!(prefs.apply(NAME, &typed), Applied::Changed);
        assert_eq!(prefs.clock(), Clock::new(system_zone(), false));
        let hint = rows(&prefs)
            .into_iter()
            .find(|row| row.id == NAME)
            .and_then(|row| row.hint);
        assert!(hint.is_some_and(|hint| hint.contains("no zone called “Mars/Olympus_Mons”")));
    }

    #[test]
    fn a_12_hour_clock_can_be_chosen() {
        let mut prefs = TimePrefs {
            zone: ZoneChoice::Utc,
            ..TimePrefs::default()
        };
        assert_eq!(prefs.apply(HOURS, &Edit::Choose(1)), Applied::Changed);
        assert_eq!(told(&prefs), "12:34 pm");
        assert_eq!(prefs.apply(HOURS, &Edit::Choose(1)), Applied::Unchanged);
    }

    #[test]
    fn an_edit_for_no_row_of_the_page_is_not_taken() {
        let mut prefs = TimePrefs::default();
        for (row, edit) in [
            (ZONE, Edit::Choose(3)),
            (HOURS, Edit::Choose(2)),
            (HOURS, Edit::Toggle(true)),
            ("other", Edit::Choose(0)),
        ] {
            assert_eq!(prefs.apply(row, &edit), Applied::NotMine, "{row}");
        }
    }
}
