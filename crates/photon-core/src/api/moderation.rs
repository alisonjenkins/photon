//! [`ModerationApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use crate::moderation::Person;
use crate::rooms::failure_of;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::moderation::ModerationApi;
use photon_api::moderation::ModerationStep;
use photon_api::moderation::ModerationVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort> ModerationApi for Core<P> {
    fn moderation(&self) -> &Observable<Option<ModerationVm>> {
        self.moderation.vm()
    }

    #[tracing::instrument(name = "moderation.open", skip_all, fields(%room))]
    fn open_moderation(
        &self,
        session: &Session<SignedIn>,
        room: RoomId,
        user: UserId,
    ) -> Option<BoxFuture<()>> {
        let rows = self.rooms.list().snapshot();
        let Some(row) = rows.iter().find(|row| row.id == room) else {
            tracing::debug!("the room is not in the list; nobody to moderate in it");
            return None;
        };
        let generation = self.moderation.open(Person {
            room_name: Arc::clone(&row.name),
            is_me: user == session.user().user_id,
            room: room.clone(),
            user: user.clone(),
        })?;
        let read = self.port.member_powers(room.to_string(), user.to_string());
        let shared = Arc::clone(&self.moderation);
        Some(Box::pin(
            async move {
                match read.await {
                    Ok(powers) => shared.arrived(generation, powers),
                    Err(error) => {
                        tracing::warn!(%error, "place in the room not read; nothing is offered");
                    }
                }
            }
            .instrument(tracing::info_span!("moderation.read")),
        ))
    }

    fn ask_moderation(&self, step: ModerationStep) {
        self.moderation.ask(step);
    }

    fn confirm_moderation(&self, _: &Session<SignedIn>, reason: &str) -> Option<BoxFuture<()>> {
        let confirmed = self.moderation.confirm(reason)?;
        let span = tracing::info_span!("moderation.step", room = %confirmed.room);
        let answer = self.port.moderate(
            confirmed.room.to_string(),
            confirmed.user.to_string(),
            confirmed.moderation.clone(),
        );
        let shared = Arc::clone(&self.moderation);
        let members = Arc::clone(&self.members);
        Some(Box::pin(
            async move {
                let failure = answer
                    .await
                    .err()
                    .map(|error| failure_of(&error, "Changing their place in the room"));
                if failure.is_none() {
                    members.moderated(&confirmed.room, &confirmed.user, &confirmed.moderation);
                }
                shared.ended(&confirmed, failure);
            }
            .instrument(span),
        ))
    }

    fn drop_moderation(&self) {
        self.moderation.drop_question();
    }

    fn close_moderation(&self) {
        self.moderation.close();
    }
}
