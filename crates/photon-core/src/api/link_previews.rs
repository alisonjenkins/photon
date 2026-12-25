//! [`LinkPreviewsApi`](photon_api) for [`Core`].

use std::sync::Arc;

use futures_util::future::join_all;
use photon_api::Observable;
use photon_api::link_previews::LinkPreviewsApi;
use photon_api::link_previews::LinkPreviewsVm;
use photon_api::link_previews::previewed_link;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use tracing::Instrument;

use crate::Core;
use crate::client_port::MessagesPort;
use crate::link_previews::Showing;
use crate::settings::sections::privacy::PrivacyPrefs;

impl<P: MessagesPort> LinkPreviewsApi for Core<P> {
    fn link_previews(&self) -> &Observable<LinkPreviewsVm> {
        self.link_previews.vm()
    }

    fn load_link_previews(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let prefs = self.settings.value::<PrivacyPrefs>().unwrap_or_default();
        let (timeline, thread) = (self.timeline.vm(), self.thread.vm());
        let rows = (timeline.version(), thread.version());
        let timeline = timeline.snapshot();
        // The client asks the room itself too before it tells the homeserver of a link.
        let encrypted = timeline.room.as_ref().is_some_and(|room| {
            self.rooms
                .with_encrypted(|rooms| rooms.encrypted.contains(room.as_str()))
        });
        let even_encrypted = prefs.link_previews_encrypted;
        let showing = Showing {
            room: timeline.room.clone(),
            allowed: prefs.link_previews && (even_encrypted || !encrypted),
            rows,
        };
        let batch = self.link_previews.next(showing, || {
            let thread = thread.snapshot();
            let in_thread = thread.rows.iter().filter(|_| thread.room == timeline.room);
            let links = timeline.rows.iter().chain(in_thread).rev();
            links.filter_map(previewed_link).cloned().collect()
        })?;
        let span = tracing::info_span!("link_previews.load", room = %batch.room);
        let asked: Vec<_> = batch
            .links
            .into_iter()
            .map(|link| {
                let page = self.port.link_preview(
                    batch.room.to_string(),
                    link.to_string(),
                    even_encrypted,
                );
                async move {
                    match page.await {
                        Ok(page) => Some((link, page?)),
                        Err(error) => {
                            tracing::debug!(%error, "a link has no preview");
                            None
                        }
                    }
                }
            })
            .collect();
        let shared = Arc::clone(&self.link_previews);
        let generation = batch.generation;
        Some(Box::pin(
            async move {
                let found = join_all(asked).await.into_iter().flatten().collect();
                shared.arrived(generation, found);
            }
            .instrument(span),
        ))
    }
}
