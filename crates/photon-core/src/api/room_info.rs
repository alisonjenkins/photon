//! [`RoomInfoApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use crate::room_alerts;
use crate::room_info::Follow;
use futures_util::future::Abortable;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::addresses::AddressesVm;
use photon_api::edit_room::RoomEditPowers;
use photon_api::invite::InviteState;
use photon_api::join_requests::JoinRequestsVm;
use photon_api::room_info::RoomInfoApi;
use photon_api::room_info::RoomInfoVm;
use photon_api::rooms::RoomKind;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort> RoomInfoApi for Core<P> {
    fn room_info(&self) -> &Observable<Option<RoomInfoVm>> {
        self.room_info.vm()
    }

    #[tracing::instrument(name = "room_info.open", skip_all, fields(%room))]
    fn open_room_info(&self, _: &Session<SignedIn>, room: RoomId) -> Option<BoxFuture<bool>> {
        let rows = self.rooms.list().snapshot();
        let Some(row) = rows.iter().find(|row| row.id == room) else {
            tracing::warn!("room panel ignored: the room is not in the list");
            return None;
        };
        let read = self.port.room_details(room.to_string(), None);
        let generation = self.room_info.open(RoomInfoVm {
            name: Arc::clone(&row.name),
            topic: None,
            avatar: row.avatar.clone(),
            encrypted: None,
            access: None,
            spaces: Arc::default(),
            rules: Arc::default(),
            addresses: AddressesVm::default(),
            people: None,
            bots: 0,
            direct: row.kind == RoomKind::Direct,
            loading: true,
            failed: false,
            may: RoomEditPowers::default(),
            saving: false,
            save_failure: None,
            may_invite: false,
            invite: InviteState::Idle,
            there: Arc::default(),
            requests: JoinRequestsVm::default(),
            notify: None,
            notify_saving: false,
            notify_failed: false,
            alerts: room_alerts::of(&self.settings, &room),
            room,
        });
        let shared = Arc::clone(&self.room_info);
        let rooms = Arc::clone(&self.rooms);
        Some(Box::pin(
            async move { shared.arrived(generation, read.await, &rooms.list().snapshot()) }
                .instrument(tracing::info_span!("room_info.read")),
        ))
    }

    fn follow_room_info(&self) -> Option<BoxFuture<bool>> {
        let Follow {
            generation,
            room_id,
            known,
            stop,
        } = self.room_info.follow()?;
        let next = Abortable::new(self.port.room_details(room_id, Some(known)), stop);
        let shared = Arc::clone(&self.room_info);
        let rooms = Arc::clone(&self.rooms);
        Some(Box::pin(
            async move {
                // Aborted: the panel closed or shows another room.
                let Ok(answer) = next.await else {
                    return false;
                };
                shared.arrived(generation, answer, &rooms.list().snapshot())
            }
            .instrument(tracing::info_span!("room_info.follow")),
        ))
    }

    #[tracing::instrument(name = "room_info.close", skip_all)]
    fn close_room_info(&self) {
        self.room_info.close();
    }
}
