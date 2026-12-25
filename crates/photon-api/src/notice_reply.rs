//! Answering a message from its desktop notification (B105), with the room closed.

use crate::RoomId;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;
use crate::timeline::NotificationKind;

/// What the core offers for it.
pub trait NoticeReplyApi: Sized {
    /// Send `text` to `room` as an answer to the message its last notice, of `kind`, was about,
    /// and mark the room read. In a thread when that message is in one.
    ///
    /// Says whether it was sent. What was not is added to the room's draft: a command such as
    /// `/leave`, which only the message box understands, and anything while Photon is locked.
    fn reply_to_notice(
        &self,
        session: &Session<SignedIn>,
        room: &RoomId,
        kind: NotificationKind,
        text: String,
    ) -> BoxFuture<bool>;
}
