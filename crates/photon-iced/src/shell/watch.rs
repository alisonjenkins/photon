//! The watch party around a watched screen: folding the chat away and showing it again.

use iced::Subscription;
use iced::Task;
use iced::time::Instant;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::watch;
use crate::watch::CardClock;
use crate::watch::WatchMsg;

impl<C: PhotonCore> Shell<C> {
    /// Something in the watch party.
    pub(super) fn watch(&mut self, message: WatchMsg) -> Task<Message> {
        self.sync_watching();
        self.gui.watch.update(message);
        Task::none()
    }

    /// Note whether a screen fills the stage now, after the call or the pick changed.
    pub(super) fn sync_watching(&mut self) {
        let watching = self.gui.call.watching();
        if self.gui.watch.set_watching(watching) {
            tracing::debug!(watching, "watch party");
        }
    }

    /// The keys and clocks the watch party needs; none outside one.
    pub(super) fn watch_subscription(&self) -> Subscription<Message> {
        if !self.gui.watch.watching() {
            return Subscription::none();
        }
        let clock = match self.gui.watch.card_clock(Instant::now()) {
            Some(CardClock::Frames) => {
                iced::window::frames().map(|at| Message::Watch(WatchMsg::Frame(at)))
            }
            Some(CardClock::After(wait)) => {
                iced::time::every(wait).map(|at| Message::Watch(WatchMsg::Frame(at)))
            }
            None => Subscription::none(),
        };
        Subscription::batch([iced::keyboard::listen().filter_map(watch::fold_key), clock])
    }
}
