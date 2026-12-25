//! [`LinksApi`](photon_api) for [`Core`].

use std::sync::Arc;

use crate::Core;
use crate::bot_commands;
use crate::client_port::RoomsPort;
use crate::links;
use crate::qr;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::links::LinkGo;
use photon_api::links::LinksApi;
use photon_api::links::PermalinkFailed;
use photon_api::media::Picture;
use photon_api::rooms::Membership;
use tracing::Instrument;

impl<P: RoomsPort> LinksApi for Core<P> {
    #[tracing::instrument(name = "links.classify", skip_all)]
    fn classify_link(&self, href: &str) -> Option<LinkGo> {
        if let Some(command) = bot_commands::written_by(href) {
            return Some(LinkGo::Write(command.into()));
        }
        let Some(target) = links::classify(href) else {
            tracing::warn!("unsafe link not opened");
            return None;
        };
        let rooms = self.rooms.list().snapshot();
        let go = links::go(target, href, |room| {
            rooms
                .iter()
                .any(|row| row.id.as_str() == room && row.membership == Membership::Joined)
        });
        tracing::info!(in_photon = matches!(go, LinkGo::Room { .. } | LinkGo::Call(_)), "link classified");
        Some(go)
    }

    #[tracing::instrument(name = "links.permalink", skip_all)]
    fn copy_permalink(
        &self,
        room: &RoomId,
        event: &EventId,
    ) -> photon_api::session::BoxFuture<Result<Arc<str>, PermalinkFailed>> {
        let link = self
            .port
            .event_permalink(room.as_str().to_owned(), event.as_str().to_owned());
        Box::pin(
            async move {
                link.await.map(Arc::from).map_err(|error| {
                    tracing::warn!(%error, "permalink not made");
                    PermalinkFailed::Unreachable
                })
            }
            .in_current_span(),
        )
    }

    #[tracing::instrument(name = "links.room_link", skip_all)]
    fn copy_room_link(
        &self,
        room: &RoomId,
    ) -> photon_api::session::BoxFuture<Result<Arc<str>, PermalinkFailed>> {
        let link = self.port.room_permalink(room.as_str().to_owned());
        Box::pin(
            async move {
                link.await.map(Arc::from).map_err(|error| {
                    tracing::warn!(%error, "link to the room not made");
                    PermalinkFailed::Unreachable
                })
            }
            .in_current_span(),
        )
    }

    #[tracing::instrument(name = "links.room_code", skip_all)]
    fn room_link_code(
        &self,
        room: &RoomId,
    ) -> photon_api::session::BoxFuture<Result<Picture, PermalinkFailed>> {
        let link = self.copy_room_link(room);
        // A link is far shorter than the longest a code holds.
        Box::pin(async move {
            qr::picture(link.await?.as_bytes()).ok_or(PermalinkFailed::Unreachable)
        })
    }

    #[tracing::instrument(name = "links.call_link", skip_all)]
    fn copy_call_link(
        &self,
        room: &RoomId,
    ) -> photon_api::session::BoxFuture<Result<Arc<str>, PermalinkFailed>> {
        let link = self.copy_room_link(room);
        let room = room.clone();
        Box::pin(async move { Ok(links::call_link(&link.await?, room.as_str()).into()) })
    }
}
