//! A room's addresses, and whether its server lists it for anyone to find, in the room's panel.
//!
//! They are not part of what a room tells its members as it changes, so they are read when the
//! user asks for them, and again after each change.

use photon_text::tr;
use std::fmt;
use std::sync::Arc;

use crate::session::{BoxFuture, Session, SignedIn};

/// A room's addresses, as its panel shows them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AddressesVm {
    /// `None` until they are read.
    pub read: Option<RoomAddresses>,
    /// They are being read, or a change is being saved.
    pub busy: bool,
    /// Why they were not read or changed the last time.
    pub failure: Option<AddressFailure>,
}

/// The addresses of a room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomAddresses {
    /// The address the room is known by, such as `#general:example.org`.
    pub main: Option<Arc<str>>,
    pub others: Arc<[Arc<str>]>,
    /// This account's homeserver lists the room for anyone to find.
    pub listed: bool,
    /// The server new addresses are on: `example.org`.
    pub server: Arc<str>,
}

/// One change to a room's addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddressEdit {
    /// Give the room this address: `name`, `#name` or `#name:server`, on this account's server.
    /// A room without a main address gets it as that.
    Add(String),
    Remove(Arc<str>),
    /// Make one of the room's addresses the main one.
    MakeMain(Arc<str>),
    /// List the room for anyone to find, or stop.
    List(bool),
}

/// Why a room's addresses were not read or changed. The `Display` text is what the user reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressFailure {
    /// This account does not have the power. Never sent to the homeserver.
    NotAllowed,
    /// The text cannot be an address. Never sent to the homeserver.
    BadAddress,
    /// The address is on a server this account is not on. Never sent to the homeserver.
    OtherServer,
    /// A room already has that address.
    Taken,
    /// The homeserver does not allow it, such as one that lists no rooms.
    Refused,
    NotRead,
    Failed,
}

impl fmt::Display for AddressFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotAllowed => tr!("You are not allowed to change that in this room."),
            Self::BadAddress => tr!("An address is one word, without spaces or colons."),
            Self::OtherServer => tr!("You can only add addresses on your own server."),
            Self::Taken => tr!("A room already has that address."),
            Self::Refused => tr!("Your homeserver does not allow that."),
            Self::NotRead => tr!("The room's addresses could not be loaded. The log has details."),
            Self::Failed => tr!("The change could not be saved. The log has details."),
        })
    }
}

impl std::error::Error for AddressFailure {}

/// The addresses of the room whose panel is open ([`crate::room_info::RoomInfoApi`]).
pub trait AddressesApi: Sized {
    /// Read the addresses of the panel's room; they show in its
    /// [`addresses`](crate::room_info::RoomInfoVm::addresses). `None` when no panel is open,
    /// its room has not been read, or they are busy.
    fn load_addresses(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;

    /// Make `edit`, then read the addresses again. Resolves whether it was made; the panel says
    /// what went wrong. `None` when the addresses have not been read or are busy, or the edit is
    /// refused before it is sent, which the panel says.
    fn change_addresses(
        &self,
        session: &Session<SignedIn>,
        edit: AddressEdit,
    ) -> Option<BoxFuture<bool>>;
}
