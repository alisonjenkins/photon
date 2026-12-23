//! [`JumpDateApi`](photon_api) for [`Core`].

use jiff::Timestamp;
use jiff::ToSpan as _;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::jump_date::DayNotFound;
use photon_api::jump_date::JumpDateApi;
use photon_api::jump_date::JumpDay;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use tracing::Instrument;

use crate::Core;
use crate::client_port::RoomsPort;
use crate::local_time::system_zone;
use crate::runtime::unix_now_ms;

impl<P: RoomsPort> JumpDateApi for Core<P> {
    fn find_day(
        &self,
        _: &Session<SignedIn>,
        room: &RoomId,
        day: &JumpDay,
    ) -> BoxFuture<Result<EventId, DayNotFound>> {
        let Some(start) = start_of(day, unix_now_ms(), &system_zone()) else {
            return Box::pin(std::future::ready(Err(DayNotFound::NotADay)));
        };
        let finding = self.port.event_near(room.to_string(), start);
        let room = room.clone();
        Box::pin(
            async move {
                finding.await.map(EventId::new).map_err(|error| {
                    tracing::warn!(%room, %error, "no message found for a day");
                    DayNotFound::NoMessage
                })
            }
            .instrument(tracing::info_span!("jump.find_day")),
        )
    }
}

/// When `day` starts in `zone`, in milliseconds since the Unix epoch, if it is `now` there.
/// `None` for one that is no day, or is before 1970, when nobody wrote a message.
fn start_of(day: &JumpDay, now: u64, zone: &TimeZone) -> Option<u64> {
    let today = || {
        let now = Timestamp::from_millisecond(i64::try_from(now).ok()?).ok()?;
        Some(now.to_zoned_datetime(zone.clone()).date())
    };
    let date = match day {
        JumpDay::Beginning => return Some(0),
        JumpDay::Yesterday => today()?.checked_sub(1.day()).ok()?,
        JumpDay::LastWeek => today()?.checked_sub(7.days()).ok()?,
        JumpDay::LastMonth => today()?.checked_sub(1.month()).ok()?,
        JumpDay::Typed(typed) => Date::strptime("%Y-%m-%d", typed.trim()).ok()?,
    };
    let start = date.to_zoned_datetime(zone.clone()).ok()?;
    u64::try_from(start.timestamp().as_millisecond()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-03-31 00:30 in London, in summer time, and 2026-03-30 23:30 in UTC.
    const NOW: u64 = 1_774_913_400_000;

    /// When `day` starts in London.
    fn starts(day: &JumpDay) -> Option<String> {
        let zone = TimeZone::get("Europe/London").ok()?;
        let start = start_of(day, NOW, &zone)?;
        let start = Timestamp::from_millisecond(i64::try_from(start).ok()?).ok()?;
        Some(start.to_string())
    }

    #[test]
    fn a_day_starts_at_midnight_where_the_reader_is() {
        assert_eq!(starts(&JumpDay::Yesterday).as_deref(), Some("2026-03-29T23:00:00Z"));
        // Summer time began on the 29th, so the 24th was still in winter time.
        assert_eq!(starts(&JumpDay::LastWeek).as_deref(), Some("2026-03-24T00:00:00Z"));
        // February has no 31st.
        assert_eq!(starts(&JumpDay::LastMonth).as_deref(), Some("2026-02-28T00:00:00Z"));
        assert_eq!(starts(&JumpDay::Beginning).as_deref(), Some("1970-01-01T00:00:00Z"));
    }

    #[test]
    fn a_typed_day_is_read_and_anything_else_is_none() {
        let typed = |text: &str| starts(&JumpDay::Typed(text.to_owned()));
        assert_eq!(typed(" 2025-12-01 ").as_deref(), Some("2025-12-01T00:00:00Z"));
        for text in ["", "yesterday", "2025-02-30", "1 December", "1960-01-01", "2025-12-01x"] {
            assert_eq!(typed(text), None, "{text:?}");
        }
    }
}
