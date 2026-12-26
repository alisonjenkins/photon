//! How a planned call reads, on its row and in other clients.

use photon_api::planned_calls::Attendance;
use photon_api::planned_calls::AttendanceRow;
use photon_api::planned_calls::PlannedCallRow;
use photon_client::PlannedCall;
use photon_client::Reaction;
use photon_text::tr;
use photon_text::tr_in;
use photon_text::trn;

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
        tr_in("a planned call", UNTITLED).to_owned()
    } else {
        line
    }
}

/// ", for 30 minutes", or nothing for a length that is none.
fn length(minutes: u32) -> String {
    let lasts = match minutes {
        0 => return String::new(),
        minutes if minutes > LONGEST_MINUTES => return String::new(),
        minutes if minutes.is_multiple_of(60) => {
            trn!(u64::from(minutes / 60), "1 hour", "{n} hours")
        }
        minutes => trn!(u64::from(minutes), "1 minute", "{n} minutes"),
    };
    tr!(", for {length}", length = lasts)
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

/// How long before a call its reminder comes.
const REMIND_BEFORE_MS: u64 = 10 * 60_000;

/// Whether this account goes once it gave `answer`, or took it back.
#[must_use]
pub fn will_go(reactions: &[Reaction], answer: Attendance) -> bool {
    let given = reactions
        .iter()
        .any(|reaction| reaction.mine && reaction.key == answer.key());
    answer == Attendance::Going && !given
}

/// How to change the reminder of `plan` at `now_ms`, given whether this account goes and when
/// the one it `has` comes: to a time, or to none. `None` to leave it as it is.
///
/// One the user set for a time of their own is never touched.
#[must_use]
pub fn reminder(plan: &PlannedCall, goes: bool, has: Option<u64>, now_ms: u64) -> Option<Option<u64>> {
    let start = plan.starts_ms;
    let usual = [start.saturating_sub(REMIND_BEFORE_MS), start];
    if goes {
        // Less than that before the call, it comes at the start.
        let at = usual.into_iter().find(|at| *at > now_ms)?;
        has.is_none().then_some(Some(at))
    } else {
        has.is_some_and(|at| usual.contains(&at)).then_some(None)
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
    fn who_goes_is_reminded_and_a_reminder_of_their_own_stays() {
        let early = START - REMIND_BEFORE_MS;
        let plan = plan(30);
        assert_eq!(reminder(&plan, true, None, early - 1), Some(Some(early)));
        assert_eq!(reminder(&plan, true, None, early), Some(Some(START)));
        assert_eq!(reminder(&plan, true, None, START), None, "it has begun");
        assert_eq!(reminder(&plan, true, Some(5), 0), None);

        assert_eq!(reminder(&plan, false, Some(early), 0), Some(None));
        assert_eq!(reminder(&plan, false, Some(START), 0), Some(None));
        assert_eq!(reminder(&plan, false, Some(5), 0), None);
        assert_eq!(reminder(&plan, false, None, 0), None);
    }

    #[test]
    fn only_a_new_going_goes() {
        let going = [reaction(Attendance::Going, true)];
        assert!(will_go(&[], Attendance::Going));
        assert!(!will_go(&going, Attendance::Going), "taken back");
        assert!(!will_go(&going, Attendance::CannotGo));
        assert!(!will_go(&[], Attendance::CannotGo));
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
