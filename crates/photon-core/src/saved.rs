//! The messages saved for later, served through `SavedApi`.
//!
//! Signing out and each change bump a generation, so an answer for an account signed out, or a
//! read that a change overtook, is dropped.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

use futures_util::lock::Mutex as Turn;
use photon_api::EventId;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::saved::SavedRow;
use photon_api::saved::SavedVm;
use photon_api::saved::UNREADABLE_SAVED;
use photon_client::SavedMessage;
use photon_client::SavedRef;
use photon_text::tr;

use crate::client_port::ClientPortError;
use crate::present::doubt_about;
use crate::present::preview;
use crate::request_ui_wake;

/// How much of a saved message the list is given, in characters.
const SAVED_CHARS: usize = 200;

/// The saved messages.
#[derive(Debug)]
pub struct SavedShared {
    vm: Observable<SavedVm>,
    state: Mutex<State>,
    /// Held while a change is made: each one reads the list and writes it back whole.
    pub turn: Turn<()>,
}

#[derive(Debug, Default)]
struct State {
    generation: u64,
    vm: SavedVm,
}

impl SavedShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(SavedVm::default(), request_ui_wake),
            state: Mutex::default(),
            turn: Turn::new(()),
        }
    }

    pub const fn vm(&self) -> &Observable<SavedVm> {
        &self.vm
    }

    /// Change the state with `change` and publish it.
    fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let value = change(&mut state);
        // Published under the lock, so two changes cannot swap.
        self.vm.publish(state.vm.clone());
        value
    }

    /// The generation a request started now belongs to.
    pub fn generation(&self) -> u64 {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.generation
    }

    /// Open the list and read it; the generation the read belongs to.
    pub fn open(&self) -> u64 {
        self.change(|state| {
            state.vm.open = true;
            state.vm.loading = true;
            state.vm.failed = false;
            state.generation
        })
    }

    pub fn close(&self) {
        self.change(|state| {
            state.vm.open = false;
            // What it says may have changed when it is opened again.
            state.vm.rows = None;
        });
    }

    /// Which messages are saved was read, by a request of `generation`.
    pub fn refs(&self, generation: u64, answer: Result<Vec<SavedRef>, ClientPortError>) {
        match answer {
            Ok(refs) => self.change(|state| {
                if state.generation == generation {
                    state.vm.events = events(&refs);
                }
            }),
            Err(error) => tracing::warn!(%error, "saved messages not read"),
        }
    }

    /// The list was read, by a request of `generation`.
    pub fn listed(&self, generation: u64, answer: Result<Vec<SavedMessage>, ClientPortError>) {
        self.change(|state| {
            state.vm.loading = false;
            match answer {
                Err(error) => {
                    tracing::warn!(%error, "saved messages not listed");
                    state.vm.failed = state.vm.open;
                }
                // A change went by: the rows still on it are kept.
                Ok(messages) => {
                    let current = state.generation == generation;
                    let events: Arc<[EventId]> = messages
                        .iter()
                        .map(|message| EventId::new(message.id.event_id.as_str()))
                        .filter(|event| current || state.vm.is_saved(event))
                        .collect();
                    if state.vm.open {
                        let rows = messages.iter().map(row);
                        state.vm.rows =
                            Some(rows.filter(|row| events.contains(&row.event)).collect());
                    }
                    if current {
                        state.vm.events = events;
                    }
                }
            }
        });
    }

    /// A change of `generation` left `refs` on the list.
    pub fn changed(&self, generation: u64, refs: &[SavedRef]) {
        self.change(|state| {
            if state.generation != generation {
                return;
            }
            // A read begun before the change may answer with the older list.
            state.generation = state.generation.wrapping_add(1);
            state.vm.events = events(refs);
            let saved = Arc::clone(&state.vm.events);
            if let Some(rows) = &mut state.vm.rows {
                *rows = rows
                    .iter()
                    .filter(|row| saved.contains(&row.event))
                    .cloned()
                    .collect();
            }
        });
    }

    /// The account signed out.
    pub fn clear(&self) {
        self.change(|state| {
            state.generation = state.generation.wrapping_add(1);
            state.vm = SavedVm::default();
        });
    }
}

fn events(refs: &[SavedRef]) -> Arc<[EventId]> {
    refs.iter()
        .map(|id| EventId::new(id.event_id.as_str()))
        .collect()
}

fn row(message: &SavedMessage) -> SavedRow {
    let said = message.said.as_ref();
    let sender = said.map(|said| {
        let sender = &said.sender;
        sender.display_name.as_deref().unwrap_or(&sender.user_id)
    });
    let from = match (sender, message.room_name.as_deref()) {
        (Some(sender), Some(room)) => tr!("{sender} in {room}", sender = sender, room = room),
        (Some(sender), None) => sender.to_owned(),
        (None, Some(room)) => tr!("In {room}", room = room),
        (None, None) => tr!("In a room you are not in now").to_owned(),
    };
    SavedRow {
        room: RoomId::new(message.id.room_id.as_str()),
        event: EventId::new(message.id.event_id.as_str()),
        from: from.into(),
        text: said.map_or_else(
            || Arc::from(tr(UNREADABLE_SAVED)),
            |said| Arc::from(preview(said.text.trim_start(), SAVED_CHARS)),
        ),
        trust: said.and_then(|said| doubt_about(&said.decryption)),
    }
}
