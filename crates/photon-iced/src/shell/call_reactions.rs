//! Hands and emoji in the call: hearing the others', and sending this user's.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::call_reactions::CallEmoji;

use super::Held;
use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    /// Take in what the others in the call sent, and run what the core waits on for it.
    pub(super) fn poll_call_reactions(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        self.core
            .poll_call_reactions(session)
            .map_or_else(Task::none, |waiting| {
                Task::perform(waiting, |()| Message::Done)
            })
    }

    pub(super) fn raise_hand(&self, raised: bool) -> Task<Message> {
        let (Held::SignedIn(session), Some(call)) = (&self.session, &self.joined) else {
            tracing::debug!(raised, "hand ignored: no call is up");
            return Task::none();
        };
        Task::perform(self.core.raise_hand(session, call, raised), |()| {
            Message::Done
        })
    }

    pub(super) fn react_in_call(&self, emoji: CallEmoji) -> Task<Message> {
        let (Held::SignedIn(session), Some(call)) = (&self.session, &self.joined) else {
            tracing::debug!(name = emoji.name, "reaction ignored: no call is up");
            return Task::none();
        };
        Task::perform(self.core.react_in_call(session, call, emoji), |()| {
            Message::Done
        })
    }
}
