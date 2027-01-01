//! Hearing how sync stands, starting a failed one again, and leaving a session that the
//! homeserver ended.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::session::SessionPoll;
use photon_api::session::SignedOutAgain;

use super::Handoff;
use super::Held;
use super::Message;
use super::Shell;
use crate::encryption::EncryptionRequest;

impl<C: PhotonCore> Shell<C> {
    /// Go to the sign-in form, which says why, when the homeserver has ended the session. A call
    /// held is left: its place in the room went with the session.
    pub(super) fn follow_session_end(&mut self) -> Task<Message> {
        let session = match std::mem::replace(&mut self.session, Held::Lent) {
            Held::SignedIn(session) => session,
            held => {
                self.session = held;
                return Task::none();
            }
        };
        match self.core.poll_session_ended(session) {
            SessionPoll::Active(session) => {
                self.session = Held::SignedIn(session);
                Task::none()
            }
            SessionPoll::Ended(cleanup) => {
                let ended = Task::perform(cleanup, |session| {
                    Message::SignedOut(Handoff::new(SignedOutAgain {
                        session,
                        failure: None,
                    }))
                });
                Task::batch([self.leave_call(), self.put_room_away(), ended])
            }
        }
    }

    /// Have the core read what sync reported, and run the restart it hands back for a failed
    /// one. The core wakes the shell when that ends. When sync is back after a break, ask again
    /// for what may have failed meanwhile.
    pub(super) fn poll_sync(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let returns = self.core.sync().snapshot().returns;
        let restart = self
            .core
            .poll_sync(session)
            .map_or_else(Task::none, |restart| Task::perform(restart, |()| Message::Done));
        if self.core.sync().snapshot().returns == returns {
            return restart;
        }
        tracing::info!("sync is back: reading the account again");
        Task::batch([restart, self.read_account()])
    }

    /// Read what the homeserver keeps for the account.
    pub(super) fn read_account(&self) -> Task<Message> {
        Task::batch([
            self.encryption_call(Some(EncryptionRequest::Refresh)),
            self.read_me(),
            self.read_ignored(),
            self.read_reminders(),
            self.read_timeouts(),
            self.read_saved(),
            self.read_invite_block(),
            self.read_show_media(false),
        ])
    }
}
