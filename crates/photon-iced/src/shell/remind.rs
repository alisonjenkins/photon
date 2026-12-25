//! Reminders about messages: the card that sets one, and looking for those due.

use iced::Subscription;
use iced::Task;
use photon_api::EventId;
use photon_api::PhotonCore;
use photon_api::RoomId;
use photon_api::scheduled::SendAt;

use super::Held;
use super::Message;
use super::Shell;
use crate::remind::RemindMsg;
use crate::remind::TIME_FIELD;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn remind(&mut self, message: RemindMsg) -> Task<Message> {
        match message {
            RemindMsg::Open { room, event } => return self.open_remind(room, event),
            RemindMsg::Typed(typed) => self.gui.remind.set_typed(typed),
            RemindMsg::Pick(at) => return self.set_reminder(Some(&at)),
            RemindMsg::Forget => return self.set_reminder(None),
            RemindMsg::Kept(Ok(())) => {
                self.gui.remind.close();
                self.refresh();
            }
            RemindMsg::Kept(Err(why)) => self.gui.remind.refuse(why),
            RemindMsg::Look => {
                let Held::SignedIn(session) = &self.session else {
                    self.remind_check = None;
                    return Task::none();
                };
                return Task::perform(self.core.give_reminders(session), |()| {
                    Message::Remind(RemindMsg::Changed)
                });
            }
            RemindMsg::Changed => {
                self.refresh();
                self.look_for_reminders();
            }
            RemindMsg::Close => self.gui.remind.close(),
        }
        Task::none()
    }

    /// Ask which reminders there are.
    pub(super) fn read_reminders(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        Task::perform(self.core.read_reminders(session), |()| {
            Message::Remind(RemindMsg::Changed)
        })
    }

    /// Ask the core when to look next.
    pub(super) fn look_for_reminders(&mut self) {
        self.remind_check = self.core.next_reminder();
    }

    /// Wakes the shell when a reminder may be due, and not at all while none waits.
    pub(super) fn reminders_due(&self) -> Subscription<Message> {
        self.remind_check.map_or_else(Subscription::none, |wait| {
            iced::time::every(wait).map(|_| Message::Remind(RemindMsg::Look))
        })
    }

    fn open_remind(&mut self, room: Option<RoomId>, event: EventId) -> Task<Message> {
        self.gui.timeline_area().close_actions();
        let Some(room) = room.or_else(|| self.gui.open_room_id().cloned()) else {
            return Task::none();
        };
        let reminders = self.core.reminders().snapshot();
        let set = reminders.of(&event).filter(|reminder| reminder.waits);
        let set = set.map(|reminder| reminder.line.to_string());
        let choices = self.core.remind_choices();
        self.gui.remind.open(room, event, set, choices);
        iced::widget::operation::focus(TIME_FIELD)
    }

    fn set_reminder(&self, at: Option<&SendAt>) -> Task<Message> {
        let (Held::SignedIn(session), Some(card)) = (&self.session, self.gui.remind.opened())
        else {
            return Task::none();
        };
        let setting = self.core.set_reminder(session, &card.room, &card.event, at);
        Task::perform(setting, |kept| Message::Remind(RemindMsg::Kept(kept)))
    }
}
