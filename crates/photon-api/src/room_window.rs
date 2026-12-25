//! A room kept open on its own, such as in a window of its own, whichever other room is open.

use crate::Millis;
use crate::Observable;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;
use crate::timeline::FileToSend;
use crate::timeline::MarkRead;
use crate::timeline::OutgoingMessage;
use crate::timeline::SendFileFailed;
use crate::timeline::TimelineError;
use crate::timeline::TimelineVm;

/// Keeping one room open beside the open one.
pub trait RoomWindowApi: Sized {
    /// The kept room's messages. Its room is `None` while none is kept, as after the room was
    /// left or the account signed out.
    fn kept_room(&self) -> &Observable<TimelineVm>;

    /// Keep the open room, in place of any kept before; no room is open afterwards.
    ///
    /// False, and nothing changed, while no room is open, its messages have not come, or an
    /// older part of it is shown.
    fn keep_open_room(&self) -> bool;

    /// Stop keeping it.
    fn let_go_of_room(&self);

    /// The user can or cannot see the kept room now, as
    /// [`TimelineApi::focus_changed`](crate::timeline::TimelineApi::focus_changed) says it of
    /// the open one. It cannot be seen until this says so.
    fn kept_room_focused(&self, focused: bool);

    /// As [`TimelineApi::load_older`](crate::timeline::TimelineApi::load_older).
    fn load_older_in_kept_room(&self) -> Option<BoxFuture<()>>;

    /// As [`TimelineApi::mark_read`](crate::timeline::TimelineApi::mark_read).
    fn mark_kept_room_read(&self, now: Millis) -> MarkRead;

    /// Send `file` to the kept room, and to the thread it names.
    fn send_file_to_kept_room(
        &self,
        session: &Session<SignedIn>,
        file: FileToSend,
    ) -> BoxFuture<Result<(), SendFileFailed>>;

    /// Send `message` to the kept room.
    fn send_to_kept_room(
        &self,
        session: &Session<SignedIn>,
        message: OutgoingMessage,
    ) -> BoxFuture<Result<(), TimelineError>>;
}
