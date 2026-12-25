//! The person whose place in a room is shown, served through `ModerationApi` (spec 015 US13).
//!
//! Each open bumps a generation, so an answer about someone who was closed or replaced is
//! dropped. After a step the homeserver took, the person's place is worked out here, without
//! waiting for the next sync to say it.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::moderation::{
    ModerationAsk, ModerationStep, ModerationVm, ModerationWarning, RoomRole, RoomStanding,
    TimeoutLength,
};
use photon_api::rooms::RoomsFailure;
use photon_api::{EventId, Observable, RoomId, UserId};
use photon_client::{MemberPowers, Moderation, Standing};

use crate::profile::{Role, role};
use crate::request_ui_wake;

pub const ADMIN: i64 = 100;
const MODERATOR: i64 = 50;

/// The person shown.
#[derive(Debug)]
pub struct ModerationShared {
    vm: Observable<Option<ModerationVm>>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    generation: u64,
    open: Option<Open>,
}

#[derive(Debug)]
struct Open {
    person: Person,
    /// `None` until the homeserver, or the store, has said.
    powers: Option<MemberPowers>,
    asking: Option<ModerationAsk>,
}

/// Whose place in which room is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub room: RoomId,
    pub room_name: Arc<str>,
    pub user: UserId,
    pub is_me: bool,
    /// Their messages the user may delete, of those loaded in the room.
    pub messages: Vec<EventId>,
    /// The other rooms of the same spaces that the user moderates.
    pub elsewhere: Vec<RoomId>,
    /// The timeout the user gave them.
    pub timeout: Option<TimedOut>,
}

/// A timeout the user gave someone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimedOut {
    /// When it is over, in words.
    pub until: Arc<str>,
    /// Their level meanwhile.
    pub lowered: i64,
    /// The level they get back; `None` for the room's default.
    pub before: Option<i64>,
}

/// A step the user confirmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirmed {
    pub generation: u64,
    pub room: RoomId,
    pub user: UserId,
    pub work: Work,
}

/// What the homeserver is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Work {
    Moderate(Moderation),
    /// Do it here and then in these rooms, one after another.
    Everywhere(Moderation, Vec<RoomId>),
    /// Delete these messages, one after another.
    Delete(Vec<EventId>),
}

impl Open {
    fn steps(&self, powers: &MemberPowers) -> Vec<ModerationStep> {
        let mut steps = steps(powers, self.person.is_me);
        if self.timeout(powers).is_some() {
            // Their role comes back with the end of it.
            steps.retain(|step| !matches!(step, ModerationStep::SetRole(_)));
            steps.insert(0, ModerationStep::EndTimeout);
        }
        if !self.person.is_me && !self.person.messages.is_empty() {
            steps.push(ModerationStep::DeleteMessages);
        }
        if !self.person.elsewhere.is_empty() {
            for (here, everywhere) in [
                (ModerationStep::Ban, ModerationStep::BanEverywhere),
                (ModerationStep::Unban, ModerationStep::UnbanEverywhere),
            ] {
                if let Some(at) = steps.iter().position(|step| *step == here) {
                    steps.insert(at.saturating_add(1), everywhere);
                }
            }
        }
        steps
    }
}

impl Open {
    /// The timeout, unless their level says that someone has decided otherwise.
    fn timeout(&self, powers: &MemberPowers) -> Option<&TimedOut> {
        let timeout = self.person.timeout.as_ref();
        timeout.filter(|timeout| timeout.lowered == powers.level)
    }
}

impl State {
    fn shown(&self) -> Option<ModerationVm> {
        let open = self.open.as_ref()?;
        let powers = open.powers.as_ref()?;
        Some(ModerationVm {
            room: open.person.room.clone(),
            room_name: Arc::clone(&open.person.room_name),
            user: open.person.user.clone(),
            standing: open.timeout(powers).map_or_else(
                || standing(powers),
                |timeout| standing(&before(powers, timeout)),
            ),
            timed_out: open.timeout(powers).map(|timeout| Arc::clone(&timeout.until)),
            steps: open.steps(powers).into(),
            messages: open.person.messages.len(),
            elsewhere: open.person.elsewhere.len(),
            asking: open.asking.clone(),
        })
    }

    fn busy(&self) -> bool {
        self.open
            .as_ref()
            .and_then(|open| open.asking.as_ref())
            .is_some_and(|asking| asking.busy)
    }
}

impl ModerationShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<ModerationVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Show `person`, once their powers arrive for the generation returned. `None` while a step
    /// is with the homeserver.
    pub fn open(&self, person: Person) -> Option<u64> {
        let mut state = self.state();
        if state.busy() {
            return None;
        }
        state.generation = state.generation.wrapping_add(1);
        state.open = Some(Open {
            person,
            powers: None,
            asking: None,
        });
        let generation = state.generation;
        drop(state);
        self.vm.publish(None);
        Some(generation)
    }

    /// The powers over the person opened as `generation`.
    pub fn arrived(&self, generation: u64, powers: MemberPowers) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        let Some(open) = state.open.as_mut() else {
            return;
        };
        open.powers = Some(powers);
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
    }

    /// Ask about `step`, if it is on offer and nothing is being done.
    pub fn ask(&self, step: ModerationStep) {
        let mut state = self.state();
        if state.busy() {
            return;
        }
        let Some(open) = state.open.as_mut() else {
            return;
        };
        let Some(powers) = open
            .powers
            .as_ref()
            .filter(|powers| open.steps(powers).iter().any(|offered| is_like(*offered, step)))
        else {
            tracing::debug!(?step, "moderation ignored: the step is not on offer");
            return;
        };
        open.asking = Some(ModerationAsk {
            step,
            warning: warning(powers, open.person.is_me, step),
            busy: false,
            failure: None,
        });
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
    }

    /// The user said yes. `None` when nothing is asked, or it is already being done.
    pub fn confirm(&self, reason: &str, now: u64) -> Option<Confirmed> {
        let mut state = self.state();
        let generation = state.generation;
        let open = state.open.as_mut()?;
        let powers = open.powers.as_ref()?;
        let asking = open.asking.as_mut().filter(|asking| !asking.busy)?;
        let work = moderation(asking.step, powers, reason, now).map_or_else(
            || Work::Delete(open.person.messages.clone()),
            |moderation| match asking.step {
                ModerationStep::BanEverywhere | ModerationStep::UnbanEverywhere => {
                    Work::Everywhere(moderation, open.person.elsewhere.clone())
                }
                _ => Work::Moderate(moderation),
            },
        );
        asking.busy = true;
        asking.failure = None;
        let confirmed = Confirmed {
            generation,
            room: open.person.room.clone(),
            user: open.person.user.clone(),
            work,
        };
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
        Some(confirmed)
    }

    /// `event` was deleted for `confirmed`: trying again leaves it out.
    pub fn deleted(&self, confirmed: &Confirmed, event: &EventId) {
        let mut state = self.state();
        if state.generation != confirmed.generation {
            return;
        }
        let Some(open) = state.open.as_mut() else {
            return;
        };
        open.person.messages.retain(|kept| kept != event);
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
    }

    /// The step of `confirmed` was done in the room shown, and goes on in others.
    pub fn done_here(&self, confirmed: &Confirmed, moderation: &Moderation) {
        let mut state = self.state();
        if state.generation != confirmed.generation {
            return;
        }
        let Some(open) = state.open.as_mut() else {
            return;
        };
        let is_me = open.person.is_me;
        open.powers = open.powers.map(|powers| after(powers, is_me, moderation));
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
    }

    /// `confirmed` ended: the person's place changes, or the question says why it did not.
    pub fn ended(&self, confirmed: &Confirmed, failure: Option<RoomsFailure>) {
        let mut state = self.state();
        if state.generation != confirmed.generation {
            return;
        }
        let Some(open) = state.open.as_mut() else {
            return;
        };
        if failure.is_some() {
            if let Some(asking) = open.asking.as_mut() {
                asking.busy = false;
                asking.failure = failure;
            }
        } else {
            open.asking = None;
            let is_me = open.person.is_me;
            if let Work::Moderate(moderation) | Work::Everywhere(moderation, _) = &confirmed.work {
                open.powers = open.powers.map(|powers| after(powers, is_me, moderation));
            }
        }
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
    }

    /// The timeouts changed: `timeout_of` says who has one in which room.
    pub fn timed_out(&self, timeout_of: impl Fn(&RoomId, &UserId) -> Option<TimedOut>) {
        let mut state = self.state();
        let Some(open) = state.open.as_mut() else {
            return;
        };
        let timeout = timeout_of(&open.person.room, &open.person.user);
        if open.person.timeout == timeout {
            return;
        }
        if let Some(powers) = open.powers.as_mut() {
            match (&open.person.timeout, &timeout) {
                (_, Some(new)) => powers.level = new.lowered,
                (Some(over), None) if over.lowered == powers.level => {
                    *powers = before(powers, over);
                }
                _ => {}
            }
        }
        open.person.timeout = timeout;
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
    }

    /// Close the question, unless its step is being done.
    pub fn drop_question(&self) {
        let mut state = self.state();
        if state.busy() {
            return;
        }
        let Some(open) = state.open.as_mut() else {
            return;
        };
        if open.asking.take().is_none() {
            return;
        }
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
    }

    /// Forget the person if they were shown for `room`.
    pub fn close_room(&self, room: &RoomId) {
        let shows = self
            .state()
            .open
            .as_ref()
            .is_some_and(|open| open.person.room == *room);
        if shows {
            self.close();
        }
    }

    /// Forget the person.
    pub fn close(&self) {
        let mut state = self.state();
        if state.open.take().is_none() {
            return;
        }
        state.generation = state.generation.wrapping_add(1);
        drop(state);
        self.vm.publish(None);
    }
}

/// Whether offering `offered` offers `step`: a timeout goes with every length.
fn is_like(offered: ModerationStep, step: ModerationStep) -> bool {
    let timeouts = matches!(
        (offered, step),
        (ModerationStep::TimeOut(_), ModerationStep::TimeOut(_))
    );
    timeouts || offered == step
}

/// `powers` as they are without `timeout`.
fn before(powers: &MemberPowers, timeout: &TimedOut) -> MemberPowers {
    MemberPowers {
        level: timeout.before.unwrap_or(powers.default_level),
        ..*powers
    }
}

/// The power level of `role` in a room that gives everyone `default`.
pub const fn level_of(role: RoomRole, default: i64) -> i64 {
    match role {
        RoomRole::Admin => ADMIN,
        RoomRole::Moderator => MODERATOR,
        RoomRole::Member => default,
    }
}

const fn standing(powers: &MemberPowers) -> RoomStanding {
    match powers.standing {
        Standing::Invited => return RoomStanding::Invited,
        Standing::Banned => return RoomStanding::Banned,
        Standing::Away => return RoomStanding::Away,
        Standing::Joined => {}
    }
    if powers.level == i64::MAX {
        return RoomStanding::Creator;
    }
    if powers.level == powers.default_level {
        return RoomStanding::Role(RoomRole::Member);
    }
    match role(powers.level, powers.default_level) {
        Some(Role::Admin) => RoomStanding::Role(RoomRole::Admin),
        Some(Role::Moderator) => RoomStanding::Role(RoomRole::Moderator),
        Some(Role::Custom(_)) | None => RoomStanding::Level(powers.level),
    }
}

/// What the account may do about someone it has `powers` over.
fn steps(powers: &MemberPowers, is_me: bool) -> Vec<ModerationStep> {
    let mut steps = Vec::new();
    // A creator's power is not a level, so it cannot be changed.
    if powers.standing == Standing::Joined && powers.may_change_level && powers.level != i64::MAX {
        let mut levels = vec![powers.level];
        for role in RoomRole::ALL {
            let level = level_of(role, powers.default_level);
            // Nobody gives more power than they have, and two roles of one level are one.
            if level <= powers.own_level && !levels.contains(&level) {
                levels.push(level);
                steps.push(ModerationStep::SetRole(role));
            }
        }
    }
    if is_me {
        return steps;
    }
    if powers.standing == Standing::Joined
        && powers.may_change_level
        && powers.level < powers.own_level
    {
        steps.push(ModerationStep::TimeOut(TimeoutLength::Hour));
    }
    match powers.standing {
        Standing::Joined if powers.may_remove => steps.push(ModerationStep::Remove),
        Standing::Invited if powers.may_remove => steps.push(ModerationStep::TakeBackInvite),
        Standing::Banned if powers.may_unban => steps.push(ModerationStep::Unban),
        _ => {}
    }
    if powers.standing != Standing::Banned && powers.may_ban {
        steps.push(ModerationStep::Ban);
    }
    steps
}

fn warning(powers: &MemberPowers, is_me: bool, step: ModerationStep) -> Option<ModerationWarning> {
    let role = match step {
        ModerationStep::SetRole(role) => role,
        ModerationStep::DeleteMessages => return Some(ModerationWarning::LoadedMessages),
        ModerationStep::TimeOut(_) => return Some(ModerationWarning::EndsWithPhoton),
        _ => return None,
    };
    if is_me {
        return Some(ModerationWarning::OwnRole);
    }
    (level_of(role, powers.default_level) >= powers.own_level).then_some(ModerationWarning::Equals)
}

/// What `step` asks of the homeserver about the person's place; `None` when it leaves that as it
/// is. `now` is in milliseconds since the Unix epoch.
fn moderation(
    step: ModerationStep,
    powers: &MemberPowers,
    reason: &str,
    now: u64,
) -> Option<Moderation> {
    let reason = Some(reason.trim())
        .filter(|reason| !reason.is_empty())
        .map(ToOwned::to_owned);
    Some(match step {
        ModerationStep::SetRole(role) => Moderation::SetLevel(level_of(role, powers.default_level)),
        ModerationStep::TimeOut(length) => {
            let length = u64::try_from(length.duration().as_millis()).unwrap_or(u64::MAX);
            Moderation::TimeOut {
                until: now.saturating_add(length),
            }
        }
        ModerationStep::EndTimeout => Moderation::EndTimeout,
        ModerationStep::Remove => Moderation::Remove { reason },
        ModerationStep::TakeBackInvite => Moderation::Remove { reason: None },
        ModerationStep::Ban | ModerationStep::BanEverywhere => Moderation::Ban { reason },
        ModerationStep::Unban | ModerationStep::UnbanEverywhere => Moderation::Unban,
        ModerationStep::DeleteMessages => return None,
    })
}

/// `powers` once `moderation` is done.
const fn after(powers: MemberPowers, is_me: bool, moderation: &Moderation) -> MemberPowers {
    match moderation {
        Moderation::Remove { .. } | Moderation::Unban => MemberPowers {
            standing: Standing::Away,
            ..powers
        },
        Moderation::Ban { .. } => MemberPowers {
            standing: Standing::Banned,
            ..powers
        },
        // The list of timeouts tells it: see `ModerationShared::timed_out`.
        Moderation::TimeOut { .. } | Moderation::EndTimeout => powers,
        Moderation::SetLevel(level) if is_me => MemberPowers {
            level: *level,
            own_level: *level,
            // What the lower level still allows is not known here; opening the card again asks.
            may_change_level: false,
            ..powers
        },
        Moderation::SetLevel(level) => {
            let below = *level < powers.own_level;
            MemberPowers {
                level: *level,
                may_remove: powers.may_remove && below,
                may_ban: powers.may_ban && below,
                may_unban: powers.may_unban && below,
                may_change_level: powers.may_change_level && below,
                ..powers
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use ModerationStep::{
        Ban, BanEverywhere, Remove, SetRole, TakeBackInvite, Unban, UnbanEverywhere,
    };
    use RoomRole::{Admin, Member, Moderator};

    use super::*;

    const TIME_OUT: ModerationStep = ModerationStep::TimeOut(TimeoutLength::Hour);

    fn all(level: i64, own_level: i64) -> MemberPowers {
        MemberPowers {
            standing: Standing::Joined,
            level,
            own_level,
            default_level: 0,
            may_remove: true,
            may_ban: true,
            may_unban: true,
            may_change_level: true,
        }
    }

    fn none(level: i64) -> MemberPowers {
        MemberPowers {
            may_remove: false,
            may_ban: false,
            may_unban: false,
            may_change_level: false,
            ..all(level, 0)
        }
    }

    fn person(user: &str) -> Person {
        Person {
            room: RoomId::new("!a:example.org"),
            room_name: Arc::from("A"),
            user: UserId::new(user),
            is_me: false,
            messages: Vec::new(),
            elsewhere: Vec::new(),
            timeout: None,
        }
    }

    fn opened(shared: &ModerationShared, powers: MemberPowers) -> u64 {
        let generation = shared
            .open(person("@bob:example.org"))
            .unwrap_or_else(|| panic!("nobody opened"));
        shared.arrived(generation, powers);
        generation
    }

    fn vm(shared: &ModerationShared) -> ModerationVm {
        shared
            .vm()
            .snapshot()
            .as_ref()
            .clone()
            .unwrap_or_else(|| panic!("nobody is shown"))
    }

    fn confirmed(shared: &ModerationShared, step: ModerationStep, reason: &str) -> Confirmed {
        shared.ask(step);
        shared
            .confirm(reason, 0)
            .unwrap_or_else(|| panic!("{step:?} was not confirmed"))
    }

    #[test]
    fn the_steps_are_those_that_change_something_and_that_the_user_has_the_power_for() {
        let cases = [
            (
                all(0, 100),
                false,
                vec![SetRole(Admin), SetRole(Moderator), TIME_OUT, Remove, Ban],
            ),
            (
                all(20, 100),
                false,
                vec![
                    SetRole(Admin),
                    SetRole(Moderator),
                    SetRole(Member),
                    TIME_OUT,
                    Remove,
                    Ban,
                ],
            ),
            // Nobody gives more than they have.
            (all(0, 50), false, vec![SetRole(Moderator), TIME_OUT, Remove, Ban]),
            (none(0), false, vec![]),
            (all(100, 100), true, vec![SetRole(Moderator), SetRole(Member)]),
            (all(i64::MAX, i64::MAX), true, vec![]),
        ];
        for (powers, is_me, expected) in cases {
            assert_eq!(steps(&powers, is_me), expected, "{powers:?} {is_me}");
        }
    }

    #[test]
    fn the_steps_follow_where_the_person_stands() {
        let at = |standing| {
            steps(
                &MemberPowers {
                    standing,
                    ..all(0, 100)
                },
                false,
            )
        };
        assert_eq!(at(Standing::Invited), [TakeBackInvite, Ban]);
        assert_eq!(at(Standing::Banned), [Unban]);
        assert_eq!(at(Standing::Away), [Ban]);
    }

    #[test]
    fn roles_of_one_level_are_offered_once() {
        let powers = MemberPowers {
            default_level: 50,
            ..all(0, 100)
        };
        assert_eq!(
            steps(&powers, false),
            [SetRole(Admin), SetRole(Moderator), TIME_OUT, Remove, Ban]
        );
    }

    #[test]
    fn standing_names_the_role_or_the_level() {
        let cases = [
            (0, RoomStanding::Role(Member)),
            (20, RoomStanding::Level(20)),
            (-1, RoomStanding::Level(-1)),
            (50, RoomStanding::Role(Moderator)),
            (100, RoomStanding::Role(Admin)),
            (i64::MAX, RoomStanding::Creator),
        ];
        for (level, expected) in cases {
            assert_eq!(standing(&none(level)), expected, "{level}");
        }
    }

    #[test]
    fn only_a_role_change_that_cannot_be_undone_is_warned_about() {
        let admin = all(0, 100);
        assert_eq!(
            warning(&admin, false, SetRole(Admin)),
            Some(ModerationWarning::Equals)
        );
        assert_eq!(warning(&admin, false, SetRole(Moderator)), None);
        assert_eq!(warning(&admin, false, Ban), None);
        assert_eq!(
            warning(&all(100, 100), true, SetRole(Member)),
            Some(ModerationWarning::OwnRole)
        );
        assert_eq!(warning(&all(0, i64::MAX), false, SetRole(Admin)), None);
    }

    #[test]
    fn nobody_is_shown_until_their_place_is_known_and_a_replaced_answer_is_dropped() {
        let shared = ModerationShared::new();
        let first = shared.open(person("@bob:example.org"));
        assert!(shared.vm().snapshot().is_none());
        let second = shared.open(person("@carol:example.org"));
        shared.arrived(first.unwrap_or_default(), all(0, 100));
        assert!(shared.vm().snapshot().is_none(), "Bob's answer was used");
        shared.arrived(second.unwrap_or_default(), all(0, 100));
        assert_eq!(vm(&shared).user.as_str(), "@carol:example.org");
        shared.close();
        shared.arrived(second.unwrap_or_default(), all(0, 100));
        assert!(shared.vm().snapshot().is_none(), "a closed person came back");
    }

    #[test]
    fn a_step_that_is_not_on_offer_is_not_asked_about() {
        let shared = ModerationShared::new();
        opened(&shared, none(0));
        shared.ask(Ban);
        assert_eq!(vm(&shared).asking, None);
        assert!(shared.confirm("", 0).is_none());
    }

    #[test]
    fn the_whole_space_is_offered_beside_the_room_when_there_is_more_of_it() {
        let shared = ModerationShared::new();
        let elsewhere = vec![RoomId::new("!b:example.org")];
        let bob = Person {
            elsewhere: elsewhere.clone(),
            ..person("@bob:example.org")
        };
        let generation = shared.open(bob).unwrap_or_default();
        shared.arrived(generation, all(100, 100));
        let steps = vm(&shared).steps;
        assert!(steps.ends_with(&[Remove, Ban, BanEverywhere]), "{steps:?}");
        let ban = confirmed(&shared, BanEverywhere, "spam");
        let reason = Some("spam".to_owned());
        assert_eq!(
            ban.work,
            Work::Everywhere(Moderation::Ban { reason }, elsewhere)
        );
        shared.ended(&ban, None);
        assert_eq!(*vm(&shared).steps, [Unban, UnbanEverywhere]);
    }

    #[test]
    fn a_reason_is_trimmed_and_a_blank_one_left_out() {
        let shared = ModerationShared::new();
        opened(&shared, all(0, 100));
        let spam = confirmed(&shared, Ban, "  spam ");
        let reason = Some("spam".to_owned());
        assert_eq!(spam.work, Work::Moderate(Moderation::Ban { reason }));
        shared.ended(&spam, Some(RoomsFailure::SessionEnded));
        let blank = shared.confirm("  ", 0).unwrap_or_else(|| panic!("no retry"));
        assert_eq!(blank.work, Work::Moderate(Moderation::Ban { reason: None }));
    }

    #[test]
    fn a_step_being_done_holds_the_question_until_it_ends() {
        let shared = ModerationShared::new();
        opened(&shared, all(0, 100));
        let ban = confirmed(&shared, Ban, "");
        assert!(shared.confirm("", 0).is_none(), "a second yes banned twice");
        shared.drop_question();
        shared.ask(Remove);
        assert!(shared.open(person("@carol:example.org")).is_none());
        assert_eq!(vm(&shared).asking.map(|asking| asking.step), Some(Ban));

        shared.ended(&ban, Some(RoomsFailure::SessionEnded));
        let asking = vm(&shared).asking;
        assert_eq!(
            asking.and_then(|asking| asking.failure),
            Some(RoomsFailure::SessionEnded)
        );
        shared.drop_question();
        assert_eq!(vm(&shared).asking, None);
    }

    #[test]
    fn each_step_changes_where_the_person_stands_at_once() {
        let shared = ModerationShared::new();
        opened(&shared, all(0, 100));
        let step = confirmed(&shared, SetRole(Moderator), "");
        shared.ended(&step, None);
        assert_eq!(vm(&shared).standing, RoomStanding::Role(Moderator));
        assert_eq!(vm(&shared).asking, None);
        let step = confirmed(&shared, Ban, "");
        shared.ended(&step, None);
        assert_eq!(vm(&shared).standing, RoomStanding::Banned);
        let step = confirmed(&shared, Unban, "");
        shared.ended(&step, None);
        assert_eq!(vm(&shared).standing, RoomStanding::Away);
    }

    #[test]
    fn an_equal_is_out_of_reach_once_made_one() {
        let shared = ModerationShared::new();
        opened(&shared, all(0, 100));
        let step = confirmed(&shared, SetRole(Admin), "");
        shared.ended(&step, None);
        assert!(vm(&shared).steps.is_empty());
    }

    #[test]
    fn a_step_that_ends_for_someone_closed_changes_nobody() {
        let shared = ModerationShared::new();
        opened(&shared, all(0, 100));
        let ban = confirmed(&shared, Ban, "");
        shared.close();
        opened(&shared, all(0, 100));
        shared.ended(&ban, None);
        assert_eq!(vm(&shared).standing, RoomStanding::Role(Member));
    }

    #[test]
    fn a_timeout_of_any_length_shows_until_when_and_gives_the_role_back() {
        let shared = ModerationShared::new();
        opened(&shared, all(50, 100));
        shared.ask(ModerationStep::TimeOut(TimeoutLength::Day));
        let asked = shared.confirm("", 1000).unwrap_or_else(|| panic!("not asked"));
        let until = 1000 + 24 * 60 * 60 * 1000;
        assert_eq!(asked.work, Work::Moderate(Moderation::TimeOut { until }));

        let timeout = TimedOut {
            until: Arc::from("Friday"),
            lowered: -1,
            before: Some(50),
        };
        shared.timed_out(|_, _| Some(timeout.clone()));
        shared.ended(&asked, None);
        let shown = vm(&shared);
        assert_eq!(shown.timed_out.as_deref(), Some("Friday"));
        assert_eq!(shown.standing, RoomStanding::Role(Moderator));
        assert_eq!(*shown.steps, [ModerationStep::EndTimeout, TIME_OUT, Remove, Ban]);

        shared.timed_out(|_, _| None);
        let shown = vm(&shared);
        assert_eq!(shown.timed_out, None);
        assert_eq!(shown.standing, RoomStanding::Role(Moderator));
        assert!(shown.steps.contains(&SetRole(Admin)));
    }

    #[test]
    fn a_timeout_someone_else_ended_is_not_shown() {
        let shared = ModerationShared::new();
        let timeout = TimedOut {
            until: Arc::from("Friday"),
            lowered: -1,
            before: None,
        };
        let timed_out = Person {
            timeout: Some(timeout),
            ..person("@bob:example.org")
        };
        let generation = shared.open(timed_out).unwrap_or_default();
        shared.arrived(generation, all(0, 100));
        assert_eq!(vm(&shared).timed_out, None);
        assert!(vm(&shared).steps.contains(&SetRole(Admin)));
    }
}
