//! How long a room's messages last before the homeserver deletes them (MSC1763).

use std::time::Duration;

const HOUR: Duration = Duration::from_hours(1);
const DAY: Duration = Duration::from_hours(24);

/// How long to keep messages, of what this account can choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeepFor {
    Always,
    Year,
    Quarter,
    Month,
    Week,
    Day,
}

impl KeepFor {
    /// The choices, the longest first.
    pub const ALL: [Self; 6] = [
        Self::Always,
        Self::Year,
        Self::Quarter,
        Self::Month,
        Self::Week,
        Self::Day,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Always => "Keep them",
            Self::Year => "After 1 year",
            Self::Quarter => "After 90 days",
            Self::Month => "After 30 days",
            Self::Week => "After 7 days",
            Self::Day => "After 1 day",
        }
    }

    /// How old a message gets; `None` when it is kept.
    #[must_use]
    pub const fn age(self) -> Option<Duration> {
        Some(match self {
            Self::Always => return None,
            Self::Year => DAY.saturating_mul(365),
            Self::Quarter => DAY.saturating_mul(90),
            Self::Month => DAY.saturating_mul(30),
            Self::Week => DAY.saturating_mul(7),
            Self::Day => DAY,
        })
    }
}

/// How long a room's messages last, on a homeserver that deletes old ones when asked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Keeping {
    /// How old they get as the room says; `None` when it says nothing.
    pub asked: Option<Duration>,
    /// How old they get as the homeserver does it, by its own limits; `None` when it keeps
    /// them.
    pub real: Option<Duration>,
}

impl Keeping {
    /// "Old messages: deleted after 30 days".
    #[must_use]
    pub fn line(self) -> String {
        self.real.map_or_else(
            || "Old messages: kept".to_owned(),
            |age| format!("Old messages: deleted after {}", words(age)),
        )
    }

    /// Why the room does not get what it asked for.
    #[must_use]
    pub fn note(self) -> Option<&'static str> {
        (self.asked != self.real).then_some("Your homeserver sets its own limits for this.")
    }
}

/// `age` in days, or in hours when it is no whole number of days.
fn words(age: Duration) -> String {
    let whole = |unit: Duration| age.as_secs().checked_div(unit.as_secs()).unwrap_or(0);
    let (count, unit) = if age >= DAY && age.as_secs().is_multiple_of(DAY.as_secs()) {
        (whole(DAY), "day")
    } else {
        (whole(HOUR), "hour")
    };
    match count {
        0 => "less than an hour".to_owned(),
        1 => format!("1 {unit}"),
        365 if unit == "day" => "1 year".to_owned(),
        count => format!("{count} {unit}s"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_says_what_the_homeserver_does_and_the_note_that_it_differs() {
        let keeping = |asked, real| Keeping { asked, real };
        let month = KeepFor::Month.age();
        assert_eq!(keeping(None, None).line(), "Old messages: kept");
        assert_eq!(
            keeping(month, month).line(),
            "Old messages: deleted after 30 days"
        );
        assert_eq!(keeping(month, month).note(), None);
        assert!(keeping(None, month).note().is_some());
    }

    #[test]
    fn an_age_no_choice_has_is_worded_too() {
        let hours = |hours| words(Duration::from_hours(hours));
        assert_eq!(hours(24), "1 day");
        assert_eq!(hours(36), "36 hours");
        assert_eq!(hours(365 * 24), "1 year");
        assert_eq!(words(Duration::from_secs(5)), "less than an hour");
    }
}
