//! Messages to send later.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use crate::client_port::ScheduledPort;
use crate::client_port::ThreadsPort;

impl ScheduledPort for FakePort {
    fn kept_scheduled(&self) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        let client = self.client.clone();
        Box::pin(async move {
            client
                .kept_scheduled()
                .map_err(|error| map_error("Reading the messages to send later", error))
        })
    }

    fn keep_scheduled(
        &self,
        messages: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("keep_scheduled");
        let client = self.client.clone();
        Box::pin(async move {
            client
                .keep_scheduled(messages)
                .map_err(|error| map_error("Keeping the messages to send later", error))
        })
    }

    fn send_to_room(
        &self,
        message: OutgoingText,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.log_request("send_to_room");
        self.send_message(message)
    }
}
