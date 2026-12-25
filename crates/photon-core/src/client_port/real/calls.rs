//! What a call needs from the account.

#![allow(
    clippy::wildcard_imports,
    reason = "a slice is a child of its port and shares the private helpers and imports of the port, which differ by target"
)]

use super::*;
use crate::client_port::CallsPort;
use futures_channel::mpsc::UnboundedReceiver;
use futures_channel::mpsc::UnboundedSender;
use std::collections::BTreeSet;

impl CallsPort for RealPort {
    fn call_account(&self) -> Result<photon_client::CallAccount, ClientPortError> {
        let (client, call_keys) = self
            .inner
            .live()
            .as_ref()
            .map(|live| (live.signed_in.client.clone(), live.call_keys.clone()))
            .ok_or(ClientPortError::NotSignedIn)?;
        photon_client::CallAccount::from_client(&client, call_keys)
            .map_err(|_| ClientPortError::NotSignedIn)
    }

    fn poll_call_alert(&self) -> Option<photon_client::CallAlert> {
        self.inner.live().as_mut()?.call_alerts.try_next()
    }

    fn announce_call(
        &self,
        room_id: String,
        intent: photon_client::CallIntent,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let signed_in = self.inner.live().as_ref().map(|live| live.signed_in.clone());
        Box::pin(async move {
            let signed_in = signed_in.ok_or(ClientPortError::NotSignedIn)?;
            photon_client::announce_call(&signed_in, &room_id, intent)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Ringing the others",
                    source: cause(&error),
                })
        })
    }

    fn taken_out(
        &self,
        room_id: String,
        mut told: UnboundedReceiver<String>,
    ) -> BoxFuture<'static, bool> {
        let signed_in = self.inner.live().as_ref().map(|live| live.signed_in.clone());
        Box::pin(async move {
            let Some(signed_in) = signed_in else {
                return false;
            };
            while let Some(user) = told.next().await {
                match photon_client::may_be_removed_by(&signed_in, &room_id, &user).await {
                    Ok(true) => return true,
                    Ok(false) => tracing::warn!("told to leave by somebody who may not"),
                    Err(error) => tracing::warn!(%error, "could not tell who may end this call"),
                }
            }
            false
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn call_files(&self, room_id: String) -> Option<Arc<dyn crate::client_port::CallFiles>> {
        Some(Arc::new(FilesOfRoom {
            port: self.clone(),
            room_id,
        }))
    }

    fn decline_call(
        &self,
        room_id: String,
        notification_id: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let signed_in = self.inner.live().as_ref().map(|live| live.signed_in.clone());
        Box::pin(async move {
            let signed_in = signed_in.ok_or(ClientPortError::NotSignedIn)?;
            photon_client::decline_call(&signed_in, &room_id, &notification_id)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Declining a call",
                    source: cause(&error),
                })
        })
    }

    fn follow_call_stage(
        &self,
        room_id: String,
        tell: UnboundedSender<photon_client::CallStage>,
    ) -> BoxFuture<'static, ()> {
        let signed_in = self.inner.live().as_ref().map(|live| live.signed_in.clone());
        Box::pin(async move {
            let Some(signed_in) = signed_in else {
                return;
            };
            if let Err(error) = photon_client::follow_call_stage(&signed_in, &room_id, tell).await {
                tracing::warn!(%error, "who may speak in the call is not known");
            }
        })
    }

    fn follow_call_groups(
        &self,
        room_id: String,
        tell: UnboundedSender<photon_client::CallGroups>,
    ) -> BoxFuture<'static, ()> {
        let signed_in = self.inner.live().as_ref().map(|live| live.signed_in.clone());
        Box::pin(async move {
            let Some(signed_in) = signed_in else {
                return;
            };
            if let Err(error) = photon_client::follow_call_groups(&signed_in, &room_id, tell).await {
                tracing::warn!(%error, "the breakout rooms of the call are not known");
            }
        })
    }

    fn set_call_groups(
        &self,
        room_id: String,
        groups: photon_client::CallGroups,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let signed_in = self.inner.live().as_ref().map(|live| live.signed_in.clone());
        Box::pin(async move {
            let signed_in = signed_in.ok_or(ClientPortError::NotSignedIn)?;
            photon_client::set_call_groups(&signed_in, &room_id, &groups)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Changing the breakout rooms",
                    source: cause(&error),
                })
        })
    }

    fn set_call_stage(
        &self,
        room_id: String,
        invited: Option<BTreeSet<String>>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let signed_in = self.inner.live().as_ref().map(|live| live.signed_in.clone());
        Box::pin(async move {
            let signed_in = signed_in.ok_or(ClientPortError::NotSignedIn)?;
            photon_client::set_call_stage(&signed_in, &room_id, invited)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Changing who may speak",
                    source: cause(&error),
                })
        })
    }

    fn poll_call_reaction(&self) -> Option<photon_client::CallReaction> {
        self.inner.live().as_mut()?.call_reactions.try_next()
    }

    fn poll_trust_changed(&self) -> bool {
        let mut live = self.inner.live();
        live.as_mut().is_some_and(|live| live.trust.try_changed())
    }

    fn call_device_trust(
        &self,
        devices: Vec<(String, String)>,
    ) -> BoxFuture<'static, Result<Vec<(String, photon_api::call_trust::CallTrust)>, ClientPortError>> {
        let signed_in = self.inner.live().as_ref().map(|live| live.signed_in.clone());
        Box::pin(async move {
            let signed_in = signed_in.ok_or(ClientPortError::NotSignedIn)?;
            photon_client::call_device_trust(&signed_in.client, devices)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Checking who is in the call",
                    source: cause(&error),
                })
        })
    }

    fn tell_call(
        &self,
        room_id: String,
        words: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let signed_in = self.inner.live().as_ref().map(|live| live.signed_in.clone());
        Box::pin(async move {
            let signed_in = signed_in.ok_or(ClientPortError::NotSignedIn)?;
            photon_client::tell_call(&signed_in, &room_id, &words)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Telling the call's room",
                    source: cause(&error),
                })
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn file_fetcher(&self) -> Result<crate::client_port::FileFetcher, ClientPortError> {
        let signed_in = self.inner.live().as_ref().map(|live| live.signed_in.clone());
        let client = signed_in.ok_or(ClientPortError::NotSignedIn)?.client;
        Ok(Arc::new(move |url: String, take| {
            let client = client.clone();
            Box::pin(async move {
                photon_client::download(&client, &url, take)
                    .await
                    .map_err(|error| ClientPortError::Failed {
                        operation: "Fetching a file",
                        source: cause(&error),
                    })
            })
        }))
    }

    fn ring_person(
        &self,
        room_id: String,
        user_id: String,
        intent: photon_client::CallIntent,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let signed_in = self.inner.live().as_ref().map(|live| live.signed_in.clone());
        Box::pin(async move {
            let signed_in = signed_in.ok_or(ClientPortError::NotSignedIn)?;
            photon_client::ring_person(&signed_in, &room_id, &user_id, intent)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Ringing someone",
                    source: cause(&error),
                })
        })
    }

    fn raised_hands(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<Vec<photon_client::RaisedHand>, ClientPortError>> {
        let signed_in = self.inner.live().as_ref().map(|live| live.signed_in.clone());
        Box::pin(async move {
            let signed_in = signed_in.ok_or(ClientPortError::NotSignedIn)?;
            photon_client::raised_hands(&signed_in, &room_id)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Looking up raised hands",
                    source: cause(&error),
                })
        })
    }

    fn raise_hand(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<photon_client::RaisedHand, ClientPortError>> {
        let signed_in = self.inner.live().as_ref().map(|live| live.signed_in.clone());
        Box::pin(async move {
            let signed_in = signed_in.ok_or(ClientPortError::NotSignedIn)?;
            photon_client::raise_hand(&signed_in, &room_id)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Raising a hand",
                    source: cause(&error),
                })
        })
    }

    fn lower_hand(
        &self,
        room_id: String,
        hand: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let signed_in = self.inner.live().as_ref().map(|live| live.signed_in.clone());
        Box::pin(async move {
            let signed_in = signed_in.ok_or(ClientPortError::NotSignedIn)?;
            photon_client::lower_hand(&signed_in, &room_id, &hand)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Lowering a hand",
                    source: cause(&error),
                })
        })
    }

    fn send_call_reaction(
        &self,
        room_id: String,
        emoji: String,
        name: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let signed_in = self.inner.live().as_ref().map(|live| live.signed_in.clone());
        Box::pin(async move {
            let signed_in = signed_in.ok_or(ClientPortError::NotSignedIn)?;
            photon_client::react_in_call(&signed_in, &room_id, &emoji, &name)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Sending a reaction",
                    source: cause(&error),
                })
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct FilesOfRoom {
    port: RealPort,
    room_id: String,
}

#[cfg(not(target_arch = "wasm32"))]
impl crate::client_port::CallFiles for FilesOfRoom {
    fn file_of(
        &self,
        event_id: String,
    ) -> BoxFuture<'static, Result<Option<photon_client::SentFile>, ClientPortError>> {
        let (inner, room_id) = (Arc::clone(&self.port.inner), self.room_id.clone());
        Box::pin(async move {
            let signed_in = inner.signed_in()?;
            photon_client::file_of(&signed_in, &room_id, &event_id)
                .await
                .map_err(|error| ClientPortError::Failed {
                    operation: "Reading a file's message",
                    source: cause(&error),
                })
        })
    }

    fn fetch(
        &self,
        media: photon_client::Media,
    ) -> BoxFuture<'static, Result<Vec<u8>, ClientPortError>> {
        use crate::client_port::MessagesPort as _;

        self.port.fetch_media(media, photon_client::MediaSize::Full)
    }
}
