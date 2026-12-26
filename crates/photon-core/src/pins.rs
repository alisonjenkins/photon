//! The pinned messages of the room on screen, served through `PinsApi`.
//!
//! Following another room bumps a generation, so an answer for the room before is dropped, and
//! aborts its wait for a change.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use futures_util::future::AbortHandle;
use futures_util::future::AbortRegistration;
use photon_api::EventId;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::pins::PinnedRow;
use photon_api::pins::PinnedVm;
use photon_api::pins::UNREADABLE_PIN;
use photon_client::PinnedMessage;
use photon_client::Pins;
use photon_text::tr;

use crate::client_port::ClientPortError;
use crate::present::doubt_about;
use crate::present::preview;
use crate::request_ui_wake;

/// How much of a pinned message the banner is given, in characters.
const PIN_CHARS: usize = 120;

/// The pinned messages of the room followed.
#[derive(Debug)]
pub struct PinsShared {
    vm: Observable<Option<PinnedVm>>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    generation: u64,
    room: Option<RoomId>,
    /// What was last read, which the next change differs from.
    read: Option<Pins>,
    /// Stops the read or the wait that runs.
    following: Option<AbortHandle>,
}

/// A read of a room's pins, or a wait for the next change to them.
pub struct Follow {
    pub generation: u64,
    pub known: Option<Pins>,
    pub stop: AbortRegistration,
}

impl PinsShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<PinnedVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Follow `room`. `None` while it is followed.
    pub fn follow(&self, room: &RoomId) -> Option<Follow> {
        let mut state = self.state();
        let moved = state.room.as_ref() != Some(room);
        if moved {
            state.leave();
            state.room = Some(room.clone());
        } else if state.following.is_some() {
            return None;
        }
        let (handle, stop) = AbortHandle::new_pair();
        state.following = Some(handle);
        let follow = Follow {
            generation: state.generation,
            known: state.read.clone(),
            stop,
        };
        drop(state);
        if moved {
            self.clear();
        }
        Some(follow)
    }

    /// The pins followed as `generation` were read, or could not be. Whether to go on.
    pub fn arrived(&self, generation: u64, answer: Result<Pins, ClientPortError>) -> bool {
        let mut state = self.state();
        if state.generation != generation {
            return false;
        }
        state.following = None;
        let (Some(room), pins) = (state.room.clone(), answer) else {
            return false;
        };
        let pins = match pins {
            Ok(pins) => pins,
            Err(error) => {
                // What was read stays on show; opening the room again reads it anew.
                tracing::debug!(%error, "pinned messages not read");
                return false;
            }
        };
        let vm = PinnedVm {
            room,
            messages: pins.messages.iter().map(row).collect(),
            may_pin: pins.may_pin,
        };
        state.read = Some(pins);
        drop(state);
        tracing::debug!(pinned = vm.messages.len(), "pinned messages read");
        self.vm.publish(Some(vm));
        true
    }

    /// The room to pin in; `None` when the account may not.
    pub fn may_change(&self) -> Option<RoomId> {
        let state = self.state();
        let may = state.read.as_ref().is_some_and(|pins| pins.may_pin);
        state.room.clone().filter(|_| may)
    }

    /// Stop following and forget what was read.
    pub fn close(&self) {
        self.state().leave();
        self.clear();
    }

    fn clear(&self) {
        if self.vm.snapshot().is_some() {
            self.vm.publish(None);
        }
    }
}

impl State {
    /// Forget the room; answers still on their way for it are dropped.
    fn leave(&mut self) {
        if let Some(following) = self.following.take() {
            following.abort();
        }
        self.generation = self.generation.wrapping_add(1);
        self.room = None;
        self.read = None;
    }
}

fn row(message: &PinnedMessage) -> PinnedRow {
    let said = message.said.as_ref();
    PinnedRow {
        event: EventId::new(message.event_id.as_str()),
        sender: said.map(|said| {
            let sender = &said.sender;
            Arc::from(sender.display_name.as_deref().unwrap_or(&sender.user_id))
        }),
        text: said.map_or_else(
            || Arc::from(tr(UNREADABLE_PIN)),
            |said| Arc::from(preview(said.text.trim_start(), PIN_CHARS)),
        ),
        trust: said.and_then(|said| doubt_about(&said.decryption)),
    }
}
