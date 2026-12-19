//! Threads.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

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

    fn poll_thread(&self) -> Option<ThreadUpdate> {
        self.next(|inbox| &inbox.thread)
    }

    fn close_thread(&self) {
        locked(&self.inbox.thread).clear();
        let _posted = self.actor.post(|port| async move { port.close_thread() });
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
}
