//! The time where this machine is, and where someone else is, from the zone on their profile
//! (spec 018).
//!
//! The zone database is the system's on Unix and bundled into the build in the browser and
//! on Windows, so a zone such as `Europe/London` follows its summer time everywhere.

use std::time::Duration;

use jiff::Timestamp;
use jiff::ZonedDateTime;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use photon_text::tr;

/// A minute, in milliseconds.
const MINUTE_MS: u64 = 60_000;

/// The zone this machine is set to, or UTC when it cannot be found. Cheap: the zone is kept
/// between calls, and read again after some minutes in case the machine moved.
#[must_use]
pub fn system_zone() -> TimeZone {
    TimeZone::system()
}

/// How times are told: the zone they are in, and a 12 or 24 hour clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clock {
    zone: TimeZone,
    twelve_hour: bool,
}

/// The name of a month or a day of the week in the user's language.
fn in_language(name: &str) -> &str {
    photon_text::find(name).unwrap_or(name)
}

impl Default for Clock {
    /// UTC on a 24 hour clock, the same on every machine.
    fn default() -> Self {
        Self::new(TimeZone::UTC, false)
    }
}

impl Clock {
    #[must_use]
    pub const fn new(zone: TimeZone, twelve_hour: bool) -> Self {
        Self { zone, twelve_hour }
    }

    #[must_use]
    pub const fn zone(&self) -> &TimeZone {
        &self.zone
    }

    /// The same clock in another zone.
    #[must_use]
    pub const fn in_zone(&self, zone: TimeZone) -> Self {
        Self::new(zone, self.twelve_hour)
    }

    /// `14:32`, or `2:32 pm`, for a timestamp in milliseconds since the Unix epoch.
    #[must_use]
    pub fn time(&self, unix_ms: u64) -> String {
        let format = if self.twelve_hour {
            "%-I:%M %P"
        } else {
            "%H:%M"
        };
        self.at(unix_ms).strftime(format).to_string()
    }

    /// The day, such as "Tuesday 14 November 2023", for a timestamp in milliseconds since the
    /// Unix epoch.
    #[must_use]
    pub fn day(&self, unix_ms: u64) -> String {
        let day = self.at(unix_ms);
        let (weekday, month) = (day.strftime("%A").to_string(), day.strftime("%B").to_string());
        tr!(
            "{weekday} {day} {month} {year}",
            weekday = in_language(&weekday),
            day = day.day(),
            month = in_language(&month),
            year = day.year()
        )
    }

    /// The zone's name, such as `Europe/London`, or how far it is from UTC at `unix_ms`.
    #[must_use]
    pub fn zone_name(&self, unix_ms: u64) -> String {
        self.zone.iana_name().map_or_else(
            || self.at(unix_ms).strftime("UTC%:z").to_string(),
            ToOwned::to_owned,
        )
    }

    /// The date at a timestamp in milliseconds since the Unix epoch.
    #[must_use]
    pub fn date(&self, unix_ms: u64) -> Date {
        self.at(unix_ms).date()
    }

    /// When `day` starts, in milliseconds since the Unix epoch; `None` for a day no clock here
    /// can show.
    #[must_use]
    pub fn start_of(&self, day: Date) -> Option<u64> {
        let start = day.to_zoned_datetime(self.zone.clone()).ok()?;
        u64::try_from(start.timestamp().as_millisecond()).ok()
    }

    /// Minutes since midnight at a timestamp in milliseconds since the Unix epoch.
    #[must_use]
    pub fn minute_of_day(&self, unix_ms: u64) -> u16 {
        let at = self.at(unix_ms);
        let hours = u16::from(at.hour().unsigned_abs());
        hours
            .saturating_mul(60)
            .saturating_add(u16::from(at.minute().unsigned_abs()))
    }

    /// A sender can claim any time; one past the last the calendar holds is shown as the last.
    fn at(&self, unix_ms: u64) -> ZonedDateTime {
        i64::try_from(unix_ms)
            .ok()
            .and_then(|millis| Timestamp::from_millisecond(millis).ok())
            .unwrap_or(Timestamp::MAX)
            .to_zoned_datetime(self.zone.clone())
    }
}

/// The time in `zone` at `unix_ms`, as `clock` writes it. `None` when `zone` is not a zone the
/// database knows.
#[must_use]
pub fn local_time(zone: &str, unix_ms: u64, clock: &Clock) -> Option<String> {
    let zone = TimeZone::get(zone).ok()?;
    Some(clock.in_zone(zone).time(unix_ms))
}

/// How long from `unix_ms` until the next minute starts, so a clock shown to the minute
/// changes when the minute does. Never zero: at a minute's start it is a whole minute.
#[must_use]
pub const fn until_next_minute(unix_ms: u64) -> Duration {
    // `unix_ms % MINUTE_MS` is below a minute, so this never wraps.
    Duration::from_millis(MINUTE_MS.saturating_sub(unix_ms % MINUTE_MS))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-07-01 12:34:56 UTC, in British summer time.
    const SUMMER: u64 = 1_782_909_296_000;
    /// 2026-01-15 09:05:00 UTC, in British winter time.
    const WINTER: u64 = 1_768_467_900_000;

    #[test]
    fn a_known_zone_gives_its_time_with_summer_time() {
        assert_eq!(
            local_time("Europe/London", SUMMER, &Clock::default()).as_deref(),
            Some("13:34")
        );
        assert_eq!(
            local_time("Europe/London", WINTER, &Clock::default()).as_deref(),
            Some("09:05")
        );
        assert_eq!(local_time("Asia/Kolkata", WINTER, &Clock::default()).as_deref(), Some("14:35"));
    }

    #[test]
    fn the_minute_of_the_day_is_the_zones() {
        assert_eq!(Clock::default().minute_of_day(SUMMER), 12 * 60 + 34);
        let zone = TimeZone::get("Asia/Kolkata").unwrap_or(TimeZone::UTC);
        let kolkata = Clock::default().in_zone(zone);
        assert_eq!(kolkata.minute_of_day(WINTER), 14 * 60 + 35);
    }

    #[test]
    fn an_unknown_zone_gives_no_time() {
        assert_eq!(local_time("Mars/Olympus_Mons", SUMMER, &Clock::default()), None);
        assert_eq!(local_time("", SUMMER, &Clock::default()), None);
    }

    #[test]
    fn the_next_minute_is_never_now() {
        assert_eq!(until_next_minute(SUMMER), Duration::from_secs(4));
        assert_eq!(until_next_minute(WINTER), Duration::from_mins(1));
        assert_eq!(until_next_minute(WINTER + 1), Duration::from_millis(59_999));
    }

    #[test]
    fn a_12_hour_clock_says_which_half_of_the_day() {
        let clock = Clock::new(TimeZone::UTC, true);
        assert_eq!(clock.time(SUMMER), "12:34 pm");
        assert_eq!(clock.time(WINTER), "9:05 am");
        assert_eq!(clock.time(0), "12:00 am");
        assert_eq!(
            local_time("Asia/Kolkata", WINTER, &clock).as_deref(),
            Some("2:35 pm")
        );
    }
}
