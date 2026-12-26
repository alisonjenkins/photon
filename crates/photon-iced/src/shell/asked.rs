//! Doing what was asked from outside the window.

use iced::Task;
use iced::window;
use photon_api::PhotonCore;
use photon_api::links::LinkGo;
use photon_text::tr;

use super::Held;
use super::LINK_REFUSED;
use super::Message;
use super::Shell;
use crate::asked::Ask;
use crate::asked::Asks;

/// What was asked, and the link still to open.
#[derive(Debug, Default)]
pub(super) struct Outside {
    asks: Asks,
    /// Opened once the user is signed in and their rooms are known, and Photon is
    /// not locked. A later one replaces it.
    link: Option<String>,
}

impl<C: PhotonCore> Shell<C> {
    /// Do what `asks` gets from outside the window.
    #[must_use]
    pub fn with_asks(mut self, asks: Asks) -> Self {
        self.outside.asks = asks;
        self
    }

    pub(super) fn follow_asks(&mut self) -> Task<Message> {
        let asks = self.outside.asks.take();
        let raised = if asks.is_empty() {
            Task::none()
        } else {
            self.raise()
        };
        for ask in asks {
            if let Ask::Open(link) = ask {
                self.outside.link = Some(link);
            }
        }
        let ready =
            matches!(self.session, Held::SignedIn(_)) && self.core.rooms().snapshot().loaded;
        // Nothing opens behind the lock.
        let ready = ready && !self.is_covered();
        match self.outside.link.take_if(|_| ready) {
            Some(link) => raised.chain(self.open_link_from_outside(&link)),
            None => raised,
        }
    }

    /// Another app can hand over anything, so only a room, a message or a person opens. The rest is not
    /// passed on to the browser.
    fn open_link_from_outside(&mut self, link: &str) -> Task<Message> {
        match self.core.classify_link(link) {
            Some(LinkGo::Room { .. } | LinkGo::Call(_) | LinkGo::Join(_) | LinkGo::Person(_)) => {
                self.open_link(link)
            }
            Some(LinkGo::Outside(_) | LinkGo::Write(_)) | None => {
                self.notice = Some(tr(LINK_REFUSED));
                Task::none()
            }
        }
    }

    /// Bring the window to the front, or open it again after it was closed to the tray. A
    /// Wayland window may not take the focus by itself, so the desktop is asked to point it out
    /// too.
    fn raise(&mut self) -> Task<Message> {
        let Some(id) = self.main_window() else {
            return self.bring_back();
        };
        window::minimize(id, false)
            .chain(window::gain_focus(id))
            .chain(window::request_user_attention(
                id,
                Some(window::UserAttention::Informational),
            ))
    }
}
