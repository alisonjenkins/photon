//! [`ShowMediaApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::ProfilesPort;
use crate::rooms::failure_of;
use photon_api::Observable;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::show_media::ShowMedia;
use photon_api::show_media::ShowMediaApi;
use photon_api::show_media::ShowMediaVm;
use photon_client::ShowMedia as Kept;
use std::sync::Arc;
use tracing::Instrument;

impl<P: ProfilesPort> ShowMediaApi for Core<P> {
    fn show_media(&self) -> &Observable<ShowMediaVm> {
        self.show_media.vm()
    }

    fn read_show_media(&self, session: &Session<SignedIn>, ask: bool) -> BoxFuture<()> {
        let generation = self.show_media.reading(&session.user().user_id);
        let read = self.port.show_media(ask);
        let shared = Arc::clone(&self.show_media);
        let page = self.privacy_page();
        Box::pin(
            async move {
                let answer = read.await.map(shown);
                shared.read(
                    generation,
                    answer.map_err(|error| failure_of(&error, "Reading which pictures show")),
                );
                page.show();
            }
            .instrument(tracing::info_span!("show_media.read")),
        )
    }

    fn set_show_media(
        &self,
        _: &Session<SignedIn>,
        choice: ShowMedia,
    ) -> Option<BoxFuture<()>> {
        let generation = self.show_media.changing(choice)?;
        let page = self.privacy_page();
        page.show();
        let change = self.port.set_show_media(kept(choice));
        let shared = Arc::clone(&self.show_media);
        Some(Box::pin(
            async move {
                let failure = change
                    .await
                    .err()
                    .map(|error| failure_of(&error, "Changing which pictures show"));
                shared.changed(generation, failure);
                page.show();
            }
            .instrument(tracing::info_span!("show_media.set", ?choice)),
        ))
    }

    fn show_picture(&self, key: Arc<str>) {
        self.show_media.show(key);
    }
}

const fn shown(choice: Kept) -> ShowMedia {
    match choice {
        Kept::Always => ShowMedia::Always,
        Kept::Private => ShowMedia::Private,
        Kept::Never => ShowMedia::Never,
    }
}

const fn kept(choice: ShowMedia) -> Kept {
    match choice {
        ShowMedia::Always => Kept::Always,
        ShowMedia::Private => Kept::Private,
        ShowMedia::Never => Kept::Never,
    }
}
