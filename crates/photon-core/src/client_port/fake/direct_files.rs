//! Files handed straight to somebody.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use photon_client::DirectPeer;
use photon_client::HeardDirectWord;
use photon_matrixrtc::direct_word::DirectWord;

use super::*;
use crate::client_port::DirectFilesPort;

/// Whom files go to, what came from them, and what they were told.
#[derive(Debug, Default)]
pub struct FakeDirectFiles {
    peer: Option<DirectPeer>,
    heard: VecDeque<HeardDirectWord>,
    told: Vec<(Vec<String>, DirectWord)>,
}

impl FakePort {
    fn direct_files(&self) -> std::sync::MutexGuard<'_, FakeDirectFiles> {
        self.direct_files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Every chat is with `peer`.
    pub fn chat_with(&self, peer: DirectPeer) {
        self.direct_files().peer = Some(peer);
    }

    /// Deliver `word` with the next poll, as sync does.
    pub fn deliver_direct_word(&self, word: HeardDirectWord) {
        self.direct_files().heard.push_back(word);
    }

    /// What was told since the last call, and to which devices.
    #[must_use]
    pub fn take_direct_words(&self) -> Vec<(Vec<String>, DirectWord)> {
        std::mem::take(&mut self.direct_files().told)
    }
}

impl DirectFilesPort for FakePort {
    fn direct_peer(
        &self,
        _room_id: String,
    ) -> BoxFuture<'static, Result<DirectPeer, ClientPortError>> {
        let peer = self.direct_files().peer.clone();
        Box::pin(async move {
            peer.ok_or(ClientPortError::Unsupported {
                operation: "Sending a file straight to somebody",
            })
        })
    }

    fn send_direct_word(
        &self,
        _user_id: String,
        devices: Vec<String>,
        word: DirectWord,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        self.direct_files().told.push((devices, word));
        Box::pin(std::future::ready(Ok(())))
    }

    fn poll_direct_word(&self) -> Option<HeardDirectWord> {
        self.direct_files().heard.pop_front()
    }
}
