//! Saving messages for later, and going back to them.

use iced::Task;
use photon_api::EventId;
use photon_api::PhotonCore;
use photon_api::RoomId;

use super::Held;
use super::Message;
use super::Shell;
use crate::saved::SavedMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn saved(&mut self, message: SavedMsg) -> Task<Message> {
        let task = match message {
            SavedMsg::Read => Task::none(),
            SavedMsg::Open => {
                let Held::SignedIn(session) = &self.session else {
                    return Task::none();
                };
                let read = self.core.open_saved_list(session);
                self.gui.timeline_area().saved.say(None);
                // Another device may have set or given one.
                let reminders = self.read_reminders();
                let read = Task::perform(read, |()| Message::Saved(SavedMsg::Read));
                Task::batch([read, reminders])
            }
            SavedMsg::Close => {
                self.core.close_saved_list();
                Task::none()
            }
            SavedMsg::Show { room, event } => {
                self.core.close_saved_list();
                return self.show_message(room, &event);
            }
            SavedMsg::Set { event, saved } => {
                self.gui.timeline_area().close_actions();
                let Some(room) = self.gui.open_room_id().cloned() else {
                    return Task::none();
                };
                self.set_saved(&room, &event, saved)
            }
            SavedMsg::Remove { room, event } => self.set_saved(&room, &event, false),
            SavedMsg::Changed(result) => {
                let failed = result.err();
                self.gui.timeline_area().saved.say(failed);
                // Under the open list, which says it itself.
                if !self.core.saved().snapshot().open {
                    self.file_notice = failed.map(|failed| failed.to_string());
                }
                Task::none()
            }
        };
        self.refresh();
        task
    }

    /// Ask which messages are saved, so that their menus offer to take them off.
    pub(super) fn read_saved(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        Task::perform(self.core.read_saved(session), |()| {
            Message::Saved(SavedMsg::Read)
        })
    }

    fn set_saved(&self, room: &RoomId, event: &EventId, saved: bool) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("save ignored: nobody is signed in");
            return Task::none();
        };
        tracing::info!(%room, %event, saved, "changing what is saved for later");
        let change = self.core.set_saved(session, room, event, saved);
        Task::perform(change, |result| Message::Saved(SavedMsg::Changed(result)))
    }
}
