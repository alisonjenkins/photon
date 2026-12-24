//! Messages to send later.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use crate::client_port::ScheduledPort;

impl ScheduledPort for RealPort {
    fn kept_scheduled(&self) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::kept_scheduled(&signed_in)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Reading the messages to send later",
                    source: Box::new(error),
                })
        })
    }

    fn keep_scheduled(
        &self,
        messages: Option<String>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::keep_scheduled(&signed_in, messages)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Keeping the messages to send later",
                    source: Box::new(error),
                })
        })
    }

    fn send_to_room(
        &self,
        message: OutgoingText,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let message = photon_client::RoomText {
                room_id: message.room_id,
                body: message.body,
                thread_root: message.thread_root,
                in_reply_to: message.in_reply_to,
                mentions: message.mentions,
                style: message.style,
            };
            let signed_in = inner.signed_in()?;
            photon_client::send_to_room(&signed_in, message)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Sending a message at its time",
                    source: Box::new(error),
                })
        })
    }
}
