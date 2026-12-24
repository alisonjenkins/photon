//! [`IgnoreApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::ProfilesPort;
use crate::rooms::failure_of;
use crate::settings::sections::privacy as privacy_page;
use photon_api::Observable;
use photon_api::UserId;
use photon_api::ignore::IgnoreApi;
use photon_api::ignore::IgnoredVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use tracing::Instrument;

impl<P: ProfilesPort> IgnoreApi for Core<P> {
    fn ignored(&self) -> &Observable<IgnoredVm> {
        self.ignore.vm()
    }

    fn read_ignored(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        // Here and not with the page's own rows: its button needs a GUI that has the card.
        self.settings.show_more(
            privacy_page::PAGE.id,
            privacy_page::more_rows(&self.invite_block.shown()),
        );
        let generation = self.ignore.reading();
        let read = self.port.ignored_people();
        let shared = Arc::clone(&self.ignore);
        Box::pin(
            async move {
                let answer = read.await;
                shared.read(
                    generation,
                    answer.map_err(|error| failure_of(&error, "Reading who you ignore")),
                );
            }
            .instrument(tracing::info_span!("ignore.read")),
        )
    }

    fn set_ignored(
        &self,
        session: &Session<SignedIn>,
        user: UserId,
        ignored: bool,
    ) -> Option<BoxFuture<()>> {
        if user == session.user().user_id {
            tracing::debug!("nobody can ignore themselves");
            return None;
        }
        let generation = self.ignore.changing(user.clone())?;
        let change = self.port.set_ignored(user.to_string(), ignored);
        let shared = Arc::clone(&self.ignore);
        Some(Box::pin(
            async move {
                let answer = change.await;
                shared.changed(
                    generation,
                    answer.map_err(|error| failure_of(&error, "Changing who you ignore")),
                );
            }
            .instrument(tracing::info_span!("ignore.set", ignored)),
        ))
    }
}
