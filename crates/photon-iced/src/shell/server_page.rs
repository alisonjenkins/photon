//! The homeserver's own account page: ask for it, then open it in the browser.

use std::sync::Arc;

use iced::Task;
use photon_api::PhotonCore;
use photon_api::server_page::ServerPage;
use photon_api::server_page::ServerPageFailed;
use photon_text::tr;

use super::Held;
use super::Message;
use super::Shell;
use super::links::LINK_NOT_OPENED;

impl<C: PhotonCore> Shell<C> {
    /// Ask the homeserver where its page for `what` is.
    pub(super) fn find_server_page(&self, what: ServerPage) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("account page ignored: nobody is signed in");
            return Task::none();
        };
        tracing::info!(?what, "opening the homeserver's account page");
        Task::perform(
            self.core.server_page(session, what),
            Message::ServerPageFound,
        )
    }

    /// Open the page, or say in the settings, where it was asked for, why there is none.
    pub(super) fn server_page_found(
        &mut self,
        found: Result<Arc<str>, ServerPageFailed>,
    ) -> Task<Message> {
        let failed = match found {
            Ok(page) => match (self.open_link)(&page) {
                Ok(()) => return Task::none(),
                Err(error) => {
                    tracing::warn!(%error, "account page not opened");
                    tr(LINK_NOT_OPENED)
                }
            },
            Err(failed) => failed.message(),
        };
        self.gui.settings_area().refused(failed.to_owned());
        Task::none()
    }
}
