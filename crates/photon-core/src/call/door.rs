//! Who is let into a locked call (spec 021 B27).
//!
//! Someone who is not let in counts as not in the call, for this device: it keeps its key from
//! them, does not play them, and shows them as waiting. Someone this user waits on is treated
//! the same way from the other side.

use std::collections::BTreeSet;

use photon_matrixrtc::call_lock::{CallLock, open_content};
use serde_json::Value;

use super::participants::Joined;

/// How another device in the call stands to this one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Door {
    /// The call is not locked.
    #[default]
    Open,
    /// It is locked, and both are let in.
    Inside,
    /// They wait to be let in.
    Waits,
    /// This user waits to be let in.
    HeldOut,
}

impl Door {
    /// How `other` stands to `own`, both user ids, while `lock` holds.
    #[must_use]
    pub fn between(lock: Option<&CallLock>, own: &str, other: &str) -> Self {
        match lock {
            None => Self::Open,
            Some(lock) if !lock.admits(own) => Self::HeldOut,
            Some(lock) if !lock.admits(other) => Self::Waits,
            Some(_) => Self::Inside,
        }
    }

    /// Whether the two may hear and see each other.
    #[must_use]
    pub const fn lets_through(self) -> bool {
        matches!(self, Self::Open | Self::Inside)
    }
}

/// The lock of the running call, as this device sees it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DoorState {
    pub locked: bool,
    /// This user waits to be let in.
    pub held_out: bool,
    /// Who else waits: user ids, sorted.
    pub waiting: Vec<String>,
    /// The last change this user asked for was not made.
    pub refused: bool,
}

impl DoorState {
    /// The state while `lock` holds, for `own` with the `others` in the call.
    #[must_use]
    pub fn of(lock: Option<&CallLock>, own: &str, others: &[Joined]) -> Self {
        let Some(lock) = lock else {
            return Self::default();
        };
        let waiting: BTreeSet<&String> = others
            .iter()
            .map(|join| &join.participant.user_id)
            .filter(|user| *user != own && !lock.admits(user))
            .collect();
        Self {
            locked: true,
            held_out: !lock.admits(own),
            waiting: waiting.into_iter().cloned().collect(),
            refused: false,
        }
    }
}

/// Somebody in the call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Present {
    pub user_id: String,
    /// When they joined, unless their membership does not say.
    pub at_ms: Option<u64>,
}

/// What a user may do with the lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DoorChange {
    /// Let nobody else in by themselves.
    Lock,
    /// Let everybody in.
    Unlock,
    /// Let this user in, by id.
    LetIn(String),
}

/// The content that makes `change`, with `lock` holding now and `present` in the call, this
/// user too. `None` when there is nothing to change.
#[must_use]
pub fn changed_content(
    change: DoorChange,
    lock: Option<&CallLock>,
    present: &[Present],
) -> Option<Value> {
    let admitted = match (change, lock) {
        (DoorChange::Unlock, Some(_)) => return Some(open_content()),
        (DoorChange::Lock, None) => present.iter().map(|join| join.user_id.clone()).collect(),
        (DoorChange::LetIn(user), Some(lock)) if !lock.admits(&user) => {
            let mut admitted = lock.admitted().clone();
            admitted.insert(user);
            admitted
        }
        _ => return None,
    };
    let joins = present
        .iter()
        .filter(|join| admitted.contains(&join.user_id))
        .filter_map(|join| join.at_ms)
        .collect();
    Some(CallLock::new(admitted, joins).to_content())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    const AMY: &str = "@amy:x";
    const BOB: &str = "@bob:x";
    const CAT: &str = "@cat:x";

    fn at(user: &str, at_ms: u64) -> Present {
        Present {
            user_id: user.to_owned(),
            at_ms: Some(at_ms),
        }
    }

    fn present() -> Vec<Present> {
        vec![at(AMY, 7), at(BOB, 9)]
    }

    fn lock_after(change: DoorChange, lock: Option<&CallLock>, at: &[Present]) -> CallLock {
        let content = changed_content(change, lock, at).expect("a change");
        CallLock::of(&content).expect("a lock")
    }

    #[test]
    fn locking_lets_in_whoever_is_there_and_nobody_after() {
        let lock = lock_after(DoorChange::Lock, None, &present());
        assert_eq!(Door::between(Some(&lock), AMY, BOB), Door::Inside);
        assert_eq!(Door::between(Some(&lock), AMY, CAT), Door::Waits);
        assert_eq!(Door::between(Some(&lock), CAT, AMY), Door::HeldOut);
        assert_eq!(Door::between(None, AMY, CAT), Door::Open);
    }

    #[test]
    fn someone_let_in_keeps_the_lock_going_when_the_others_leave() {
        let lock = lock_after(DoorChange::Lock, None, &present());
        let mut now = present();
        now.push(at(CAT, 11));
        let let_in = lock_after(DoorChange::LetIn(CAT.to_owned()), Some(&lock), &now);
        assert_eq!(Door::between(Some(&let_in), AMY, CAT), Door::Inside);
        assert!(!lock.is_about(&[11].into()));
        assert!(let_in.is_about(&[11].into()));
    }

    #[test]
    fn a_change_that_changes_nothing_is_not_sent() {
        let lock = lock_after(DoorChange::Lock, None, &present());
        assert_eq!(changed_content(DoorChange::Lock, Some(&lock), &present()), None);
        let bob = DoorChange::LetIn(BOB.to_owned());
        assert_eq!(changed_content(bob.clone(), Some(&lock), &present()), None);
        assert_eq!(changed_content(bob, None, &present()), None);
        assert_eq!(changed_content(DoorChange::Unlock, None, &present()), None);
        let opened = changed_content(DoorChange::Unlock, Some(&lock), &present());
        assert_eq!(CallLock::of(&opened.expect("a change")), None);
    }
}
