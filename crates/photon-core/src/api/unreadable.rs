//! [`UnreadableApi`](photon_api) for [`Core`].

use photon_api::EventId;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::unreadable::KeyAnswer;
use photon_api::unreadable::UnreadableApi;
use photon_client::KeyAsked;
use tracing::Instrument;

use crate::Core;
use crate::client_port::MessagesPort;

impl<P: MessagesPort> UnreadableApi for Core<P> {
    fn ask_for_key(&self, _: &Session<SignedIn>, event: &EventId) -> Option<BoxFuture<KeyAnswer>> {
        let room = self.timeline.vm().snapshot().room.clone()?;
        let asked = self.port.ask_for_key(room.to_string(), event.to_string());
        let event = event.clone();
        Some(Box::pin(
            async move {
                match asked.await {
                    Ok(KeyAsked::Found) => KeyAnswer::Found,
                    Ok(KeyAsked::Asked) => KeyAnswer::Asked,
                    Err(error) => {
                        tracing::warn!(%room, %event, %error, cause = ?std::error::Error::source(&error), "key not asked for");
                        KeyAnswer::Failed
                    }
                }
            }
            .instrument(tracing::info_span!("unreadable.ask_for_key")),
        ))
    }
}
