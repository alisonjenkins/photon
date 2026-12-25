//! [`InviteApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use photon_api::UserId;
use photon_api::invite::AlreadyThere;
use photon_api::invite::InviteApi;
use photon_api::invite::InviteFailure;
use photon_api::invite::InviteState;
use photon_api::invite::WhoIsThere;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_client::Invited;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort> InviteApi for Core<P> {
    fn invite(
        &self,
        _: &Session<SignedIn>,
        user: UserId,
        message: &str,
    ) -> Option<BoxFuture<bool>> {
        let (generation, room) = self.room_info.start_invite(&user)?;
        let span = tracing::info_span!("room_info.invite", %room);
        let message = message.trim();
        let message = (!message.is_empty()).then(|| message.to_owned());
        let answer = self
            .port
            .invite_user(room.to_string(), user.to_string(), message);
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

    fn read_who_is_there(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let (generation, room) = self.room_info.read_room()?;
        let span = tracing::info_span!("room_info.who_is_there", %room);
        let joined = self.port.room_members(room.to_string());
        let invited = self.port.invited_members(room.to_string());
        let shared = Arc::clone(&self.room_info);
        Some(Box::pin(
            async move {
                let (joined, invited) = futures_util::join!(joined, invited);
                let mut there = WhoIsThere::new();
                for (answer, how) in [
                    (invited, AlreadyThere::Invited),
                    (joined, AlreadyThere::Joined),
                ] {
                    match answer {
                        Ok(members) => there.extend(
                            members
                                .into_iter()
                                .map(|member| (UserId::new(member.user_id), how)),
                        ),
                        // The search works without: inviting them says that they are there.
                        Err(error) => tracing::warn!(%error, ?how, "members not read"),
                    }
                }
                shared.there_arrived(generation, there);
            }
            .instrument(span),
        ))
    }
}
