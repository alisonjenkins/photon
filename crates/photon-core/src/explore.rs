//! The list of rooms to explore, served through `ExploreApi`.
//!
//! Each search bumps a generation, so a page of an older search, or of a closed list, is
//! dropped.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::explore::{ExploreVm, JoinRun, ListedRoom};
use photon_api::rooms::{Membership, RoomRow};
use photon_api::{Observable, RoomId};
use photon_client::RoomPage;

use crate::client_port::ClientPortError;
use crate::join::{Address, parse};
use crate::links::room_link;
use crate::request_ui_wake;

/// The open list of rooms to explore.
#[derive(Debug)]
pub struct ExploreShared {
    vm: Observable<Option<ExploreVm>>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    generation: u64,
    open: Option<Open>,
}

/// Whose rooms are listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// The homeserver's public rooms this finds.
    Public(String),
    Space(RoomId),
}

#[derive(Debug)]
struct Open {
    vm: ExploreVm,
    place: Place,
    /// What the next page is asked for with; `None` for the first.
    since: Option<String>,
}

/// A page to ask the homeserver for.
#[derive(Debug, PartialEq, Eq)]
pub struct Ask {
    pub generation: u64,
    pub place: Place,
    pub since: Option<String>,
}

impl State {
    fn shown(&self) -> Option<ExploreVm> {
        self.open.as_ref().map(|open| open.vm.clone())
    }
}

impl ExploreShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<ExploreVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Start listing `place`, opening the list if it is closed. `space` is the name of the
    /// space when it is one.
    pub fn list(&self, place: Place, space: Option<Arc<str>>) -> Ask {
        let mut state = self.state();
        state.generation = state.generation.wrapping_add(1);
        let generation = state.generation;
        state.open = Some(Open {
            vm: ExploreVm {
                space,
                loading: true,
                ..ExploreVm::default()
            },
            place: place.clone(),
            since: None,
        });
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
        Ask {
            generation,
            place,
            since: None,
        }
    }

    /// Ask for the next page, or the one that failed again.
    pub fn more(&self) -> Option<Ask> {
        let mut state = self.state();
        let generation = state.generation;
        let open = state
            .open
            .as_mut()
            .filter(|open| !open.vm.loading && (open.vm.more || open.vm.failed))?;
        open.vm.loading = true;
        open.vm.failed = false;
        let ask = Ask {
            generation,
            place: open.place.clone(),
            since: open.since.clone(),
        };
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
        Some(ask)
    }

    /// A page for the search `generation` arrived, or could not be read. `rows` say which
    /// rooms this account is in.
    pub fn arrived(
        &self,
        generation: u64,
        answer: Result<RoomPage, ClientPortError>,
        rows: &[RoomRow],
    ) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        let Some(open) = state.open.as_mut() else {
            return;
        };
        open.vm.loading = false;
        match answer {
            Ok(page) => {
                open.vm.rooms = listed(&open.vm.rooms, page.rooms, rows);
                if open.vm.space.is_some() {
                    open.vm.rooms = open
                        .vm
                        .rooms
                        .iter()
                        .filter(|room| !room.joined)
                        .cloned()
                        .collect();
                }
                open.vm.more = page.next.is_some();
                open.since = page.next;
            }
            Err(error) => {
                tracing::warn!(%error, "rooms to explore not read");
                open.vm.failed = true;
            }
        }
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
    }

    /// Start joining every room listed: what to join each by. The run is of the list the
    /// generation names.
    pub fn begin_join(&self) -> Option<(u64, Vec<(RoomId, Address)>)> {
        let mut state = self.state();
        let generation = state.generation;
        let open = state.open.as_mut().filter(|open| open.vm.joinable() > 0)?;
        let rooms: Vec<_> = open
            .vm
            .rooms
            .iter()
            .filter(|room| !room.joined)
            .filter_map(|room| Some((room.room.clone(), parse(&room.address)?)))
            .collect();
        if rooms.is_empty() {
            return None;
        }
        open.vm.refused = 0;
        open.vm.joining = Some(JoinRun {
            done: 0,
            of: rooms.len(),
        });
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
        Some((generation, rooms))
    }

    /// `room` of the run was `joined`, or not. Whether the run goes on.
    pub fn tried(&self, generation: u64, room: &RoomId, joined: bool) -> bool {
        let mut state = self.state();
        if state.generation != generation {
            return false;
        }
        let Some(open) = state.open.as_mut() else {
            return false;
        };
        if let Some(run) = &mut open.vm.joining {
            run.done = run.done.saturating_add(1);
            if run.done >= run.of {
                open.vm.joining = None;
            }
        }
        if joined {
            let left = open.vm.rooms.iter().filter(|listed| listed.room != *room);
            open.vm.rooms = left.cloned().collect();
        } else {
            open.vm.refused = open.vm.refused.saturating_add(1);
        }
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
        true
    }

    /// Close the list.
    pub fn close(&self) {
        let mut state = self.state();
        state.generation = state.generation.wrapping_add(1);
        if state.open.take().is_none() {
            return;
        }
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
    }
}

/// `shown` with the rooms of the next page after them. A directory that changed between two
/// pages may list a room twice; the first stays.
fn listed(
    shown: &[ListedRoom],
    page: Vec<photon_client::ListedRoom>,
    rows: &[RoomRow],
) -> Arc<[ListedRoom]> {
    let joined: HashSet<&RoomId> = rows
        .iter()
        .filter(|row| row.membership == Membership::Joined)
        .map(|row| &row.id)
        .collect();
    let mut seen: HashSet<RoomId> = shown.iter().map(|room| room.room.clone()).collect();
    let mut rooms = shown.to_vec();
    for found in page {
        let room = RoomId::new(found.room_id.as_str());
        if !seen.insert(room.clone()) {
            continue;
        }
        // The id with its servers finds a room an alias's server may have lost.
        let address: Arc<str> = if found.via.is_empty() {
            Arc::from(found.alias.as_deref().unwrap_or(&found.room_id))
        } else {
            room_link(&found.room_id, &found.via).into()
        };
        let called = found.alias.as_deref().unwrap_or(&found.room_id);
        rooms.push(ListedRoom {
            name: found
                .name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or(called)
                .into(),
            topic: found.topic.as_deref().map(Arc::from),
            avatar: found.avatar.as_deref().map(Arc::from),
            people: found.people,
            address,
            joined: joined.contains(&room),
            room,
        });
    }
    rooms.into()
}
