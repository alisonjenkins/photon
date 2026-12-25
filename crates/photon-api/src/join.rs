//! Joining a room the account is not in: from an address, or a link to it.
//!
//! The user gives an address (`#name:server`, a room id, or a `matrix.to` or `matrix:` link),
//! the core looks the room up, and the join card shows what it is before the user joins. A
//! server may refuse to show a room it would still let the user join, so a lookup that finds
//! nothing leaves joining open.

use std::fmt;
use std::sync::Arc;

use photon_text::tr;

use crate::session::{BoxFuture, Session, SignedIn};
use crate::{Observable, RoomId};

/// Who may join a room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    /// Anyone.
    Open,
    /// Members of some other room or space; the server decides.
    Members,
    /// Only people with an invite, and this account has none.
    InviteOnly,
    /// The server did not say.
    Unknown,
}

/// Whether this account can ask to be let in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requests {
    /// The room takes none, or this account has no need to ask.
    Closed,
    Open,
    /// This account asked, and nobody has answered.
    Sent,
}

/// A room as its server shows it to someone outside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomPreview {
    pub room: RoomId,
    /// Its name, else its address.
    pub name: Arc<str>,
    pub topic: Option<Arc<str>>,
    /// An `mxc://` URI.
    pub avatar: Option<Arc<str>>,
    /// How many people have joined.
    pub people: u64,
    /// A space, not a room to talk in.
    pub space: bool,
    pub entry: Entry,
    pub requests: Requests,
    /// This account is already in it.
    pub joined: bool,
}

/// Why the join card has no room to show, or did not join it. The `Display` text is what the
/// user reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinFailure {
    /// The text is not a room's address. Never sent to the homeserver.
    BadAddress,
    /// No room has that address, or its server does not show it.
    NotFound,
    /// The room let the account in only with an invite.
    NotInvited,
    /// The homeserver could not be asked.
    LookupFailed,
    JoinFailed,
    AskFailed,
    TakeBackFailed,
}

impl fmt::Display for JoinFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::BadAddress => {
                tr!("That is not a room address. It looks like #name:example.org, or a link to a room.")
            }
            Self::NotFound => {
                tr!("No room was found there. If you are sure of the address, you can still try to join.")
            }
            Self::NotInvited => tr!("You need an invite to join this room."),
            Self::LookupFailed => {
                tr!("The room could not be looked up. You can still try to join it.")
            }
            Self::JoinFailed => tr!("The room could not be joined. The log has details."),
            Self::AskFailed => tr!("Your request could not be sent. The log has details."),
            Self::TakeBackFailed => tr!("Your request could not be taken back. The log has details."),
        })
    }
}

impl std::error::Error for JoinFailure {}

/// The open join card.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JoinVm {
    /// A room is being looked up.
    pub looking: bool,
    pub room: Option<RoomPreview>,
    /// The join is with the homeserver.
    pub joining: bool,
    /// A request to be let in, or taking one back, is with the homeserver.
    pub asking: bool,
    pub failure: Option<JoinFailure>,
}

/// With this many people in it, a room can take its homeserver minutes to join.
const BIG_ROOM: u64 = 1_000;

impl JoinVm {
    /// What the card says while [`Self::joining`].
    #[must_use]
    pub fn joining_line(&self) -> &'static str {
        match &self.room {
            Some(room) if room.people < BIG_ROOM => tr!("Joining the room…"),
            Some(_) => tr!("Joining the room… It has many people in it, so this can take a few minutes."),
            None => tr!("Joining the room… This can take a few minutes when the room is big."),
        }
    }

    /// Whether [`JoinApi::confirm_join`] would go ahead: an address was looked up, and nothing
    /// says the account may not join there.
    #[must_use]
    pub fn can_join(&self) -> bool {
        if self.looking || self.joining || self.asking {
            return false;
        }
        match (&self.room, self.failure) {
            (_, Some(JoinFailure::BadAddress)) => false,
            (Some(room), _) => room.joined || room.entry != Entry::InviteOnly,
            (None, failure) => failure.is_some(),
        }
    }

    /// Whether [`JoinApi::ask_to_join`] would go ahead.
    #[must_use]
    pub fn can_ask(&self) -> bool {
        self.requests() == Some(Requests::Open)
    }

    /// Whether [`JoinApi::take_back_request`] would go ahead.
    #[must_use]
    pub fn can_take_back(&self) -> bool {
        self.requests() == Some(Requests::Sent)
    }

    /// How requests to the room shown stand, while nothing is with the homeserver.
    fn requests(&self) -> Option<Requests> {
        let busy = self.looking || self.joining || self.asking;
        let room = self.room.as_ref().filter(|room| !busy && !room.joined)?;
        Some(room.requests)
    }
}

/// Looking a room up by its address and joining it.
pub trait JoinApi: Sized {
    /// The open card; `None` while it is closed.
    fn joining(&self) -> &Observable<Option<JoinVm>>;

    /// Open the card with nothing looked up yet.
    fn open_join(&self);

    /// Look up the room at `address`, opening the card if it is closed. The GUI runs the
    /// future; the answer is in [`Self::joining`]. `None` when `address` is not a room's,
    /// which the card says, and while a join runs.
    fn look_up_room(&self, session: &Session<SignedIn>, address: &str) -> Option<BoxFuture<()>>;

    /// Join the room last looked up. Resolves to it, for the GUI to open, and closes the card;
    /// resolves `None` when it was not joined, which the card explains. A room the account is
    /// already in is not asked for again. `None` when [`JoinVm::can_join`] is false.
    fn confirm_join(&self, session: &Session<SignedIn>) -> Option<BoxFuture<Option<RoomId>>>;

    /// Ask the people of the room last looked up to let this account in, telling them `reason`
    /// unless it is blank. The GUI runs the future; the card says how it went. If somebody lets
    /// the account in, an invite arrives. `None` when [`JoinVm::can_ask`] is false.
    fn ask_to_join(&self, session: &Session<SignedIn>, reason: &str) -> Option<BoxFuture<()>>;

    /// Take that request back. `None` when [`JoinVm::can_take_back`] is false.
    fn take_back_request(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;

    /// Close the card. An answer still on its way is dropped; a join on its way still counts.
    fn close_join(&self);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(entry: Entry, joined: bool) -> RoomPreview {
        RoomPreview {
            room: RoomId::new("!room:example.org"),
            name: Arc::from("General"),
            topic: None,
            avatar: None,
            people: 3,
            space: false,
            entry,
            requests: Requests::Closed,
            joined,
        }
    }

    fn found(entry: Entry, joined: bool) -> JoinVm {
        JoinVm {
            room: Some(room(entry, joined)),
            ..JoinVm::default()
        }
    }

    #[test]
    fn an_invite_only_room_is_not_offered_unless_already_joined() {
        assert!(found(Entry::Open, false).can_join());
        assert!(found(Entry::Members, false).can_join());
        assert!(found(Entry::Unknown, false).can_join());
        assert!(!found(Entry::InviteOnly, false).can_join());
        assert!(found(Entry::InviteOnly, true).can_join());
    }

    #[test]
    fn joining_a_big_room_says_that_it_takes_a_while() {
        let line = |people| {
            let room = RoomPreview {
                people,
                ..room(Entry::Open, false)
            };
            JoinVm {
                room: Some(room),
                ..JoinVm::default()
            }
            .joining_line()
        };
        assert!(!line(30).contains("minutes"));
        assert!(line(20_000).contains("minutes"));
        assert!(JoinVm::default().joining_line().contains("minutes"));
    }

    #[test]
    fn a_failed_lookup_can_still_be_joined_but_a_bad_address_or_no_address_cannot() {
        let failed = |failure| JoinVm {
            failure: Some(failure),
            ..JoinVm::default()
        };
        assert!(failed(JoinFailure::NotFound).can_join());
        assert!(failed(JoinFailure::LookupFailed).can_join());
        assert!(!failed(JoinFailure::BadAddress).can_join());
        assert!(!JoinVm::default().can_join());
    }

    #[test]
    fn nothing_is_joined_while_a_request_runs() {
        let looking = JoinVm {
            looking: true,
            ..found(Entry::Open, false)
        };
        let joining = JoinVm {
            joining: true,
            ..found(Entry::Open, false)
        };
        assert!(!looking.can_join() && !joining.can_join());
    }

    #[test]
    fn asking_needs_a_room_that_takes_requests_and_nothing_under_way() {
        let card = |requests, joined| JoinVm {
            room: Some(RoomPreview {
                requests,
                ..room(Entry::InviteOnly, joined)
            }),
            ..JoinVm::default()
        };
        let open = card(Requests::Open, false);
        assert!(open.can_ask() && !open.can_take_back() && !open.can_join());
        let sent = card(Requests::Sent, false);
        assert!(!sent.can_ask() && sent.can_take_back());
        assert!(!card(Requests::Closed, false).can_ask());
        assert!(!card(Requests::Open, true).can_ask());
        assert!(!JoinVm { asking: true, ..open }.can_ask());
    }
}
