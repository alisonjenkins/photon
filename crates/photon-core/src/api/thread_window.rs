//! [`ThreadWindowApi`](photon_api) for [`Core`].

use photon_api::Observable;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::thread_window::ThreadWindowApi;
use photon_api::timeline::FileToSend;
use photon_api::timeline::OutgoingMessage;
use photon_api::timeline::SendFileFailed;
use photon_api::timeline::ThreadVm;
use photon_api::timeline::TimelineError;
use tracing::Instrument;

use crate::Core;
use crate::client_port::ThreadsPort;
use crate::thread::ThreadRef;
use crate::timeline::outgoing_text;

impl<P: ThreadsPort> Core<P> {
    /// Mark `thread`, which is on show, read up to its newest reply.
    fn read_thread(&self, thread: ThreadRef) -> BoxFuture<()> {
        let private = !self.read_receipts_shown();
        let marked = self.port.mark_thread_read(thread.room, thread.root, private);
        Box::pin(
            async move {
                if let Err(error) = marked.await {
                    // The next reply marks it again.
                    tracing::debug!(%error, "the thread was not marked read");
                }
            }
            .instrument(tracing::info_span!("thread.mark_read")),
        )
    }
}

impl<P: ThreadsPort + Clone + Send + 'static> ThreadWindowApi for Core<P> {
    fn kept_thread(&self) -> &Observable<ThreadVm> {
        self.kept_thread.vm()
    }

    fn keep_thread(&self) -> bool {
        let thread = self.thread.vm().snapshot();
        if thread.root.is_none() || thread.loading || !self.port.keep_thread() {
            return false;
        }
        self.thread.move_to(&self.kept_thread)
    }

    fn mark_thread_read(&self) -> Option<BoxFuture<()>> {
        self.thread.begin_reading().map(|thread| self.read_thread(thread))
    }

    fn mark_kept_thread_read(&self) -> Option<BoxFuture<()>> {
        self.kept_thread.begin_reading().map(|thread| self.read_thread(thread))
    }

    fn let_go_of_thread(&self) {
        self.port.let_go_of_thread();
        self.kept_thread.close();
    }

    fn send_file_to_kept_thread(
        &self,
        _: &Session<SignedIn>,
        file: FileToSend,
    ) -> BoxFuture<Result<(), SendFileFailed>> {
        let kept = self.kept_thread.vm().snapshot();
        let (Some(room), Some(event)) = (kept.room.clone(), kept.root.clone()) else {
            return Box::pin(std::future::ready(Err(SendFileFailed::NoRoomOpen)));
        };
        let file = FileToSend {
            thread_root: Some(event),
            ..file
        };
        self.send_file_to(room.to_string(), file)
    }

    fn send_to_kept_thread(
        &self,
        _: &Session<SignedIn>,
        message: OutgoingMessage,
    ) -> BoxFuture<Result<(), TimelineError>> {
        let kept = self.kept_thread.vm().snapshot();
        let (Some(room), Some(event)) = (kept.room.clone(), kept.root.clone()) else {
            return Box::pin(std::future::ready(Err(TimelineError::NoRoomOpen)));
        };
        let message = OutgoingMessage {
            thread_root: Some(event),
            ..message
        };
        let sent = self
            .port
            .send_message(outgoing_text(room.to_string(), message));
        Box::pin(
            async move {
                sent.await.map_err(|error| {
                    tracing::warn!(room_id = %room, %error, cause = ?std::error::Error::source(&error), "message not sent");
                    TimelineError::Failed {
                        operation: "Sending the message",
                    }
                })
            }
            .instrument(tracing::info_span!("thread_window.send")),
        )
    }
}
