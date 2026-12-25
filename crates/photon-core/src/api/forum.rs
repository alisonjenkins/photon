//! [`ForumApi`](photon_api) for [`Core`].

use std::sync::Arc;

use futures_util::future::Abortable;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::forum::ForumApi;
use photon_api::forum::ForumVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use tracing::Instrument;

use crate::Core;
use crate::client_port::ThreadsPort;
use crate::forum::Follow;
use crate::rooms::failure_of;

impl<P: ThreadsPort> ForumApi for Core<P> {
    fn forum(&self) -> &Observable<Option<ForumVm>> {
        self.forum.vm()
    }

    fn follow_forum(&self, _: &Session<SignedIn>, room: &RoomId) -> Option<BoxFuture<bool>> {
        let Follow {
            generation,
            known,
            stop,
        } = self.forum.follow(room)?;
        let next = Abortable::new(self.port.forum(room.to_string(), known), stop);
        let shared = Arc::clone(&self.forum);
        Some(Box::pin(
            async move {
                // Aborted: another room is followed.
                let Ok(answer) = next.await else {
                    return false;
                };
                shared.arrived(generation, answer)
            }
            .instrument(tracing::info_span!("forum.follow", %room)),
        ))
    }

    fn set_forum(&self, _: &Session<SignedIn>, on: bool) -> Option<BoxFuture<()>> {
        let (generation, room) = self.forum.change()?;
        let answer = self.port.set_forum(room.to_string(), on);
        let shared = Arc::clone(&self.forum);
        Some(Box::pin(
            async move {
                let failure = answer
                    .await
                    .err()
                    .map(|error| failure_of(&error, "Changing what the room is"));
                shared.changed(generation, failure);
            }
            .instrument(tracing::info_span!("forum.set", %room, on)),
        ))
    }

    fn more_posts(&self) -> Option<BoxFuture<()>> {
        let (generation, room, from) = self.forum.more()?;
        let page = self.port.threads(room.to_string(), false, Some(from));
        let shared = Arc::clone(&self.forum);
        Some(Box::pin(
            async move { shared.page(generation, page.await) }
                .instrument(tracing::info_span!("forum.more")),
        ))
    }
}
