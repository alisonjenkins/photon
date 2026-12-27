//! Threads.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::RoomForum;
use photon_client::ThreadsPage;

use super::*;
use photon_core::client_port::{OutgoingText, ThreadsPort};

impl ThreadsPort for WebClientPort {
    fn open_thread(
        &self,
        room_id: String,
        root: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Opening the thread", move |port| {
            port.open_thread(room_id, root)
        })
    }

    fn threads(
        &self,
        room_id: String,
        mine: bool,
        from: Option<String>,
    ) -> BoxFuture<'static, Result<ThreadsPage, ClientPortError>> {
        self.forward("Listing the threads", move |port| {
            port.threads(room_id, mine, from)
        })
    }

    fn forum(
        &self,
        room_id: String,
        known: Option<RoomForum>,
    ) -> BoxFuture<'static, Result<RoomForum, ClientPortError>> {
        self.forward("Reading whether the room is a forum", move |port| {
            port.forum(room_id, known)
        })
    }

    fn set_forum(
        &self,
        room_id: String,
        on: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Making the room a forum", move |port| port.set_forum(room_id, on))
    }

    fn mark_thread_read(
        &self,
        room_id: String,
        root: String,
        private: bool,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Marking a thread read", move |port| {
            port.mark_thread_read(room_id, root, private)
        })
    }

    fn poll_thread(&self) -> Option<ThreadUpdate> {
        self.next(|inbox| &inbox.thread)
    }

    fn close_thread(&self) {
        locked(&self.inbox.thread).clear();
        let _posted = self.actor.post(|port| async move { port.close_thread() });
    }

    fn show_replies_in_rooms(&self, show: bool) {
        let _posted = self
            .actor
            .post(move |port| async move { port.show_replies_in_rooms(show) });
    }

    fn send_thread_text(
        &self,
        room_id: String,
        root: String,
        body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Replying in the thread", move |port| {
            port.send_thread_text(room_id, root, body)
        })
    }

    fn send_message(
        &self,
        message: OutgoingText,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Sending the message", move |port| {
            port.send_message(message)
        })
    }

    fn keep_thread(&self) -> bool {
        self.here().is_some_and(|port| port.keep_thread())
    }

    fn poll_kept_thread(&self) -> Option<ThreadUpdate> {
        self.here()?.poll_kept_thread()
    }

    fn let_go_of_thread(&self) {
        if let Some(port) = self.here() {
            port.let_go_of_thread();
        }
    }
}
