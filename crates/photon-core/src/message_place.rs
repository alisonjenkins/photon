//! Where a message on show is: in the open room, its open thread, or the thread that is kept in
//! a window of its own whichever room is open, or the room that is.

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::timeline::TimelineRow;
use photon_client::EventItem;
use photon_client::EventRef;
use photon_client::ItemBody;
use photon_client::TimelineItem;

use crate::Core;

/// Whether `items` have the message `id`: an event id, or an unsent message's.
fn has_message(items: &[TimelineItem], id: &str) -> bool {
    items.iter().any(|item| {
        let ItemBody::Event(event) = &item.body else {
            return false;
        };
        match &event.event_ref {
            EventRef::Remote { event_id } => event_id == id,
            EventRef::LocalEcho { transaction_id } => transaction_id == id,
        }
    })
}

/// The message `id` among `items`, as the homeserver knows it.
pub fn message<'a>(items: &'a [TimelineItem], id: &EventId) -> Option<&'a EventItem> {
    items.iter().find_map(|item| match &item.body {
        ItemBody::Event(event) => match &event.event_ref {
            EventRef::Remote { event_id } if event_id == id.as_str() => Some(&**event),
            _ => None,
        },
        _ => None,
    })
}

impl<P> Core<P> {
    /// The room of the message `id`, an event or an unsent one: the kept thread's or
    /// the kept room when the message is there, else the open room.
    pub(crate) fn room_with(&self, id: &str) -> Option<String> {
        self.kept_thread
            .room()
            .filter(|_| self.kept_thread.read(|items| has_message(items, id)))
            .or_else(|| {
                let kept = self.kept_room.open()?;
                self.kept_room.read(|items| has_message(items, id)).then_some(kept.room)
            })
            .or_else(|| self.timeline.open().map(|showing| showing.room))
    }

    /// The user can see the app, in the main window or in the kept room's.
    pub(crate) fn has_focus(&self) -> bool {
        self.timeline.focused() || (self.kept_room.focused() && self.kept_room.open().is_some())
    }

    /// The room the user is reading, in the main window or in the kept room's.
    pub(crate) fn reading(&self) -> Option<String> {
        self.timeline.reading().or_else(|| self.kept_room.reading())
    }

    /// The row of the message `event`, wherever it is on show, and its room.
    pub(crate) fn row_of(&self, event: &EventId) -> Option<(RoomId, TimelineRow)> {
        let timeline = self.timeline.vm().snapshot();
        let thread = self.thread.vm().snapshot();
        let kept = self.kept_thread.vm().snapshot();
        let kept_room = self.kept_room.vm().snapshot();
        [
            (&timeline.room, &timeline.rows),
            (&thread.room, &thread.rows),
            (&kept.room, &kept.rows),
            (&kept_room.room, &kept_room.rows),
        ]
        .into_iter()
        .find_map(|(room, rows)| {
            let row = rows.iter().find(|row| row.event_id.as_ref() == Some(event))?;
            Some((room.clone()?, row.clone()))
        })
    }

    /// The raw message `event`, wherever it is on show.
    pub(crate) fn message_on_show(&self, event: &EventId) -> Option<EventItem> {
        let find = |items: &[TimelineItem]| message(items, event).cloned();
        self.timeline
            .read(find)
            .or_else(|| self.thread.read(find))
            .or_else(|| self.kept_thread.read(find))
            .or_else(|| self.kept_room.read(find))
    }
}
