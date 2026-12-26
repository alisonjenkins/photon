//! A thread kept open on its own, such as in a window of its own, whichever room is open.

use crate::Observable;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;
use crate::timeline::FileToSend;
use crate::timeline::OutgoingMessage;
use crate::timeline::SendFileFailed;
use crate::timeline::ThreadVm;
use crate::timeline::TimelineError;

/// Keeping one thread open beside the open room and its thread.
pub trait ThreadWindowApi: Sized {
    /// The kept thread. Its room and root are `None` while none is kept, as after its room was
    /// left or the account signed out.
    fn kept_thread(&self) -> &Observable<ThreadVm>;

    /// Keep the open thread, in place of any kept before, and go back to the room it is in.
    /// False, and nothing changed, while no thread is open or its messages have not come.
    fn keep_thread(&self) -> bool;

    /// The user sees the open thread: mark it read up to its newest message. `None` when that
    /// was done already, or no thread is open. The GUI runs the future.
    fn mark_thread_read(&self) -> Option<BoxFuture<()>>;

    /// As [`Self::mark_thread_read`], for the kept thread.
    fn mark_kept_thread_read(&self) -> Option<BoxFuture<()>>;

    /// Stop keeping it.
    fn let_go_of_thread(&self);

    /// Send `file` to the kept thread, whatever thread `file` names. Otherwise as
    /// [`TimelineApi::send_file`](crate::timeline::TimelineApi::send_file).
    fn send_file_to_kept_thread(
        &self,
        session: &Session<SignedIn>,
        file: FileToSend,
    ) -> BoxFuture<Result<(), SendFileFailed>>;

    /// Send `message` to the kept thread, whatever thread `message` names.
    fn send_to_kept_thread(
        &self,
        session: &Session<SignedIn>,
        message: OutgoingMessage,
    ) -> BoxFuture<Result<(), TimelineError>>;
}
