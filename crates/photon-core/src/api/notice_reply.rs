//! [`NoticeReplyApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::RoomId;
use photon_api::jump::JumpApi;
use photon_api::notice_reply::NoticeReplyApi;
use photon_api::rooms::Membership;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::timeline::NotificationKind;
use photon_api::timeline::OutgoingMessage;
use tracing::Instrument;

use super::room_menu::read_to_end;
use crate::Core;
use crate::client_port::RoomsPort;
use crate::client_port::ScheduledPort;
use crate::client_port::TimelinePort;
use crate::commands;
use crate::timeline::outgoing_text;

impl<P: RoomsPort + ScheduledPort + TimelinePort + Clone + Send + Sync + 'static> Core<P> {
    /// `text` as the message to send to `room`, unless it may not go.
    fn answer(&self, room: &RoomId, kind: NotificationKind, text: &str) -> Option<OutgoingMessage> {
        let text = text.trim();
        if text.is_empty() || self.events.lock().is_locked() {
            tracing::info!("an answer to a notice was not sent: Photon is locked, or it is empty");
            return None;
        }
        self.rooms
            .list()
            .snapshot()
            .iter()
            .find(|row| row.id == *room && row.membership == Membership::Joined)?;
        let message = OutgoingMessage::text(text);
        if commands::read(&message, room, true).is_some() {
            tracing::info!("an answer to a notice was not sent: it is a command");
            return None;
        }
        Some(OutgoingMessage {
            in_reply_to: self.notified_message(room, kind),
            ..commands::written(message)
        })
    }
}

impl<P: RoomsPort + ScheduledPort + TimelinePort + Clone + Send + Sync + 'static> NoticeReplyApi
    for Core<P>
{
    fn reply_to_notice(
        &self,
        _: &Session<SignedIn>,
        room: &RoomId,
        kind: NotificationKind,
        text: String,
    ) -> BoxFuture<bool> {
        let span = tracing::info_span!("notification.reply", %room);
        let sending = span
            .in_scope(|| self.answer(room, kind, &text))
            .map(|answer| {
                self.port
                    .send_to_room(outgoing_text(room.to_string(), answer))
            });
        let port = self.port.clone();
        let private = !self.read_receipts_shown();
        let rooms = Arc::clone(&self.rooms);
        let timeline = Arc::clone(&self.timeline);
        let scheduled = Arc::clone(&self.scheduled);
        let session = scheduled.session();
        let composer = self.composer();
        let room = room.clone();
        Box::pin(
            async move {
                let sent = match sending {
                    Some(sending) => sending.await.map_err(|error| {
                        tracing::warn!(%error, cause = ?std::error::Error::source(&error), "an answer to a notice was not sent");
                    }),
                    None => Err(()),
                };
                if sent.is_ok() {
                    read_to_end(port, &rooms, &timeline, &room, private).await;
                } else if scheduled.session() == session && !text.trim().is_empty() {
                    composer.put_text(room, text.trim());
                }
                sent.is_ok()
            }
            .instrument(span),
        )
    }
}
