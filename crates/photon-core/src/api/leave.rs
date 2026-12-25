//! [`LeaveApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use crate::leave::LeaveRoom;
use crate::moderation::ADMIN;
use crate::rooms::failure_of;
use crate::settings::sections::calls::holds_call;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::leave::LeaveApi;
use photon_api::leave::LeaveVm;
use photon_api::rooms::RoomKind;
use photon_api::rooms::RoomsFailure;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_client::Moderation;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort + Clone + Send + 'static> LeaveApi for Core<P> {
    fn leaving(&self) -> &Observable<Option<LeaveVm>> {
        self.leave.vm()
    }

    #[tracing::instrument(name = "leave.ask", skip_all, fields(%room))]
    fn ask_leave(&self, session: &Session<SignedIn>, room: RoomId) -> Option<BoxFuture<()>> {
        let rows = self.rooms.list().snapshot();
        let Some(row) = rows.iter().find(|row| row.id == room) else {
            tracing::warn!("leave ignored: the room is not in the list");
            return None;
        };
        let call = self.calls.vm().snapshot();
        let generation = self.leave.open(LeaveRoom {
            name: Arc::clone(&row.name),
            direct: row.kind == RoomKind::Direct,
            in_call: holds_call(&call) && call.room.as_ref() == Some(&room),
            room: room.clone(),
        })?;
        let read = self.port.room_members(room.to_string());
        let own = session.user().user_id.clone();
        let shared = Arc::clone(&self.leave);
        Some(Box::pin(
            async move { shared.checked(generation, read.await, &own) }
                .instrument(tracing::info_span!("leave.check")),
        ))
    }

    fn confirm_leave(
        &self,
        _: &Session<SignedIn>,
    ) -> Option<BoxFuture<Result<RoomId, RoomsFailure>>> {
        let room = self.leave.confirm()?;
        let span = tracing::info_span!("leave.room", %room);
        let port = self.port.clone();
        let card = Arc::clone(&self.leave);
        let rooms = Arc::clone(&self.rooms);
        let timeline = Arc::clone(&self.timeline);
        let thread = Arc::clone(&self.thread);
        let kept_thread = Arc::clone(&self.kept_thread);
        let kept_room = Arc::clone(&self.kept_room);
        let calls = Arc::clone(&self.calls);
        let members = Arc::clone(&self.members);
        let moderation = Arc::clone(&self.moderation);
        let room_info = Arc::clone(&self.room_info);
        Some(Box::pin(
            async move {
                // Asked here, not above: some ports send at once, and a GUI may have this
                // future wait for a call to end first.
                if let Err(error) = port.leave_room(room.to_string()).await {
                    let failure = failure_of(&error, "Leaving the room");
                    card.ended(&room, Some(failure.clone()));
                    return Err(failure);
                }
                tracing::info!("room left");
                rooms.left(&room);
                calls.forget_room(&room);
                members.close_room(&room);
                moderation.close_room(&room);
                room_info.close_room(&room);
                kept_thread.close_room(&room);
                if kept_room.shows(&room) {
                    kept_room.show_room(None, 0);
                }
                if timeline.shows(&room) {
                    thread.close();
                    timeline.show_room(None, 0);
                }
                card.ended(&room, None);
                Ok(room)
            }
            .instrument(span),
        ))
    }

    fn hand_over(&self, _: &Session<SignedIn>, user: &UserId) -> Option<BoxFuture<()>> {
        let (generation, room) = self.leave.hand_over(user)?;
        let span = tracing::info_span!("leave.hand_over", %room);
        let level = Moderation::SetLevel(ADMIN);
        let asked = self
            .port
            .moderate(room.to_string(), user.to_string(), level.clone());
        let card = Arc::clone(&self.leave);
        let members = Arc::clone(&self.members);
        let user = user.clone();
        Some(Box::pin(
            async move {
                let failure = asked
                    .await
                    .err()
                    .map(|error| failure_of(&error, "Making them an admin"));
                if failure.is_none() {
                    tracing::info!("the room has another admin");
                    members.moderated(&room, &user, &level);
                }
                card.handed_over(generation, &user, failure);
            }
            .instrument(span),
        ))
    }

    fn keep_room(&self) {
        self.leave.keep();
    }
}
