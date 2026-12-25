//! Messages to send later.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use photon_core::client_port::OutgoingText;
use photon_core::client_port::ScheduledPort;

impl ScheduledPort for WebClientPort {
    fn kept_scheduled(&self) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        self.forward("Reading the messages to send later", |port| port.kept_scheduled())
    }

    fn keep_scheduled(
        &self,
        messages: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Keeping the messages to send later", |port| {
            port.keep_scheduled(messages)
        })
    }

    fn send_to_room(
        &self,
        message: OutgoingText,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.forward("Sending a message at its time", |port| port.send_to_room(message))
    }
}
