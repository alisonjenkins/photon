//! The open room panel, served through `RoomInfoApi`.
//!
//! Each open bumps a generation, so an answer for a panel that was closed or replaced is
//! dropped, and closing aborts the wait for the room's next change.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures_util::future::{AbortHandle, AbortRegistration};
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::room_info::RoomInfoVm;
use photon_client::RoomDetails;

use crate::client_port::ClientPortError;
use crate::request_ui_wake;

/// The open room panel.
#[derive(Debug)]
pub struct RoomInfoShared {
    vm: Observable<Option<RoomInfoVm>>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    generation: u64,
    open: Option<Open>,
}

#[derive(Debug)]
struct Open {
    vm: RoomInfoVm,
    /// What was last read, which the next change differs from.
    read: Option<RoomDetails>,
    /// Stops the wait for the next change, while one runs.
    following: Option<AbortHandle>,
}

/// A wait for the open panel's next change.
pub struct Follow {
    pub generation: u64,
    pub room_id: String,
    pub known: RoomDetails,
    pub stop: AbortRegistration,
}

impl Default for RoomInfoShared {
    fn default() -> Self {
        Self::new()
    }
}

impl RoomInfoShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<RoomInfoVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Open the panel as `vm`, replacing any open one. Returns the generation its room is read
    /// for.
    pub fn open(&self, vm: RoomInfoVm) -> u64 {
        let mut state = self.state();
        state.stop();
        state.generation = state.generation.wrapping_add(1);
        let generation = state.generation;
        state.open = Some(Open {
            vm: vm.clone(),
            read: None,
            following: None,
        });
        drop(state);
        self.vm.publish(Some(vm));
        generation
    }

    /// The details read for the panel opened as `generation` arrived, or could not be read.
    /// Whether to go on following the room.
    pub fn arrived(&self, generation: u64, answer: Result<RoomDetails, ClientPortError>) -> bool {
        let mut state = self.state();
        if state.generation != generation {
            return false;
        }
        let Some(open) = state.open.as_mut() else {
            return false;
        };
        open.following = None;
        open.vm.loading = false;
        let goes_on = answer.is_ok();
        match answer {
            Ok(details) => {
                open.vm.failed = false;
                fill(&mut open.vm, &details);
                open.read = Some(details);
            }
            Err(error) => {
                tracing::debug!(%error, "room details not read; the panel shows what it has");
                // A panel that was read keeps what it shows; only the first read's failure
                // leaves gaps to explain.
                open.vm.failed = open.read.is_none();
            }
        }
        let vm = open.vm.clone();
        drop(state);
        self.vm.publish(Some(vm));
        goes_on
    }

    /// Start waiting for the open panel's next change, unless a wait runs or nothing was read.
    pub fn follow(&self) -> Option<Follow> {
        let mut state = self.state();
        let generation = state.generation;
        let open = state.open.as_mut()?;
        if open.following.is_some() {
            return None;
        }
        let known = open.read.clone()?;
        let (handle, stop) = AbortHandle::new_pair();
        open.following = Some(handle);
        let room_id = open.vm.room.to_string();
        drop(state);
        Some(Follow {
            generation,
            room_id,
            known,
            stop,
        })
    }

    /// Close the panel if it shows `room`, which is gone.
    pub fn close_room(&self, room: &RoomId) {
        let shows = self
            .state()
            .open
            .as_ref()
            .is_some_and(|open| open.vm.room == *room);
        if shows {
            self.close();
        }
    }

    /// Close the open panel; answers still on their way for it are dropped.
    pub fn close(&self) {
        let mut state = self.state();
        state.stop();
        if state.open.take().is_none() {
            return;
        }
        drop(state);
        self.vm.publish(None);
    }
}

impl State {
    fn stop(&self) {
        if let Some(following) = self.open.as_ref().and_then(|open| open.following.as_ref()) {
            following.abort();
        }
    }
}

fn fill(vm: &mut RoomInfoVm, details: &RoomDetails) {
    vm.name = Arc::from(details.name.as_str());
    vm.topic = details.topic.as_deref().map(Arc::from);
    vm.avatar = details.avatar.as_ref().map(|media| Arc::from(media.key()));
    vm.encrypted = details.encrypted;
    vm.people = Some(details.people);
    vm.direct = details.direct;
}
