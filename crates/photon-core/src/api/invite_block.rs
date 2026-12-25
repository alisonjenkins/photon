//! [`InviteBlockApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::ProfilesPort;
use crate::rooms::failure_of;
use crate::settings::sections::privacy::MoreRows;
use photon_api::invite_block::InviteBlockApi;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use std::sync::Arc;
use tracing::Instrument;

impl<P: ProfilesPort> InviteBlockApi for Core<P> {
    fn read_invite_block(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        let generation = self.invite_block.reading();
        let read = self.port.invites_blocked();
        let shared = Arc::clone(&self.invite_block);
        let page = self.privacy_page();
        Box::pin(
            async move {
                let answer = read.await;
                shared.read(
                    generation,
                    answer.map_err(|error| failure_of(&error, "Reading who may invite you")),
                );
                page.show();
            }
            .instrument(tracing::info_span!("invite_block.read")),
        )
    }

    fn block_invites(&self, _: &Session<SignedIn>, block: bool) -> Option<BoxFuture<()>> {
        let generation = self.invite_block.changing(block)?;
        let page = self.privacy_page();
        page.show();
        let change = self.port.block_invites(block);
        let shared = Arc::clone(&self.invite_block);
        Some(Box::pin(
            async move {
                let failure = change
                    .await
                    .err()
                    .map(|error| failure_of(&error, "Changing who may invite you"));
                shared.changed(generation, block, failure);
                page.show();
            }
            .instrument(tracing::info_span!("invite_block.set", block)),
        ))
    }
}

impl<P> Core<P> {
    /// The privacy page, to show again as a part of it changes.
    pub(crate) fn privacy_page(&self) -> MoreRows {
        MoreRows {
            settings: Arc::clone(&self.settings),
            invites: Arc::clone(&self.invite_block),
            pictures: Arc::clone(&self.show_media),
            saves: self.media.downloads().is_some(),
        }
    }
}
