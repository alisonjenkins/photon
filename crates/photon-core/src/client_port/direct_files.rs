//! Files handed straight to somebody.

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use photon_client::DirectPeer;
use photon_client::HeardDirectWord;
use photon_matrixrtc::direct_word::DirectWord;
use photon_platform::BoxFuture;

use super::*;

/// Files handed straight to somebody: the words the devices exchange about them.
/// Part of [`ClientPort`].
pub trait DirectFilesPort {
    /// The other person in the chat `room_id`, and the devices a file can go to.
    fn direct_peer(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<DirectPeer, ClientPortError>> {
        let _ = room_id;
        unsupported("Sending a file straight to somebody")
    }

    /// Tells `word` to `devices` of `user_id`, encrypted for each.
    fn send_direct_word(
        &self,
        user_id: String,
        devices: Vec<String>,
        word: DirectWord,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (user_id, devices, word);
        unsupported("Sending a file straight to somebody")
    }

    /// The next word that came, or `None` when nothing is waiting. Never blocks.
    fn poll_direct_word(&self) -> Option<HeardDirectWord> {
        None
    }

    /// The homeserver's servers that tell a computer how the internet sees it.
    fn address_servers(&self) -> BoxFuture<'static, Vec<String>> {
        Box::pin(std::future::ready(Vec::new()))
    }
}

fn unsupported<T>(operation: &'static str) -> BoxFuture<'static, Result<T, ClientPortError>> {
    Box::pin(async move { Err(ClientPortError::Unsupported { operation }) })
}

impl<T: DirectFilesPort + ?Sized> DirectFilesPort for std::sync::Arc<T> {
    fn direct_peer(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<DirectPeer, ClientPortError>> {
        T::direct_peer(self, room_id)
    }

    fn send_direct_word(
        &self,
        user_id: String,
        devices: Vec<String>,
        word: DirectWord,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        T::send_direct_word(self, user_id, devices, word)
    }

    fn poll_direct_word(&self) -> Option<HeardDirectWord> {
        T::poll_direct_word(self)
    }

    fn address_servers(&self) -> BoxFuture<'static, Vec<String>> {
        T::address_servers(self)
    }
}
