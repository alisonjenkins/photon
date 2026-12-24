//! Forwarding a message of the open room to other rooms.
//!
//! The core keeps the rooms offered and how each send stands, so one open card can send the
//! message to several rooms. What goes out is the message as it reads now, by this account: it
//! names neither the room it came from nor who wrote it, answers nothing and notifies nobody it
//! mentioned.

use std::fmt;
use std::sync::Arc;

use crate::Observable;
use crate::ids::EventId;
use crate::ids::RoomId;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// How sending the message to one room stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ForwardState {
    #[default]
    NotAsked,
    Sending,
    /// In the room's timeline, or on its way there while the homeserver can't be reached.
    Sent,
    /// It could not be sent; asking again tries again.
    Failed,
}

/// A room the message can go to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwardRoom {
    pub room: RoomId,
    pub name: Arc<str>,
    /// An `mxc://` URI.
    pub avatar: Option<Arc<str>>,
    /// The name of the first space that holds the room, to tell two of one name apart.
    pub space: Option<Arc<str>>,
    /// The message comes from an encrypted room and this one is not: sent here, it can be read
    /// by the homeserver.
    pub loses_encryption: bool,
    pub state: ForwardState,
}

/// The open forward card.
#[derive(Clone, PartialEq, Eq)]
pub struct ForwardVm {
    pub event: EventId,
    /// What the message says, on one short line.
    pub preview: Arc<str>,
    /// The rooms the text typed finds, best first; every room when it is blank.
    pub rooms: Arc<[ForwardRoom]>,
}

// Message text stays out of logs.
impl fmt::Debug for ForwardVm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ForwardVm")
            .field("event", &self.event)
            .field("rooms", &self.rooms.len())
            .finish_non_exhaustive()
    }
}

/// Sending a message on to other rooms.
pub trait ForwardApi: Sized {
    /// The open card; `None` while it is closed.
    fn forwarding(&self) -> &Observable<Option<ForwardVm>>;

    /// Open the card for `event` of the open room. `false`, with no card, when it is not a
    /// message there that can be forwarded.
    fn open_forward(&self, event: &EventId) -> bool;

    /// Offer the rooms `query` finds.
    fn find_forward_rooms(&self, query: &str);

    /// Send the card's message to `room`. The GUI runs the future; how it stands is in
    /// [`Self::forwarding`]. `None` while it is being sent there, once it was, and with no card
    /// open.
    fn forward_to(&self, session: &Session<SignedIn>, room: &RoomId) -> Option<BoxFuture<()>>;

    /// Close the card. A send on its way still goes out.
    fn close_forward(&self);
}
