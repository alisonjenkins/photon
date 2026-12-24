//! Saving one's own profile, and waiting for the end of a status (B113).

use iced::Task;
use photon_api::PhotonCore;
use photon_api::profiles::ProfileEdit;

use super::Held;
use super::Message;
use super::Shell;
use crate::profile::ProfileMsg;

impl<C: PhotonCore> Shell<C> {
    /// Hand `message` to the profile editor, and save the edits a Save asks for, one after
    /// another, stopping at the first the core refuses. Once saved, wait for the status's end.
    pub(super) fn edit_profile(&mut self, message: ProfileMsg) -> Task<Message> {
        let done = message == ProfileMsg::Saved(Ok(()));
        let end = self.gui.profile_area().picked_status_end();
        let edits = self.gui.profile_area_mut().update(message);
        if done {
            self.refresh();
            return self.wait_status_end();
        }
        if edits.is_empty() {
            return Task::none();
        }
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("profile edit ignored: nobody is signed in");
            return Task::none();
        };
        tracing::info!(fields = edits.len(), "saving profile");
        let saves: Vec<_> = edits
            .into_iter()
            .map(|edit| match edit {
                ProfileEdit::Status { emoji, text } => {
                    self.core.save_status(session, emoji, text, end.clone())
                }
                edit => self.core.save_profile(session, edit),
            })
            .collect();
        Task::perform(
            async move {
                for save in saves {
                    save.await?;
                }
                Ok(())
            },
            |result| Message::Profile(ProfileMsg::Saved(result)),
        )
    }

    /// Wait for the end of one's own status, if it has one; the task takes the status away.
    pub(super) fn wait_status_end(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        self.core
            .wait_status_end(session)
            .map_or_else(Task::none, |wait| {
                Task::perform(wait, |()| Message::CoreChanged)
            })
    }
}
