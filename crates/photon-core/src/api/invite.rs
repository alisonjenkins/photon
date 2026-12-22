//! [`InviteApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use photon_api::UserId;
use photon_api::invite::InviteApi;
use photon_api::invite::InviteFailure;
use photon_api::invite::InviteState;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_client::Invited;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort> InviteApi for Core<P> {
    fn invite(&self, _: &Session<SignedIn>, user: UserId) -> Option<BoxFuture<bool>> {
        let (generation, room) = self.room_info.start_invite(&user)?;
        let span = tracing::info_span!("room_info.invite", %room);
        let answer = self.port.invite_user(room.to_string(), user.to_string());
        let shared = Arc::clone(&self.room_info);
        Some(Box::pin(
            async move {
                let failure = match answer.await {
                    Ok(Invited::Sent) => None,
                    Ok(Invited::AlreadyThere) => Some(InviteFailure::AlreadyThere),
                    Ok(Invited::Banned) => Some(InviteFailure::Banned),
                    Err(error) => {
                        tracing::warn!(%error, "nobody invited");
                        Some(InviteFailure::Failed)
                    }
                };
                let sent = failure.is_none();
                let state = match failure {
                    None => InviteState::Sent(user),
                    Some(why) => InviteState::Failed(user, why),
                };
                shared.invite_ended(generation, state);
                sent
            }
            .instrument(span),
        ))
    }
}
