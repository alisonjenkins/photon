//! Where the user left each room they had scrolled up in, to come back to.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::PoisonError;

use photon_api::EventId;
use photon_api::RoomId;

/// The first message in view when each room was left. Rooms left at their newest messages are
/// not in it. Kept while Photon runs, and written nowhere.
#[derive(Debug, Default)]
pub struct LeftPlaces(Mutex<HashMap<RoomId, EventId>>);

impl LeftPlaces {
    /// `room` was left with `event` first in view, or at its newest messages.
    pub fn leave(&self, room: &RoomId, event: Option<&EventId>) {
        let mut places = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match event {
            Some(event) => places.insert(room.clone(), event.clone()),
            None => places.remove(room),
        };
    }

    /// Where `room` was left. It is asked for once: the user is there again.
    pub fn take(&self, room: &RoomId) -> Option<EventId> {
        let mut places = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        places.remove(room)
    }
}
