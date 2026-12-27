//! The one to-device port this crate talks through, in the style of [`crate::http::HttpPort`].
//!
//! The crate hands over the event type, the target user and device, and the JSON content. The
//! adapter in `photon-client` Olm-encrypts and sends it with `matrix-sdk`; the crate never
//! sees an Olm session. Decided overnight, review.

use std::fmt;
use std::future::Future;

use photon_platform::{MaybeSend, MaybeSync};

use crate::keys::Recipient;

/// One encrypted to-device message for one recipient device.
#[derive(Clone, PartialEq, Eq)]
pub struct ToDeviceMessage {
    pub event_type: String,
    pub user_id: String,
    pub device_id: String,
    /// May hold secrets (call keys). Never printed by `Debug`.
    pub content: serde_json::Value,
}

impl fmt::Debug for ToDeviceMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ToDeviceMessage")
            .field("event_type", &self.event_type)
            .field("user_id", &self.user_id)
            .field("device_id", &self.device_id)
            .field("content", &"<redacted>")
            .finish()
    }
}

/// The same encrypted to-device message for several devices.
#[derive(Clone, PartialEq, Eq)]
pub struct ToDeviceBatch {
    pub event_type: String,
    pub recipients: Vec<Recipient>,
    /// May hold secrets (call keys). Never printed by `Debug`.
    pub content: serde_json::Value,
}

impl ToDeviceBatch {
    /// The message as it goes to one of the recipients.
    #[must_use]
    pub fn message_for(&self, recipient: &Recipient) -> ToDeviceMessage {
        ToDeviceMessage {
            event_type: self.event_type.clone(),
            user_id: recipient.user_id.clone(),
            device_id: recipient.device_id.clone(),
            content: self.content.clone(),
        }
    }
}

impl fmt::Debug for ToDeviceBatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ToDeviceBatch")
            .field("event_type", &self.event_type)
            .field("recipients", &self.recipients)
            .field("content", &"<redacted>")
            .finish()
    }
}

/// One to-device message that arrived, already decrypted. The sender is the Olm-authenticated
/// device, never a claim from the content.
#[derive(Clone, PartialEq, Eq)]
pub struct ReceivedToDevice {
    pub event_type: String,
    pub user_id: String,
    pub device_id: String,
    /// May hold secrets (call keys). Never printed by `Debug`.
    pub content: serde_json::Value,
}

impl fmt::Debug for ReceivedToDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReceivedToDevice")
            .field("event_type", &self.event_type)
            .field("user_id", &self.user_id)
            .field("device_id", &self.device_id)
            .field("content", &"<redacted>")
            .finish()
    }
}

/// The message was not handed to the homeserver (no Olm session, device unknown, transport).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("to-device send failed: {reason}")]
pub struct ToDeviceError {
    /// A reason without content. The adapter must not put message content here.
    pub reason: String,
}

/// Encrypts and sends to-device messages.
pub trait ToDevicePort: MaybeSync {
    /// # Errors
    /// [`ToDeviceError`] when the message was not sent.
    fn send(
        &self,
        message: ToDeviceMessage,
    ) -> impl Future<Output = Result<(), ToDeviceError>> + MaybeSend;

    /// Sends the same content to every recipient of `batch`, each encrypted for that device
    /// alone, and says which devices did not get it. An adapter that can put them all in one
    /// request does so; without that they are sent one after another.
    ///
    /// # Errors
    /// [`ToDeviceError`] when nobody was sent it.
    fn send_batch(
        &self,
        batch: ToDeviceBatch,
    ) -> impl Future<Output = Result<Vec<Recipient>, ToDeviceError>> + MaybeSend {
        async move {
            let mut missed = Vec::new();
            for recipient in &batch.recipients {
                if let Err(error) = self.send(batch.message_for(recipient)).await {
                    tracing::debug!(%error, "one device of a batch was not sent the message");
                    missed.push(recipient.clone());
                }
            }
            Ok(missed)
        }
    }
}
