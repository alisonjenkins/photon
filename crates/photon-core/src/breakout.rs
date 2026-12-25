//! The breakout rooms of the running call (spec 021 B25): what the room says of them, what this
//! user asked for since, and their end.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::time::Duration;

use futures_util::future::AbortHandle;
use futures_util::future::AbortRegistration;
use photon_api::Observable;
use photon_api::UserId;
use photon_api::breakout::BreakoutVm;
use photon_client::CallGroups;

use crate::call::stage::Within;
use crate::request_ui_wake;

const MINUTE_MS: u64 = 60_000;

/// The groups of the running call.
pub struct BreakoutShared {
    vm: Observable<BreakoutVm>,
    held: Mutex<Held>,
    /// Held while a change is on its way, so that they reach the room in the order asked.
    sending: Arc<futures_util::lock::Mutex<()>>,
}

#[derive(Default)]
struct Held {
    /// This account, while a call runs.
    me: Option<String>,
    /// As last asked for, or as the room says.
    groups: CallGroups,
    /// As the room last said.
    said: CallGroups,
    hosting: bool,
    /// Stops hearing of the groups.
    follows: Option<AbortHandle>,
    /// Counts the calls, so that what was asked for in one is not sent in the next.
    call: u64,
}

impl Held {
    /// The groups at `now`: none any more once their time is over.
    fn at(&self, now: u64) -> &[Vec<String>] {
        if self.groups.ends_ms.is_some_and(|end| end <= now) {
            &[]
        } else {
            &self.groups.groups
        }
    }

    fn mine(&self, now: u64) -> Option<usize> {
        let me = self.me.as_ref()?;
        self.at(now).iter().position(|group| group.contains(me))
    }

    fn vm(&self, now: u64) -> BreakoutVm {
        if self.me.is_none() {
            return BreakoutVm::default();
        }
        let groups = self.at(now);
        let ids = |group: &Vec<String>| group.iter().map(|id| UserId::new(id.as_str())).collect();
        let left = self.groups.ends_ms.filter(|_| !groups.is_empty());
        BreakoutVm {
            groups: groups.iter().map(ids).collect(),
            mine: self.mine(now),
            hosting: self.hosting,
            minutes_left: left.map(|end| end.saturating_sub(now).div_ceil(MINUTE_MS)),
        }
    }

    fn within(&self, now: u64) -> Within {
        let groups = self.at(now);
        let mine = self.mine(now).and_then(|mine| groups.get(mine));
        mine.map_or_else(
            || Within::AllBut(groups.iter().flatten().cloned().collect()),
            |mine| Within::These(mine.iter().cloned().collect()),
        )
    }

    fn move_to(&mut self, user: &str, group: Option<usize>) {
        for people in &mut self.groups.groups {
            people.retain(|other| other != user);
        }
        if let Some(people) = group.and_then(|group| self.groups.groups.get_mut(group)) {
            people.push(user.to_owned());
        }
    }
}

impl Default for BreakoutShared {
    fn default() -> Self {
        Self {
            vm: Observable::new(BreakoutVm::default(), request_ui_wake),
            held: Mutex::default(),
            sending: Arc::default(),
        }
    }
}

impl std::fmt::Debug for BreakoutShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BreakoutShared")
            .field("vm", &self.vm)
            .finish_non_exhaustive()
    }
}

impl BreakoutShared {
    pub const fn vm(&self) -> &Observable<BreakoutVm> {
        &self.vm
    }

    pub const fn sending(&self) -> &Arc<futures_util::lock::Mutex<()>> {
        &self.sending
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `me` is in a call now. What hears of its groups runs under what this returns.
    pub fn begin(&self, me: &str) -> AbortRegistration {
        self.over();
        let (handle, registration) = AbortHandle::new_pair();
        let mut held = self.held();
        held.me = Some(me.to_owned());
        held.follows = Some(handle);
        drop(held);
        registration
    }

    /// The call is over, and its groups with it.
    pub fn over(&self) {
        let mut held = self.held();
        let next = Held {
            call: held.call.wrapping_add(1),
            ..Held::default()
        };
        let before = std::mem::replace(&mut *held, next);
        drop(held);
        if let Some(follows) = before.follows {
            follows.abort();
        }
        self.show(0);
    }

    /// The room says these are the groups.
    pub fn heard(&self, groups: CallGroups, now: u64) {
        let mut held = self.held();
        held.said = groups.clone();
        held.groups = groups;
        drop(held);
        self.show(now);
    }

    /// Whether this user may change the groups.
    pub fn hosts(&self, hosting: bool, now: u64) {
        self.held().hosting = hosting;
        self.show(now);
    }

    /// Show the groups as asked for, before the room says so.
    pub fn ask(&self, groups: CallGroups, now: u64) {
        self.held().groups = groups;
        self.show(now);
    }

    /// Show `user` in `group` as asked for, before the room says so.
    pub fn ask_move(&self, user: &UserId, group: Option<usize>, now: u64) {
        self.held().move_to(user.as_str(), group);
        self.show(now);
    }

    /// What was asked for did not reach the room: show what the room says.
    pub fn not_sent(&self, now: u64) {
        let mut held = self.held();
        held.groups = held.said.clone();
        drop(held);
        self.show(now);
    }

    /// The groups as last asked for.
    pub fn asked(&self) -> CallGroups {
        self.held().groups.clone()
    }

    /// The number of the call that runs now, or of none after the last one.
    pub fn call(&self) -> u64 {
        self.held().call
    }

    /// Whom this user hears at `now`.
    pub fn within(&self, now: u64) -> Within {
        self.held().within(now)
    }

    /// How long until what shows at `now` changes by itself; `None` when it does not.
    pub fn next_change(&self, now: u64) -> Option<Duration> {
        let held = self.held();
        let end = held.groups.ends_ms.filter(|_| !held.at(now).is_empty());
        drop(held);
        let left = end?.saturating_sub(now);
        let part = left.checked_rem(MINUTE_MS).unwrap_or_default();
        Some(Duration::from_millis(if part == 0 {
            MINUTE_MS
        } else {
            part
        }))
    }

    /// Show the groups as they are at `now`.
    pub fn show(&self, now: u64) {
        let vm = self.held().vm(now);
        if *self.vm.snapshot() != vm {
            self.vm.publish(vm);
        }
    }
}

/// `people` in `groups` groups as alike in size as can be, in the order of their `draws`.
pub fn dealt(people: Vec<String>, draws: &[u64], groups: usize) -> Vec<Vec<String>> {
    let mut shuffled: Vec<_> = draws
        .iter()
        .copied()
        .chain(std::iter::repeat(0))
        .zip(people)
        .collect();
    shuffled.sort();
    let mut dealt = vec![Vec::new(); groups];
    for (at, (_, person)) in shuffled.into_iter().enumerate() {
        let group = at.checked_rem(groups).and_then(|at| dealt.get_mut(at));
        if let Some(group) = group {
            group.push(person);
        }
    }
    dealt
}

#[cfg(test)]
mod tests {
    use super::*;

    fn people(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn split(ends_ms: Option<u64>) -> CallGroups {
        CallGroups {
            groups: vec![people(&["@amy:x", "@bob:x"]), people(&["@cat:x"])],
            ends_ms,
        }
    }

    #[test]
    fn each_group_hears_its_own_and_the_main_room_the_rest() {
        let shared = BreakoutShared::default();
        let _follows = shared.begin("@amy:x");
        shared.heard(split(None), 0);
        assert_eq!(shared.vm().snapshot().mine, Some(0));
        let heard = shared.within(0);
        assert!(heard.holds("@amy:x") && heard.holds("@bob:x"));
        assert!(!heard.holds("@cat:x") && !heard.holds("@gm:x"));

        shared.ask_move(&UserId::new("@amy:x"), None, 0);
        let heard = shared.within(0);
        assert!(heard.holds("@amy:x") && heard.holds("@gm:x"));
        assert!(!heard.holds("@bob:x"));
        shared.not_sent(0);
        assert_eq!(shared.vm().snapshot().mine, Some(0));
    }

    #[test]
    fn everybody_comes_back_when_the_time_is_over() {
        let shared = BreakoutShared::default();
        let _follows = shared.begin("@amy:x");
        let end = 2 * MINUTE_MS + 1_000;
        shared.heard(split(Some(end)), 0);
        assert_eq!(shared.vm().snapshot().minutes_left, Some(3));
        assert_eq!(shared.next_change(0), Some(Duration::from_secs(1)));
        shared.show(1_000);
        assert_eq!(shared.vm().snapshot().minutes_left, Some(2));
        assert_eq!(shared.next_change(1_000), Some(Duration::from_mins(1)));
        shared.show(end);
        assert!(!shared.vm().snapshot().split());
        assert!(shared.within(end).holds("@cat:x"));
        assert_eq!(shared.next_change(end), None);
    }

    #[test]
    fn groups_are_dealt_evenly_in_the_order_drawn() {
        let dealt = dealt(people(&["a", "b", "c", "d", "e"]), &[5, 4, 3, 2, 1], 2);
        assert_eq!(dealt, [people(&["e", "c", "a"]), people(&["d", "b"])]);
        assert_eq!(
            super::dealt(people(&["a"]), &[1], 3),
            [people(&["a"]), vec![], vec![]]
        );
    }
}
