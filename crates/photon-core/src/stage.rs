//! The stage of the running call (spec 021 B24): what the room says of it, and what this user
//! asked for since.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use futures_util::future::AbortHandle;
use futures_util::future::AbortRegistration;
use photon_api::Observable;
use photon_api::UserId;
use photon_api::stage::StageVm;
use photon_client::CallStage;
use crate::request_ui_wake;

use crate::call::stage::Speakers;

/// The stage of the running call.
pub struct StageShared {
    vm: Observable<StageVm>,
    held: Mutex<Held>,
    /// Held while a change is on its way, so that they reach the room in the order asked.
    sending: Arc<futures_util::lock::Mutex<()>>,
}

#[derive(Default)]
struct Held {
    /// This account, while a call runs.
    me: Option<String>,
    /// As last asked for, or as the room says.
    stage: CallStage,
    /// As the room last said.
    said: CallStage,
    /// Stops hearing of the stage.
    follows: Option<AbortHandle>,
    /// Counts the calls, so that what was asked for in one is not sent in the next.
    call: u64,
}

impl Held {
    fn vm(&self) -> StageVm {
        let Some(me) = &self.me else {
            return StageVm::default();
        };
        let ids =
            |people: &BTreeSet<String>| people.iter().map(|id| UserId::new(id.as_str())).collect();
        StageVm {
            on: self.stage.on,
            hosting: self.stage.hosts.contains(me),
            listening: !self.stage.hears(me),
            invited: ids(&self.stage.invited),
            hosts: ids(&self.stage.hosts),
        }
    }

    fn set_on(&mut self, on: bool) {
        self.stage.on = on;
        self.stage.invited.clear();
    }

    fn let_speak(&mut self, user: &str, on: bool) {
        if on {
            self.stage.invited.insert(user.to_owned());
        } else {
            self.stage.invited.remove(user);
        }
    }
}

impl Default for StageShared {
    fn default() -> Self {
        Self {
            vm: Observable::new(StageVm::default(), request_ui_wake),
            held: Mutex::default(),
            sending: Arc::default(),
        }
    }
}

impl std::fmt::Debug for StageShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StageShared")
            .field("vm", &self.vm)
            .finish_non_exhaustive()
    }
}

impl StageShared {
    pub const fn vm(&self) -> &Observable<StageVm> {
        &self.vm
    }

    pub const fn sending(&self) -> &Arc<futures_util::lock::Mutex<()>> {
        &self.sending
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `me` is in a call now. What hears of its stage runs under what this returns.
    pub fn begin(&self, me: &str) -> AbortRegistration {
        self.over();
        let (handle, registration) = AbortHandle::new_pair();
        self.change(|held| {
            held.me = Some(me.to_owned());
            held.follows = Some(handle);
        });
        registration
    }

    /// The call is over, and its stage with it.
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
        self.publish();
    }

    /// The room says this of its stage. Whether that lets this user speak.
    pub fn heard(&self, stage: CallStage) -> bool {
        let listened = self.vm.snapshot().listening;
        self.change(|held| {
            held.said = stage.clone();
            held.stage = stage;
        });
        listened && !self.vm.snapshot().listening
    }

    /// Who is heard, as the room last said.
    pub fn speakers(&self) -> Speakers {
        let said = self.held().said.clone();
        if said.on {
            Speakers::only(said.invited.union(&said.hosts).cloned().collect())
        } else {
            Speakers::default()
        }
    }

    /// The number of the call that runs now, or of none after the last one.
    pub fn call(&self) -> u64 {
        self.held().call
    }

    /// Show the stage as asked for, before the room says so.
    pub fn ask_stage(&self, on: bool) {
        self.change(|held| held.set_on(on));
    }

    /// Show `user` as asked for, before the room says so.
    pub fn ask_speaker(&self, user: &UserId, on: bool) {
        self.change(|held| held.let_speak(user.as_str(), on));
    }

    /// What was asked for did not reach the room: show what the room says.
    pub fn not_sent(&self) {
        self.change(|held| held.stage = held.said.clone());
    }

    /// Whom the stage lets speak by name, as last asked for; `None` without a stage.
    pub fn invited(&self) -> Option<BTreeSet<String>> {
        let held = self.held();
        held.stage.on.then(|| held.stage.invited.clone())
    }

    fn change(&self, change: impl FnOnce(&mut Held)) {
        change(&mut self.held());
        self.publish();
    }

    fn publish(&self) {
        let vm = self.held().vm();
        if *self.vm.snapshot() != vm {
            self.vm.publish(vm);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stage(invited: &[&str]) -> CallStage {
        let people = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        CallStage {
            on: true,
            invited: people(invited),
            hosts: people(&["@gm:x"]),
        }
    }

    #[test]
    fn a_listener_is_told_once_they_may_speak() {
        let shared = StageShared::default();
        let _follows = shared.begin("@bob:x");
        assert!(!shared.vm().snapshot().listening);
        let lets = shared.heard(stage(&[]));
        let speakers = shared.speakers();
        assert!(shared.vm().snapshot().listening && !lets);
        assert!(speakers.hears("@gm:x") && !speakers.hears("@bob:x"));
        let lets = shared.heard(stage(&["@bob:x"]));
        let speakers = shared.speakers();
        assert!(lets && speakers.hears("@bob:x"));
        assert!(!shared.heard(stage(&["@bob:x"])), "nothing new");
    }

    #[test]
    fn a_stage_ends_with_its_call() {
        let shared = StageShared::default();
        let _follows = shared.begin("@gm:x");
        shared.heard(stage(&[]));
        assert!(shared.vm().snapshot().hosting);
        shared.over();
        assert_eq!(*shared.vm().snapshot(), StageVm::default());
    }

    #[test]
    fn a_new_stage_lets_nobody_speak_from_the_one_before() {
        let shared = StageShared::default();
        let _follows = shared.begin("@gm:x");
        shared.heard(stage(&["@bob:x"]));
        shared.ask_stage(false);
        assert_eq!(shared.invited(), None);
        shared.ask_stage(true);
        assert_eq!(shared.invited(), Some(BTreeSet::new()));
        shared.ask_speaker(&UserId::new("@cat:x"), true);
        assert_eq!(shared.invited().unwrap_or_default().len(), 1);
        shared.not_sent();
        assert_eq!(shared.vm().snapshot().invited, [UserId::new("@bob:x")]);
    }
}
