//! The forward card, served through `ForwardApi`.

use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use photon_api::EventId;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::forward::ForwardRoom;
use photon_api::forward::ForwardState;
use photon_api::forward::ForwardVm;
use photon_api::rooms::Membership;
use photon_api::rooms::RoomRow;

use crate::request_ui_wake;
use crate::room_search::found_rooms;

/// The open forward card.
#[derive(Debug)]
pub struct ForwardShared {
    vm: Observable<Option<ForwardVm>>,
    card: Mutex<Option<Card>>,
}

/// What the card forwards, and where it went.
#[derive(Debug)]
struct Card {
    from: RoomId,
    event: EventId,
    preview: Arc<str>,
    query: String,
    states: HashMap<RoomId, ForwardState>,
}

/// The rooms of the account as the card reads them.
#[derive(Debug, Clone, Copy)]
pub struct Rooms<'a> {
    pub rows: &'a [RoomRow],
    /// The ids of the encrypted ones.
    pub encrypted: &'a HashSet<String>,
}

impl Card {
    fn vm(&self, rooms: Rooms<'_>) -> ForwardVm {
        let private = rooms.encrypted.contains(self.from.as_str());
        ForwardVm {
            event: self.event.clone(),
            preview: Arc::clone(&self.preview),
            // In list order, so that no row moves from under the pointer as messages come in.
            rooms: found_rooms(rooms.rows, &self.query, |_| ())
                .into_iter()
                .filter(|found| found.row.membership == Membership::Joined)
                .map(|found| ForwardRoom {
                    room: found.row.id.clone(),
                    name: Arc::clone(&found.row.name),
                    avatar: found.row.avatar.clone(),
                    space: found.space.cloned(),
                    loses_encryption: private && !rooms.encrypted.contains(found.row.id.as_str()),
                    state: self.states.get(&found.row.id).copied().unwrap_or_default(),
                })
                .collect(),
        }
    }
}

/// One send to ask the homeserver for.
#[derive(Debug, PartialEq, Eq)]
pub struct Forwarding {
    pub from: RoomId,
    pub event: EventId,
    pub to: RoomId,
}

impl ForwardShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            card: Mutex::new(None),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<ForwardVm>> {
        &self.vm
    }

    fn card(&self) -> MutexGuard<'_, Option<Card>> {
        self.card.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Open the card for `event` of `from`, which says `preview`.
    pub fn open(&self, from: RoomId, event: EventId, preview: Arc<str>, rooms: Rooms<'_>) {
        let card = Card {
            from,
            event,
            preview,
            query: String::new(),
            states: HashMap::new(),
        };
        let shown = card.vm(rooms);
        *self.card() = Some(card);
        self.vm.publish(Some(shown));
    }

    /// Offer the rooms `query` finds.
    pub fn find(&self, query: &str, rooms: Rooms<'_>) {
        let mut open = self.card();
        let Some(card) = open.as_mut() else {
            return;
        };
        query.clone_into(&mut card.query);
        let shown = card.vm(rooms);
        drop(open);
        self.vm.publish(Some(shown));
    }

    /// Start sending the message to `to`, unless it is there or on its way.
    pub fn begin(&self, to: &RoomId, rooms: Rooms<'_>) -> Option<Forwarding> {
        let mut open = self.card();
        let card = open.as_mut()?;
        let state = card.states.entry(to.clone()).or_default();
        if matches!(state, ForwardState::Sending | ForwardState::Sent) {
            return None;
        }
        *state = ForwardState::Sending;
        let asked = Forwarding {
            from: card.from.clone(),
            event: card.event.clone(),
            to: to.clone(),
        };
        let shown = card.vm(rooms);
        drop(open);
        self.vm.publish(Some(shown));
        Some(asked)
    }

    /// The send `asked` for ended. Nothing to show when the card was closed, or opened on
    /// another message, since.
    pub fn ended(&self, asked: &Forwarding, sent: bool, rooms: Rooms<'_>) {
        let mut open = self.card();
        let Some(card) = open
            .as_mut()
            .filter(|card| card.event == asked.event && card.from == asked.from)
        else {
            return;
        };
        let state = if sent {
            ForwardState::Sent
        } else {
            ForwardState::Failed
        };
        card.states.insert(asked.to.clone(), state);
        let shown = card.vm(rooms);
        drop(open);
        self.vm.publish(Some(shown));
    }

    pub fn close(&self) {
        if self.card().take().is_some() {
            self.vm.publish(None);
        }
    }
}
