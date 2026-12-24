//! Ringing one more person into the call, from their profile card.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::UserId;

use super::Held;
use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn ring_person(&mut self, user: UserId) -> Task<Message> {
        let (Held::SignedIn(session), Some(call)) = (&self.session, &self.joined) else {
            tracing::debug!("ring ignored: no call is up");
            return Task::none();
        };
        tracing::info!("ringing someone into the call");
        let ringing = self.core.ring_person(session, call, user);
        self.refresh();
        Task::perform(ringing, |()| Message::CoreChanged)
    }

    /// What the open profile card says of ringing its person into the call.
    pub(super) fn show_ring_in(&mut self) {
        let offer = self
            .core
            .profile_card()
            .snapshot()
            .as_ref()
            .as_ref()
            .and_then(|card| {
                let rung = self.core.ring_in().snapshot();
                rung.offer(&self.core.call().snapshot(), card)
            });
        self.gui.profile.show_ring_in(offer);
    }
}
