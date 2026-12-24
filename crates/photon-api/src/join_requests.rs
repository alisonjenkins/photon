//! People who ask to join a room, in the room's panel, and answering them.

use std::sync::Arc;

use crate::UserId;
use crate::session::{BoxFuture, Session, SignedIn};

/// Someone who asked to join the room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinRequest {
    pub user: UserId,
    /// Their name, else their user id.
    pub name: Arc<str>,
    /// An `mxc://` URI.
    pub avatar: Option<Arc<str>>,
    /// What they said about why, on one line.
    pub reason: Option<Arc<str>>,
}

/// What to do about a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Invite them, which they accept to come in.
    LetIn,
    /// They may ask again.
    Refuse,
}

/// The people who ask to join a room, for an account that can answer them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JoinRequestsVm {
    /// Empty for an account that can do nothing about them.
    pub people: Arc<[JoinRequest]>,
    /// This account has the power to refuse. Letting in takes the power to invite
    /// ([`crate::room_info::RoomInfoVm::may_invite`]).
    pub may_refuse: bool,
    /// Whose request an answer is on its way for.
    pub answering: Option<UserId>,
    /// The last answer was not taken.
    pub failed: bool,
}

/// Answering the people who ask to join the room whose panel is open
/// ([`crate::room_info::RoomInfoApi`]).
pub trait JoinRequestsApi: Sized {
    /// Answer `user`'s request. The GUI runs the future; the panel then shows how it went.
    /// `None` when `user` did not ask, this account has not the power, or an answer is still on
    /// its way.
    fn answer_request(
        &self,
        session: &Session<SignedIn>,
        user: &UserId,
        answer: Answer,
    ) -> Option<BoxFuture<()>>;
}
