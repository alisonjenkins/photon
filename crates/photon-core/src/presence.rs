//! One's own presence, served through `ProfilesApi` (spec 018 US4).
//!
//! The user picks a [`PresenceChoice`]; while it is online, going idle shows as away. Each
//! change that alters what others should see bumps a generation and is sent once; an answer
//! meant for an older change is dropped. Do Not Disturb silences Photon's sounds and pop-ups
//! whether or not the server can show it to others.

use std::sync::{Mutex, MutexGuard, PoisonError};

use elementium_client::OwnPresence;
use photon_api::Observable;
use photon_api::profiles::{MyPresenceVm, PresenceChoice};

use crate::request_ui_wake;

/// What others should see for `choice`, `idle` or not.
#[must_use]
pub const fn wanted(choice: PresenceChoice, idle: bool) -> OwnPresence {
    match choice {
        PresenceChoice::Online if idle => OwnPresence::Unavailable,
        PresenceChoice::Online => OwnPresence::Online,
        PresenceChoice::Away => OwnPresence::Unavailable,
        PresenceChoice::DoNotDisturb => OwnPresence::Busy,
        PresenceChoice::Invisible => OwnPresence::Offline,
    }
}

/// A presence to send, and the change it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Send {
    pub generation: u64,
    pub presence: OwnPresence,
}

/// One's own presence.
#[derive(Debug)]
pub struct PresenceShared {
    vm: Observable<MyPresenceVm>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    vm: MyPresenceVm,
    generation: u64,
    /// What the last change asked others to see.
    asked: Option<OwnPresence>,
}

impl Default for PresenceShared {
    fn default() -> Self {
        Self::new()
    }
}

impl PresenceShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(MyPresenceVm::default(), request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<MyPresenceVm> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What to publish, and what others should now see unless they already see it.
    fn changed(state: &mut State) -> (MyPresenceVm, Option<Send>) {
        let presence = wanted(state.vm.choice, state.vm.idle);
        let send = (state.asked != Some(presence)).then(|| {
            state.generation = state.generation.wrapping_add(1);
            state.asked = Some(presence);
            state.vm.saving = true;
            state.vm.failure = None;
            Send {
                generation: state.generation,
                presence,
            }
        });
        (state.vm.clone(), send)
    }

    /// The user picked `choice`.
    pub fn choose(&self, choice: PresenceChoice) -> Option<Send> {
        let (vm, send) = {
            let mut state = self.state();
            state.vm.choice = choice;
            if choice != PresenceChoice::DoNotDisturb {
                state.vm.busy_unsupported = false;
            }
            let changed = Self::changed(&mut state);
            drop(state);
            changed
        };
        self.vm.publish(vm);
        send
    }

    /// The user went idle, or came back.
    pub fn idle(&self, idle: bool) -> Option<Send> {
        let (vm, send) = {
            let mut state = self.state();
            if state.vm.idle == idle {
                return None;
            }
            state.vm.idle = idle;
            let changed = Self::changed(&mut state);
            drop(state);
            changed
        };
        self.vm.publish(vm);
        send
    }

    /// The server answered the change `generation`: `Ok` with what was sent, or why not.
    pub fn answered(&self, generation: u64, answer: Result<OwnPresence, String>) {
        let mut state = self.state();
        if generation != state.generation {
            tracing::debug!(generation, "presence answer for an older change dropped");
            return;
        }
        state.vm.saving = false;
        match answer {
            Ok(sent) => {
                state.vm.busy_unsupported =
                    state.vm.choice == PresenceChoice::DoNotDisturb && sent != OwnPresence::Busy;
            }
            Err(reason) => {
                // Send it again on the next change, as the server may not have it.
                state.asked = None;
                state.vm.failure = Some(reason);
            }
        }
        self.vm.publish(state.vm.clone());
    }

    /// Signed out: back to online, nothing sent.
    pub fn reset(&self) {
        let mut state = self.state();
        state.vm = MyPresenceVm::default();
        state.asked = None;
        state.generation = state.generation.wrapping_add(1);
        self.vm.publish(state.vm.clone());
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a test fails loudly")]
mod tests {
    use super::*;

    #[test]
    fn idle_shows_as_away_only_while_online() {
        assert_eq!(
            wanted(PresenceChoice::Online, true),
            OwnPresence::Unavailable
        );
        assert_eq!(wanted(PresenceChoice::Online, false), OwnPresence::Online);
        assert_eq!(
            wanted(PresenceChoice::DoNotDisturb, true),
            OwnPresence::Busy
        );
        assert_eq!(
            wanted(PresenceChoice::Invisible, false),
            OwnPresence::Offline
        );
    }

    #[test]
    fn a_change_is_sent_once_and_idle_away_sends_nothing() {
        let presence = PresenceShared::new();
        let first = presence.choose(PresenceChoice::Away);
        assert_eq!(
            first.map(|send| send.presence),
            Some(OwnPresence::Unavailable)
        );
        assert!(presence.vm().snapshot().saving);
        assert_eq!(
            presence.idle(true),
            None,
            "away and idle look the same to others"
        );
        assert!(presence.vm().snapshot().idle);
        assert_eq!(presence.choose(PresenceChoice::Away), None);
    }

    #[test]
    fn an_older_answer_is_dropped_and_busy_without_the_server_says_so() {
        let presence = PresenceShared::new();
        let old = presence.choose(PresenceChoice::Away).expect("sent");
        let dnd = presence.choose(PresenceChoice::DoNotDisturb).expect("sent");
        presence.answered(old.generation, Ok(OwnPresence::Unavailable));
        assert!(presence.vm().snapshot().saving);
        presence.answered(dnd.generation, Ok(OwnPresence::Online));
        let vm = presence.vm().snapshot();
        assert!(!vm.saving);
        assert!(vm.busy_unsupported);
        assert!(vm.do_not_disturb());
    }

    #[test]
    fn a_failed_change_says_why_and_is_sent_again_next_time() {
        let presence = PresenceShared::new();
        let send = presence.choose(PresenceChoice::Invisible).expect("sent");
        presence.answered(send.generation, Err("offline".to_owned()));
        assert_eq!(presence.vm().snapshot().failure.as_deref(), Some("offline"));
        assert!(presence.choose(PresenceChoice::Invisible).is_some());
    }
}
