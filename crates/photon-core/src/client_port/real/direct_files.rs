//! Files handed straight to somebody.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::ClientToDevice;
use photon_client::DirectPeer;
use photon_client::HeardDirectWord;
use photon_client::address_servers;
use photon_client::direct_peer;
use photon_matrixrtc::direct_word::DirectWord;
use photon_matrixrtc::to_device::ToDeviceMessage;
use photon_matrixrtc::to_device::ToDevicePort as _;

use super::*;
use crate::client_port::DirectFilesPort;

/// What failed, for the log.
const SENDING: &str = "Sending a file straight to somebody";

impl DirectFilesPort for RealPort {
    fn direct_peer(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<DirectPeer, ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            direct_peer(&signed_in, &room_id)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: SENDING,
                    source: cause(&error),
                })
        })
    }

    fn send_direct_word(
        &self,
        user_id: String,
        devices: Vec<String>,
        word: DirectWord,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            let tell = ClientToDevice::new(inner.signed_in()?.client);
            let mut sent = Err(ClientPortError::Unsupported { operation: SENDING });
            for device_id in devices {
                let message = ToDeviceMessage {
                    event_type: DirectWord::event_type(),
                    user_id: user_id.clone(),
                    device_id,
                    content: word.content(),
                };
                match tell.send(message).await {
                    Ok(()) => sent = Ok(()),
                    // One of several devices may be long gone.
                    Err(error) if sent.is_err() => {
                        sent = Err(ClientPortError::Failed {
                            operation: SENDING,
                            source: cause(&error),
                        });
                    }
                    Err(error) => tracing::info!(%error, "one device was not told of a file"),
                }
            }
            sent
        })
    }

    fn poll_direct_word(&self) -> Option<HeardDirectWord> {
        self.inner.live().as_mut()?.direct_files.try_next()
    }

    fn address_servers(&self) -> BoxFuture<'static, Vec<String>> {
        let inner = Arc::clone(&self.inner);
        Box::pin(async move {
            match inner.signed_in() {
                Ok(signed_in) => address_servers(&signed_in).await,
                Err(_) => Vec::new(),
            }
        })
    }
}
