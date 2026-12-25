//! [`JoinRequestsApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use photon_api::UserId;
use photon_api::join_requests::Answer;
use photon_api::join_requests::JoinRequestsApi;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_client::Invited;
use photon_client::Moderation;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort + Clone + Send + 'static> JoinRequestsApi for Core<P> {
    fn answer_request(
        &self,
        _: &Session<SignedIn>,
        user: &UserId,
        answer: Answer,
    ) -> Option<BoxFuture<()>> {
        let (generation, room) = self.room_info.start_answer(user, answer)?;
        let span = tracing::info_span!("room_info.answer_request", %room, ?answer);
        let port = self.port.clone();
        let shared = Arc::clone(&self.room_info);
        let user = user.clone();
        Some(Box::pin(
            async move {
                let (room, person) = (room.to_string(), user.to_string());
                let taken = match answer {
                    // Someone who is there by now needs no invite.
                    Answer::LetIn => port
                        .invite_user(room, person, None)
                        .await
                        .map(|invited| invited != Invited::Banned),
                    Answer::Refuse => {
                        let remove = Moderation::Remove { reason: None };
                        port.moderate(room, person, remove).await.map(|()| true)
                    }
                };
                let taken = taken.unwrap_or_else(|error| {
                    tracing::warn!(%error, "request to join not answered");
                    false
                });
                shared.answer_ended(generation, &user, taken);
            }
            .instrument(span),
        ))
    }
}
