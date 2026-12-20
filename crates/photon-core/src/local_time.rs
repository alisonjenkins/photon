//! The time where someone is, from the zone on their profile (spec 018).
//!
//! The zone database is the system's on Unix and bundled into the build in the browser and
//! on Windows, so a zone such as `Europe/London` follows its summer time everywhere.

use std::time::Duration;

/// A minute, in milliseconds.
const MINUTE_MS: u64 = 60_000;

/// The time in `zone` at `unix_ms`, as `14:32`. `None` when `zone` is not a zone the
/// database knows.
#[must_use]
pub fn local_time(zone: &str, unix_ms: u64) -> Option<String> {
    let zone = jiff::tz::TimeZone::get(zone).ok()?;
    let millis = i64::try_from(unix_ms).ok()?;
    let at = jiff::Timestamp::from_millisecond(millis).ok()?;
    Some(at.to_zoned_datetime(zone).strftime("%H:%M").to_string())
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
            local_time("Europe/London", SUMMER).as_deref(),
            Some("13:34")
        );
        assert_eq!(
            local_time("Europe/London", WINTER).as_deref(),
            Some("09:05")
        );
        assert_eq!(local_time("Asia/Kolkata", WINTER).as_deref(), Some("14:35"));
    }

    #[test]
    fn an_unknown_zone_gives_no_time() {
        assert_eq!(local_time("Mars/Olympus_Mons", SUMMER), None);
        assert_eq!(local_time("", SUMMER), None);
    }

    #[test]
    fn the_next_minute_is_never_now() {
        assert_eq!(until_next_minute(SUMMER), Duration::from_secs(4));
        assert_eq!(until_next_minute(WINTER), Duration::from_mins(1));
        assert_eq!(until_next_minute(WINTER + 1), Duration::from_millis(59_999));
    }
}
