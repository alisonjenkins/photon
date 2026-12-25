//! Quiet hours: a time of day, such as from 22:00 to 07:00, when nothing pops up or rings.

use photon_api::settings::{Edit, Row};
use photon_text::tr;
use serde::{Deserialize, Serialize};

use crate::settings::Applied;

const FROM: &str = "quiet-from";
const ON: &str = "quiet-hours";
const UNTIL: &str = "quiet-until";

const HOUR: u16 = 60;
const DAY: u16 = 24 * HOUR;

/// When the user wants quiet every day. Times are minutes after midnight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuietHours {
    pub on: bool,
    pub from: u16,
    /// The first minute that is not quiet. Earlier than `from`, it is the next day's; the same
    /// as `from`, the whole day is quiet.
    pub until: u16,
    /// The row last given something that is not a time, so that it can say so.
    #[serde(skip)]
    misread: Option<&'static str>,
}

impl Default for QuietHours {
    /// Off, and overnight once turned on.
    fn default() -> Self {
        Self {
            on: false,
            from: 22 * HOUR,
            until: 7 * HOUR,
            misread: None,
        }
    }
}

impl QuietHours {
    /// Whether `minute`, counted from midnight, is in the quiet hours.
    #[must_use]
    pub const fn hold(self, minute: u16) -> bool {
        if !self.on {
            return false;
        }
        if self.from < self.until {
            self.from <= minute && minute < self.until
        } else {
            self.from <= minute || minute < self.until
        }
    }

    /// The rows for these hours: the times only once they are on.
    #[must_use]
    pub fn rows(self) -> Vec<Row> {
        let mut rows = vec![Row::toggle(ON, "Quiet hours", self.on).hint(
            "Every day between two times, nothing pops up, and mentions and incoming calls make \
             no sound. Messages still count as unread.",
        )];
        if self.on {
            let how = "Type a time and press Enter.";
            rows.push(self.time_row(FROM, "From", self.from, how));
            rows.push(self.time_row(UNTIL, "Until", self.until, self.until_hint()));
        }
        rows
    }

    /// Takes `edit` if `row` is one of these.
    pub fn apply(&mut self, row: &str, edit: &Edit) -> Applied {
        let before = *self;
        match (row, edit) {
            (ON, Edit::Toggle(on)) => {
                self.on = *on;
                self.misread = None;
            }
            (FROM, Edit::Text(typed)) => {
                self.misread = read(typed, &mut self.from, FROM);
            }
            (UNTIL, Edit::Text(typed)) => {
                self.misread = read(typed, &mut self.until, UNTIL);
            }
            _ => return Applied::NotMine,
        }
        if *self == before {
            Applied::Unchanged
        } else {
            Applied::Changed
        }
    }

    fn time_row(self, id: &'static str, label: &str, minute: u16, hint: &str) -> Row {
        let time = written(minute);
        let row = Row::text(id, label, time.as_str(), "22:00");
        if self.misread == Some(id) {
            row.hint(tr!(
                "That is not a time, so it is still {time}. Type one such as 22:30 or 10:30 pm.",
                time = time
            ))
        } else {
            row.hint(hint)
        }
    }

    const fn until_hint(self) -> &'static str {
        if self.from == self.until {
            "Both times are the same, so all day is quiet."
        } else {
            "In the time zone chosen under Date and time."
        }
    }
}

/// Puts the time `typed` in `minute`, or says that `row` was misread.
fn read(typed: &str, minute: &mut u16, row: &'static str) -> Option<&'static str> {
    let Some(time) = minute_of(typed) else {
        return Some(row);
    };
    *minute = time;
    None
}

/// `22:30` for a count of minutes after midnight. A file can hold any count.
fn written(minute: u16) -> String {
    let minute = minute % DAY;
    format!("{:02}:{:02}", minute / HOUR, minute % HOUR)
}

/// The minute after midnight that `typed` names: `22:30`, `22.30`, `7`, `10 pm`, `10:30pm`.
fn minute_of(typed: &str) -> Option<u16> {
    let typed = typed.trim().to_ascii_lowercase();
    let half = |suffix, afternoon| {
        let time = typed.strip_suffix(suffix)?;
        Some((time.trim_end(), Some(afternoon)))
    };
    let (time, afternoon) = half("am", false)
        .or_else(|| half("pm", true))
        .unwrap_or((typed.as_str(), None));
    let (hour, minute) = match time.split_once([':', '.']) {
        Some((hour, minute)) => (hour, digits(minute).filter(|_| minute.len() == 2)?),
        None => (time, 0),
    };
    let hour = digits(hour)?;
    let hour = match afternoon {
        None => hour,
        Some(_) if !(1..=12).contains(&hour) => return None,
        Some(afternoon) => (hour % 12).saturating_add(if afternoon { 12 } else { 0 }),
    };
    (hour < 24 && minute < HOUR).then(|| hour.saturating_mul(HOUR).saturating_add(minute))
}

/// A number of one or two digits, and nothing else.
fn digits(text: &str) -> Option<u16> {
    let plain = matches!(text.len(), 1 | 2) && text.bytes().all(|byte| byte.is_ascii_digit());
    plain.then(|| text.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn hours(from: u16, until: u16) -> QuietHours {
        QuietHours {
            on: true,
            from,
            until,
            misread: None,
        }
    }

    fn typed(hours: &mut QuietHours, row: &str, text: &str) -> Applied {
        hours.apply(row, &Edit::Text(text.to_owned()))
    }

    fn hint(hours: QuietHours, id: &str) -> Option<String> {
        hours
            .rows()
            .into_iter()
            .find(|row| row.id == id)
            .and_then(|row| row.hint)
    }

    #[test]
    fn hours_over_midnight_hold_on_both_sides_of_it() {
        let night = hours(22 * HOUR, 7 * HOUR);
        let held = [
            21 * HOUR + 59,
            22 * HOUR,
            DAY - 1,
            0,
            7 * HOUR - 1,
            7 * HOUR,
        ]
        .map(|minute| night.hold(minute));
        assert_eq!(held, [false, true, true, true, true, false]);
    }

    #[test]
    fn hours_within_a_day_hold_only_between_them() {
        let work = hours(9 * HOUR, 17 * HOUR);
        let held = [0, 9 * HOUR - 1, 9 * HOUR, 17 * HOUR - 1, 17 * HOUR, DAY - 1]
            .map(|minute| work.hold(minute));
        assert_eq!(held, [false, false, true, true, false, false]);
    }

    #[test]
    fn the_same_time_twice_is_all_day_and_says_so() {
        let day = hours(8 * HOUR, 8 * HOUR);
        assert!(
            [0, 8 * HOUR, DAY - 1]
                .iter()
                .all(|minute| day.hold(*minute))
        );
        assert!(hint(day, UNTIL).is_some_and(|hint| hint.contains("all day")));
    }

    #[test]
    fn nothing_is_held_while_they_are_off() {
        let off = QuietHours::default();
        assert!(!off.hold(23 * HOUR));
        assert_eq!(off.rows().len(), 1);
    }

    #[test]
    fn turning_them_on_offers_a_night() {
        let mut night = QuietHours::default();
        assert_eq!(night.apply(ON, &Edit::Toggle(true)), Applied::Changed);
        assert_eq!(night, hours(22 * HOUR, 7 * HOUR));
        assert_eq!(night.rows().len(), 3);
    }

    #[test]
    fn times_are_read_as_people_write_them() {
        for (text, minute) in [
            ("22:30", 1350),
            (" 7 ", 420),
            ("07.05", 425),
            ("0:00", 0),
            ("10 pm", 1320),
            ("10:30PM", 1350),
            ("12 am", 0),
            ("12:15 pm", 735),
        ] {
            assert_eq!(minute_of(text), Some(minute), "{text}");
        }
        for text in [
            "", "24:00", "7:5", "7:60", "13 pm", "0 am", "+7", "7:+5", "late", "pm", "222",
        ] {
            assert_eq!(minute_of(text), None, "{text}");
        }
    }

    #[test]
    fn something_that_is_not_a_time_is_said_and_changes_nothing() {
        let mut night = hours(22 * HOUR, 7 * HOUR);
        assert_eq!(typed(&mut night, FROM, "late"), Applied::Changed);
        assert_eq!(night.from, 22 * HOUR);
        assert!(hint(night, FROM).is_some_and(|hint| hint.contains("still 22:00")));

        assert_eq!(typed(&mut night, FROM, "23"), Applied::Changed);
        assert_eq!(night, hours(23 * HOUR, 7 * HOUR));
        assert_eq!(typed(&mut night, FROM, "23:00"), Applied::Unchanged);
        assert_eq!(typed(&mut night, UNTIL, "6:30 am"), Applied::Changed);
        assert_eq!(night.until, 390);
        assert_eq!(night.apply(FROM, &Edit::Toggle(true)), Applied::NotMine);
    }

    #[test]
    fn a_count_past_the_day_is_still_written_as_a_time() {
        assert_eq!(written(DAY + 61), "01:01");
    }
}
