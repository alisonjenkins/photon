//! The times a message can be sent at: those offered, and those typed.

use jiff::Timestamp;
use jiff::ToSpan as _;
use jiff::civil::DateTime;
use jiff::civil::Time;
use jiff::civil::Weekday;
use jiff::tz::TimeZone;
use photon_api::scheduled::NotScheduled;
use photon_api::scheduled::SendAt;
use photon_api::scheduled::SendChoice;
use photon_text::tr;

use crate::local_time::Clock;

const HOUR_MS: u64 = 60 * 60 * 1000;
/// A little over a year, so that the same day next year is always in reach.
const FURTHEST_MS: u64 = 367 * 24 * HOUR_MS;

/// How a day and a time may be typed, and how a time alone.
const DAY_AND_TIME: [&str; 3] = ["%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M", "%Y-%m-%d %I:%M %p"];
const TIME: [&str; 2] = ["%H:%M", "%I:%M %p"];

/// "Friday 25 December 2026 at 09:00".
pub fn when(at: u64, clock: &Clock) -> String {
    tr!("{day} at {time}", day = clock.day(at), time = clock.time(at))
}

/// The times to offer at `now`: in an hour, tomorrow morning, and Monday morning unless that
/// is tomorrow.
pub fn choices(now: u64, clock: &Clock) -> Vec<SendChoice> {
    let hour = now.saturating_add(HOUR_MS);
    let mut offered = vec![(tr!("In an hour, at {time}", time = clock.time(hour)), hour)];
    if let Some(here) = local(now, clock.zone()) {
        let nine = Time::constant(9, 0, 0, 0);
        let day = |days: i64| {
            let day = here.date().checked_add(days.days()).ok()?;
            unix_ms(day.to_datetime(nine), clock.zone())
        };
        if let Some(at) = day(1) {
            offered.push((tr!("Tomorrow at {time}", time = clock.time(at)), at));
        }
        let to_monday = i64::from(here.date().weekday().until(Weekday::Monday));
        // On a Monday, the next one.
        let to_monday = if to_monday == 0 { 7 } else { to_monday };
        if to_monday > 1
            && let Some(at) = day(to_monday)
        {
            offered.push((tr!("Monday at {time}", time = clock.time(at)), at));
        }
    }
    offered
        .into_iter()
        .map(|(label, at)| SendChoice {
            label: label.into(),
            at: SendAt::At(at),
        })
        .collect()
}

/// The time `at` means at `now`, in milliseconds since the Unix epoch.
pub fn resolve(at: &SendAt, now: u64, zone: &TimeZone) -> Result<u64, NotScheduled> {
    let at = match at {
        SendAt::At(at) => *at,
        SendAt::Typed(typed) => read(typed.trim(), now, zone).ok_or(NotScheduled::NotATime)?,
    };
    if at <= now {
        Err(NotScheduled::Past)
    } else if at.saturating_sub(now) > FURTHEST_MS {
        Err(NotScheduled::TooFar)
    } else {
        Ok(at)
    }
}

fn read(typed: &str, now: u64, zone: &TimeZone) -> Option<u64> {
    let whole = DAY_AND_TIME
        .iter()
        .find_map(|format| DateTime::strptime(format, typed).ok());
    if let Some(at) = whole {
        return unix_ms(at, zone);
    }
    let time = TIME
        .iter()
        .find_map(|format| Time::strptime(format, typed).ok())?;
    let today = local(now, zone)?.date();
    let at = unix_ms(today.to_datetime(time), zone)?;
    if at > now {
        return Some(at);
    }
    unix_ms(today.tomorrow().ok()?.to_datetime(time), zone)
}

fn local(unix_ms: u64, zone: &TimeZone) -> Option<DateTime> {
    let at = Timestamp::from_millisecond(i64::try_from(unix_ms).ok()?).ok()?;
    Some(zone.to_datetime(at))
}

/// `at` in `zone`. A time the clocks skip is the one as long after they changed. Before 1970,
/// 1970, which is as much in the past.
fn unix_ms(at: DateTime, zone: &TimeZone) -> Option<u64> {
    let at = at.to_zoned_datetime(zone.clone()).ok()?;
    Some(u64::try_from(at.timestamp().as_millisecond()).unwrap_or(0))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    /// 2026-03-28 15:30 in London, a Saturday; summer time starts the next night.
    const NOW: u64 = 1_774_711_800_000;

    fn london() -> TimeZone {
        TimeZone::get("Europe/London").expect("a zone")
    }

    fn typed(text: &str) -> Result<String, NotScheduled> {
        let at = resolve(&SendAt::Typed(text.to_owned()), NOW, &london())?;
        let at = Timestamp::from_millisecond(i64::try_from(at).expect("a time")).expect("a time");
        Ok(at.to_string())
    }

    fn offered(now: u64) -> Vec<String> {
        let labels = choices(now, &Clock::new(london(), false));
        labels.iter().map(|one| one.label.to_string()).collect()
    }

    #[test]
    fn a_time_alone_is_the_next_there_is() {
        assert_eq!(typed("17:30").as_deref(), Ok("2026-03-28T17:30:00Z"));
        assert_eq!(typed(" 5:30 pm ").as_deref(), Ok("2026-03-28T17:30:00Z"));
        // Tomorrow, in summer time.
        assert_eq!(typed("9:00").as_deref(), Ok("2026-03-29T08:00:00Z"));
        assert_eq!(typed("15:30").as_deref(), Ok("2026-03-29T14:30:00Z"));
    }

    #[test]
    fn a_day_and_a_time_are_read_where_the_user_is() {
        assert_eq!(typed("2026-06-01 09:00").as_deref(), Ok("2026-06-01T08:00:00Z"));
        assert_eq!(typed("2026-06-01 9:00 am").as_deref(), Ok("2026-06-01T08:00:00Z"));
        // The clocks skip this one.
        assert_eq!(typed("2026-03-29 01:30").as_deref(), Ok("2026-03-29T01:30:00Z"));
    }

    #[test]
    fn what_is_no_time_or_out_of_reach_is_refused() {
        for text in ["", "soon", "25:00", "2026-02-30 09:00", "2026-06-01", "17:30 or so"] {
            assert_eq!(typed(text), Err(NotScheduled::NotATime), "{text:?}");
        }
        assert_eq!(typed("2026-03-28 15:29"), Err(NotScheduled::Past));
        assert_eq!(typed("1960-01-01 00:00"), Err(NotScheduled::Past));
        assert_eq!(typed("2028-01-01 00:00"), Err(NotScheduled::TooFar));
    }

    #[test]
    fn the_offered_times_say_what_they_mean() {
        assert_eq!(
            offered(NOW),
            ["In an hour, at 16:30", "Tomorrow at 09:00", "Monday at 09:00"]
        );
        let day = 24 * HOUR_MS;
        let sunday = NOW.saturating_add(day);
        assert_eq!(offered(sunday).len(), 2, "Monday is tomorrow");
        let monday = choices(sunday.saturating_add(day), &Clock::new(london(), false));
        let next = resolve(&monday.last().expect("a choice").at, NOW, &london()).expect("a time");
        assert_eq!(when(next, &Clock::new(london(), false)), "Monday 6 April 2026 at 09:00");
    }
}
