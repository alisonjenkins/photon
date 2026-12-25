//! Being called (spec 021 T010).
//!
//! The core hears that someone started a call and shows it in [`RingingVm`] while it rings. A
//! call stops ringing by itself: answered or declined here or on another device, given up by
//! the caller, or out of time. The GUI shows a card for each, over whatever else is open.

use photon_text::tr;
use std::sync::Arc;

use crate::session::{BoxFuture, Session, SignedIn};
use crate::{Observable, RoomId, UserId};

/// What the caller says the call is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CallKind {
    Voice,
    Video,
}

impl CallKind {
    /// The line under the caller's name.
    #[must_use]
    pub fn incoming(self) -> &'static str {
        match self {
            Self::Voice => tr!("Incoming voice call"),
            Self::Video => tr!("Incoming video call"),
        }
    }
}

/// A call that rings now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomingCallVm {
    /// The room the call is in. At most one call rings per room.
    pub room: RoomId,
    pub caller: UserId,
    pub caller_name: Arc<str>,
    /// The caller's picture, for [`MediaApi::picture`](crate::media::MediaApi::picture).
    pub caller_avatar: Option<Arc<str>>,
    pub kind: CallKind,
}

/// The call Photon closed in, which others are still in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutOffCallVm {
    pub room: RoomId,
    pub room_name: Arc<str>,
    /// How many people other than the user are in the call.
    pub others: usize,
    /// What the user had joined it as.
    pub kind: CallKind,
}

/// The calls that wait for an answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RingingVm {
    /// The calls that ring now, the newest first.
    pub calls: Arc<[IncomingCallVm]>,
    /// The call to offer again after a restart. Joining any call takes the offer away.
    pub cut_off: Option<CutOffCallVm>,
}

/// What became of a call the user started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutgoingState {
    Ringing,
    Declined,
    NoAnswer,
}

/// A call the user started in a chat with one other person, who is not in it yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingCallVm {
    pub room: RoomId,
    /// What the chat is called: the other person's name.
    pub name: Arc<str>,
    pub state: OutgoingState,
}

impl OutgoingCallVm {
    /// The line that says how the call stands.
    #[must_use]
    pub fn line(&self) -> String {
        let name = &self.name;
        match self.state {
            OutgoingState::Ringing => tr!("Ringing {name}\u{2026}", name = name),
            OutgoingState::Declined => tr!("{name} declined the call.", name = name),
            OutgoingState::NoAnswer => tr!("{name} did not answer.", name = name),
        }
    }
}

/// What the core offers for being called, and for calling.
pub trait RingingApi: Sized {
    fn ringing(&self) -> &Observable<RingingVm>;

    /// The call the user started and waits in alone; `None` once someone else is in it.
    fn outgoing_call(&self) -> &Observable<Option<OutgoingCallVm>>;

    /// Take in what the homeserver reported about calls since the last time. Never blocks.
    ///
    /// Returns a future when a call starts to ring and nothing rang before: the GUI runs it to
    /// its end. It repeats the ringtone and stops each call as its time runs out.
    fn poll_ringing(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;

    /// Decline the call that rings in `room`. It stops at once here; the future tells the
    /// caller and this account's other devices.
    fn decline_call(&self, session: &Session<SignedIn>, room: &RoomId) -> BoxFuture<()>;

    /// Do not go back into the call in [`RingingVm::cut_off`]; it is not offered again.
    fn dismiss_cut_off_call(&self);
}
