//! [`RoomNotifyApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::RoomsPort;
use crate::room_alerts;
use photon_api::RoomId;
use photon_api::room_notify::NotifyMode;
use photon_api::room_notify::RoomAlerts;
use photon_api::room_notify::RoomNotifyApi;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use tracing::Instrument;

impl<P: RoomsPort> RoomNotifyApi for Core<P> {
    fn set_room_notify(
        &self,
        _: &Session<SignedIn>,
        room: RoomId,
        choice: Option<NotifyMode>,
    ) -> Option<BoxFuture<bool>> {
        let ticket = self.room_info.start_notify(&room, choice)?;
        let span = tracing::info_span!("room_notify.save", %room, ?choice);
        let save = self.port.set_room_notify(room.to_string(), choice);
        let shared = Arc::clone(&self.room_info);
        Some(Box::pin(
            async move {
                let saved = save
                    .await
                    .inspect_err(|error| tracing::warn!(%error, "room notifications not changed"))
                    .is_ok();
                shared.notify_ended(ticket, saved);
                saved
            }
            .instrument(span),
        ))
    }

    fn set_room_alerts(&self, room: &RoomId, alerts: RoomAlerts) {
        room_alerts::set(&self.settings, room, alerts);
        self.room_info.show_alerts(room, alerts);
    }
}
