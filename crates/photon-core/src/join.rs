//! The join card, served through `JoinApi`, and reading the address a user gives it.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_api::join::{Entry, JoinFailure, JoinVm, Requests, RoomPreview};
use photon_api::{Observable, RoomId};
use photon_client::{FoundRoom, JoinRequests, RoomEntry};

use crate::client_port::ClientPortError;
use crate::links::{LinkTarget, RoomRef, classify, server_of};
use crate::request_ui_wake;

/// A room's address, ready for the homeserver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    /// `#name:server` or a room id.
    pub room: String,
    /// Servers that may know the room.
    pub via: Vec<String>,
}

/// The address in `text`: an alias, a room id, or a link to a room or a message in one.
/// `None` when it is none of these.
#[must_use]
pub fn parse(text: &str) -> Option<Address> {
    let text = text.trim();
    let (room, mut via) = if text.starts_with(['#', '!']) {
        (text.to_owned(), Vec::new())
    } else {
        match classify(text)? {
            LinkTarget::Room { room, via } | LinkTarget::Message { room, via, .. } => {
                let (RoomRef::Id(room) | RoomRef::Alias(room)) = room;
                (room, via)
            }
            LinkTarget::Web(_) => return None,
        }
    };
    if room.chars().any(char::is_whitespace) {
        return None;
    }
    let server = server_of(&room);
    if room.starts_with('#') {
        // `#name:server`, with both parts.
        server.filter(|_| !room.starts_with("#:"))?;
    } else if room.len() < 2 || room.starts_with("!:") {
        return None;
    } else if via.is_empty() {
        // An id names no server to ask, but the one that made the room often still has it.
        via.extend(server.map(str::to_owned));
    }
    Some(Address { room, via })
}

/// The open join card.
#[derive(Debug)]
pub struct JoinShared {
    vm: Observable<Option<JoinVm>>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// Bumped by each lookup and close, so an older answer is dropped.
    generation: u64,
    card: Option<JoinVm>,
    address: Option<Address>,
}

impl State {
    fn shown(&self) -> Option<JoinVm> {
        self.card.clone()
    }
}

impl JoinShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<JoinVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Open the card empty. A card already open, such as one still joining, stays.
    pub fn open(&self) {
        let mut state = self.state();
        if state.card.is_some() {
            return;
        }
        state.card = Some(JoinVm::default());
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
    }

    /// Start looking up the room at `text`; the lookup's generation and address. `None` when
    /// it is not an address, which the card then says, or a join or a request runs.
    pub fn look_up(&self, text: &str) -> Option<(u64, Address)> {
        let mut state = self.state();
        if state.card.as_ref().is_some_and(|card| card.joining || card.asking) {
            return None;
        }
        state.generation = state.generation.wrapping_add(1);
        let generation = state.generation;
        let address = parse(text);
        state.address.clone_from(&address);
        state.card = Some(JoinVm {
            looking: address.is_some(),
            failure: address.is_none().then_some(JoinFailure::BadAddress),
            ..JoinVm::default()
        });
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
        address.map(|address| (generation, address))
    }

    /// The lookup started as `generation` ended.
    pub fn found(&self, generation: u64, answer: Result<FoundRoom, ClientPortError>) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        let State { card, address, .. } = &mut *state;
        let (Some(card), Some(address)) = (card.as_mut(), address.as_ref()) else {
            return;
        };
        card.looking = false;
        match answer {
            Ok(found) => card.room = Some(preview(found, &address.room)),
            Err(error) => {
                tracing::info!(%error, "room not looked up");
                card.failure = Some(match error {
                    // A server that will not show a room says it is not there, or that the
                    // account may not see it: either way there is nothing to show.
                    ClientPortError::UnknownRoom { .. } | ClientPortError::NotInvited => {
                        JoinFailure::NotFound
                    }
                    _ => JoinFailure::LookupFailed,
                });
            }
        }
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
    }

    /// Start joining the room looked up, if the card offers it.
    pub fn confirm(&self) -> Option<Confirmed> {
        let mut state = self.state();
        let State { card, address, .. } = &mut *state;
        let card = card.as_mut().filter(|card| card.can_join())?;
        if let Some(room) = card.room.as_ref().filter(|room| room.joined) {
            return Some(Confirmed::AlreadyIn(room.room.clone()));
        }
        let address = address.clone()?;
        card.joining = true;
        card.failure = None;
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
        Some(Confirmed::Join(address))
    }

    /// The join ended.
    pub fn joined(&self, answer: Result<(), &ClientPortError>) {
        let mut state = self.state();
        match (answer, state.card.as_mut()) {
            // Not a card opened since this join's was closed.
            (Ok(()), Some(card)) if card.joining => state.card = None,
            (Err(error), Some(card)) if card.joining => {
                card.joining = false;
                card.failure = Some(match error {
                    ClientPortError::NotInvited => JoinFailure::NotInvited,
                    _ => JoinFailure::JoinFailed,
                });
            }
            _ => return,
        }
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
    }

    /// Start asking to be let in to the room looked up, if the card offers it.
    pub fn ask(&self) -> Option<(u64, Address)> {
        let mut state = self.state();
        let generation = state.generation;
        let State { card, address, .. } = &mut *state;
        let card = card.as_mut().filter(|card| card.can_ask())?;
        let address = address.clone()?;
        card.asking = true;
        card.failure = None;
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
        Some((generation, address))
    }

    /// Start taking the request back, if the card offers it: the room asked.
    pub fn take_back(&self) -> Option<(u64, RoomId)> {
        let mut state = self.state();
        let generation = state.generation;
        let card = state.card.as_mut().filter(|card| card.can_take_back())?;
        let room = card.room.as_ref()?.room.clone();
        card.asking = true;
        card.failure = None;
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
        Some((generation, room))
    }

    /// What [`Self::ask`] or [`Self::take_back`] started as `generation` ended: requests now
    /// stand like this, or it failed.
    pub fn asked(&self, generation: u64, ended: Result<Requests, JoinFailure>) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        let Some(card) = state.card.as_mut() else {
            return;
        };
        card.asking = false;
        match (ended, card.room.as_mut()) {
            (Ok(requests), Some(room)) => room.requests = requests,
            (Ok(_), None) => {}
            (Err(failure), _) => card.failure = Some(failure),
        }
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
    }

    /// Close the card.
    pub fn close(&self) {
        let mut state = self.state();
        state.generation = state.generation.wrapping_add(1);
        state.address = None;
        if state.card.take().is_none() {
            return;
        }
        let shown = state.shown();
        drop(state);
        self.vm.publish(shown);
    }
}

/// What confirming the card does.
#[derive(Debug, PartialEq, Eq)]
pub enum Confirmed {
    /// Nothing to join: open the room.
    AlreadyIn(RoomId),
    Join(Address),
}

fn preview(found: FoundRoom, address: &str) -> RoomPreview {
    RoomPreview {
        name: found
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(address)
            .into(),
        topic: found.topic.as_deref().map(Arc::from),
        avatar: found.avatar.as_deref().map(Arc::from),
        people: found.people,
        space: found.space,
        entry: match found.entry {
            RoomEntry::Open => Entry::Open,
            RoomEntry::Members => Entry::Members,
            RoomEntry::InviteOnly => Entry::InviteOnly,
            RoomEntry::Unknown => Entry::Unknown,
        },
        requests: match found.requests {
            JoinRequests::Closed => Requests::Closed,
            JoinRequests::Open => Requests::Open,
            JoinRequests::Sent => Requests::Sent,
        },
        joined: found.joined,
        room: RoomId::new(found.room_id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(room: &str, via: &[&str]) -> Address {
        Address {
            room: room.to_owned(),
            via: via.iter().map(|server| (*server).to_owned()).collect(),
        }
    }

    #[test]
    fn an_alias_an_id_and_links_to_rooms_are_addresses() {
        assert_eq!(parse(" #games:b.org "), Some(address("#games:b.org", &[])));
        assert_eq!(parse("!abc:b.org"), Some(address("!abc:b.org", &["b.org"])));
        assert_eq!(parse("!version12"), Some(address("!version12", &[])));
        assert_eq!(
            parse("https://matrix.to/#/%23games%3Ab.org"),
            Some(address("#games:b.org", &[]))
        );
        assert_eq!(
            parse("https://matrix.to/#/!abc:b.org/$ev?via=c.org&via=d.org"),
            Some(address("!abc:b.org", &["c.org", "d.org"]))
        );
        assert_eq!(
            parse("matrix:r/games:b.org?action=join"),
            Some(address("#games:b.org", &[]))
        );
    }

    #[test]
    fn anything_else_is_not_an_address() {
        for text in [
            "",
            "games",
            "#games",
            "#:b.org",
            "#games:",
            "!",
            "!:b.org",
            "#ga mes:b.org",
            "@bob:b.org",
            "https://example.org/",
            "https://matrix.to/#/@bob:b.org",
        ] {
            assert_eq!(parse(text), None, "{text:?}");
        }
    }
}
