//! How a planned call reads, on its row and in other clients.

use photon_api::planned_calls::Attendance;
use photon_api::planned_calls::AttendanceRow;
use photon_api::planned_calls::PlannedCallRow;
use photon_client::PlannedCall;
use photon_client::Reaction;

use crate::local_time::Clock;
use crate::present::preview;
use crate::reactors::people;
use crate::scheduled::when;

/// The longest title that is sent or shown, in characters.
const TITLE_CHARS: usize = 120;

/// A call without a title.
const UNTITLED: &str = "Call";

/// A length past this is not a call's, so it is left out.
const LONGEST_MINUTES: u32 = 24 * 60;

/// `title` as it is sent and shown: one line, never empty.
#[must_use]
pub fn title(title: &str) -> String {
    let line = preview(title.trim(), TITLE_CHARS);
    if line.is_empty() {
        UNTITLED.to_owned()
    } else {
        line
    }
}

/// ", for 30 minutes", or nothing for a length that is none.
fn length(minutes: u32) -> String {
    let count = |many: u32, one: &str| match many {
        1 => format!(", for 1 {one}"),
        _ => format!(", for {many} {one}s"),
    };
    match minutes {
        0 => String::new(),
        minutes if minutes > LONGEST_MINUTES => String::new(),
        minutes if minutes.is_multiple_of(60) => count(minutes / 60, "hour"),
        minutes => count(minutes, "minute"),
    }
}

/// What clients that do not know plans show. It names the zone, as they cannot convert it.
#[must_use]
pub fn words(plan: &PlannedCall, clock: &Clock) -> String {
    format!(
        "\u{1f4c5} {}\n{} ({}){}",
        plan.title,
        when(plan.starts_ms, clock),
        clock.zone_name(plan.starts_ms),
        length(plan.minutes)
    )
}

fn answers(reactions: &[Reaction], answer: Attendance) -> AttendanceRow {
    reactions
        .iter()
        .find(|reaction| reaction.key == answer.key())
        .map(|given| AttendanceRow {
            count: given.count,
            mine: given.mine,
            who: Some(people(given.mine, &given.others, given.count).into()),
        })
        .unwrap_or_default()
}

/// Whether the reaction `key` is an answer to a planned call, which its card shows.
#[must_use]
pub fn is_answer(key: &str) -> bool {
    key == Attendance::Going.key() || key == Attendance::CannotGo.key()
}

/// The row of `plan`, whose message has `reactions`, at `now_ms`.
#[must_use]
pub fn planned_call_row(
    plan: &PlannedCall,
    reactions: &[Reaction],
    clock: &Clock,
    now_ms: u64,
) -> PlannedCallRow {
    let lasts = u64::from(plan.minutes.min(LONGEST_MINUTES)).saturating_mul(60_000);
    PlannedCallRow {
        title: title(&plan.title).into(),
        when: format!("{}{}", when(plan.starts_ms, clock), length(plan.minutes)).into(),
        going: answers(reactions, Attendance::Going),
        cannot_go: answers(reactions, Attendance::CannotGo),
        over: plan.starts_ms.saturating_add(lasts) <= now_ms,
    }
}

/// The reactions to toggle, in order, so that `answer` is this account's only one, or none is
/// when it was given before.
#[must_use]
pub fn toggles(reactions: &[Reaction], answer: Attendance) -> Vec<&'static str> {
    let mine = |answer: Attendance| {
        reactions
            .iter()
            .any(|reaction| reaction.mine && reaction.key == answer.key())
    };
    let other = answer.other();
    let takes_other_back = (!mine(answer) && mine(other)).then(|| other.key());
    takes_other_back
        .into_iter()
        .chain(std::iter::once(answer.key()))
        .collect()
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use jiff::tz::TimeZone;
    use photon_client::Reactor;

    use super::*;

    /// 2026-03-28 15:30 UTC, a Saturday.
    const START: u64 = 1_774_711_800_000;

    fn plan(minutes: u32) -> PlannedCall {
        PlannedCall {
            title: "Standup".to_owned(),
            starts_ms: START,
            minutes,
        }
    }

    fn reaction(answer: Attendance, mine: bool) -> Reaction {
        Reaction {
            key: answer.key().to_owned(),
            count: 1,
            mine,
            others: if mine {
                Vec::new()
            } else {
                vec![Reactor {
                    user_id: "@bob:example.org".to_owned(),
                    display_name: Some("Bob".to_owned()),
                }]
            },
        }
    }

    fn row(plan: &PlannedCall, now: u64) -> PlannedCallRow {
        let bob = [reaction(Attendance::Going, false)];
        planned_call_row(plan, &bob, &Clock::default(), now)
    }

    #[test]
    fn a_row_says_when_and_who_comes_until_it_is_over() {
        let shown = row(&plan(30), START);
        assert_eq!(&*shown.when, "Saturday 28 March 2026 at 15:30, for 30 minutes");
        assert_eq!(shown.going.who.as_deref(), Some("Bob"));
        assert_eq!(shown.cannot_go, AttendanceRow::default());
        assert!(!shown.over);
        assert!(!row(&plan(30), START + 30 * 60_000 - 1).over);
        assert!(row(&plan(30), START + 30 * 60_000).over);
    }

    #[test]
    fn lengths_read_as_people_say_them_and_absurd_ones_are_left_out() {
        assert_eq!(length(1), ", for 1 minute");
        assert_eq!(length(90), ", for 90 minutes");
        assert_eq!(length(60), ", for 1 hour");
        assert_eq!(length(120), ", for 2 hours");
        assert_eq!((length(0), length(u32::MAX)), (String::new(), String::new()));
        // What a stranger claims does not overflow.
        let far = PlannedCall {
            starts_ms: u64::MAX,
            ..plan(u32::MAX)
        };
        assert!(!row(&far, START).over);
    }

    #[test]
    fn a_title_is_one_line_and_never_empty() {
        assert_eq!(title("  \n "), UNTITLED);
        assert_eq!(title(" Standup "), "Standup");
        assert_eq!(title("Standup\nand more"), "Standup...");
    }

    #[test]
    fn other_clients_are_told_the_zone() {
        let Ok(zone) = TimeZone::get("Europe/London") else {
            return;
        };
        assert_eq!(
            words(&plan(15), &Clock::new(zone, false)),
            "\u{1f4c5} Standup\nSaturday 28 March 2026 at 15:30 (Europe/London), for 15 minutes"
        );
    }

    #[test]
    fn an_answer_replaces_the_other_and_is_taken_back_by_itself() {
        let (going, cannot) = (Attendance::Going, Attendance::CannotGo);
        assert_eq!(toggles(&[], going), [going.key()]);
        assert_eq!(toggles(&[reaction(going, true)], going), [going.key()]);
        assert_eq!(toggles(&[reaction(cannot, true)], going), [cannot.key(), going.key()]);
        assert_eq!(toggles(&[reaction(cannot, false)], going), [going.key()]);
    }
}
