//! Sending messages later: putting the shown draft aside, and looking for those due.

use iced::Subscription;
use iced::Task;
use photon_api::DraftId;
use photon_api::PhotonCore;
use photon_api::frontend::ComposerView;
use photon_api::scheduled::ScheduledId;
use photon_api::scheduled::SendAt;

use super::Held;
use super::Message;
use super::Shell;
use crate::composer;
use crate::send_later::SendLaterMsg;
use crate::send_later::TIME_FIELD;
use crate::timeline::TimelineMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn send_later(&mut self, message: SendLaterMsg) -> Task<Message> {
        match message {
            SendLaterMsg::Open => return self.open_send_later(),
            SendLaterMsg::Typed(typed) => self.gui.send_later.set_typed(typed),
            SendLaterMsg::Pick(at) => return self.put_aside(&at),
            SendLaterMsg::Kept(kept) => {
                if let Err(why) = kept {
                    self.gui.composer_area().fail(why.to_string());
                }
                self.show_written();
                self.refresh();
            }
            SendLaterMsg::SendNow(id) => return self.send_scheduled_now(id),
            SendLaterMsg::Edit(id) => return self.take_back(id),
            SendLaterMsg::Delete(id) => {
                let Held::SignedIn(session) = &self.session else {
                    return Task::none();
                };
                let dropping = self.core.drop_scheduled(session, id);
                self.refresh();
                return dropping.map_or_else(Task::none, |keeping| Task::future(keeping).discard());
            }
            SendLaterMsg::Look => {
                let Held::SignedIn(session) = &self.session else {
                    self.send_check = None;
                    return Task::none();
                };
                return Task::perform(self.core.send_due(session), |()| {
                    Message::SendLater(SendLaterMsg::Changed)
                });
            }
            SendLaterMsg::Changed => {
                self.drain();
                self.refresh();
                self.look_for_due();
            }
            SendLaterMsg::Close => {
                self.gui.send_later.close();
                return iced::widget::operation::focus(composer::FIELD_ID);
            }
        }
        Task::none()
    }

    /// Bring back what the last launch put aside.
    pub(super) fn read_scheduled(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        Task::perform(self.core.read_scheduled(session), |()| {
            Message::SendLater(SendLaterMsg::Changed)
        })
    }

    /// Ask the core when to look next.
    pub(super) fn look_for_due(&mut self) {
        self.send_check = self.core.next_scheduled();
    }

    /// Wakes the shell when a message may be due, and not at all while none waits.
    pub(super) fn scheduled_due(&self) -> Subscription<Message> {
        self.send_check.map_or_else(Subscription::none, |wait| {
            iced::time::every(wait).map(|_| Message::SendLater(SendLaterMsg::Look))
        })
    }

    fn open_send_later(&mut self) -> Task<Message> {
        let writes = self
            .gui
            .composer_area()
            .draft()
            .cloned()
            .filter(|_| self.gui.composer_area().can_wait())
            .is_some();
        let choices = if writes {
            self.core.send_choices()
        } else {
            Vec::new()
        };
        self.gui.send_later.open(choices);
        if writes {
            iced::widget::operation::focus(TIME_FIELD)
        } else {
            Task::none()
        }
    }

    fn put_aside(&mut self, at: &SendAt) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let Some(draft) = self.gui.composer_area().draft().cloned() else {
            return Task::none();
        };
        match self.core.schedule(session, &draft, at) {
            Ok(keeping) => {
                self.gui.send_later.close();
                self.drafts_changed = true;
                self.show_written();
                self.refresh();
                Task::batch([
                    Task::perform(keeping, |kept| {
                        Message::SendLater(SendLaterMsg::Kept(kept))
                    }),
                    iced::widget::operation::focus(composer::FIELD_ID),
                ])
            }
            Err(why) => {
                self.gui.send_later.refuse(why);
                Task::none()
            }
        }
    }

    fn send_scheduled_now(&mut self, id: ScheduledId) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let sending = self.core.send_scheduled_now(session, id);
        self.refresh();
        sending.map_or_else(Task::none, |sending| {
            Task::perform(sending, |()| Message::SendLater(SendLaterMsg::Changed))
        })
    }

    /// Put message `id` back in the composer it was written in, and go there.
    fn take_back(&mut self, id: ScheduledId) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let Some((draft, keeping)) = self.core.take_back_scheduled(session, id) else {
            return Task::none();
        };
        self.gui.send_later.close();
        self.drafts_changed = true;
        self.show_written();
        self.refresh();
        let keeping = Task::future(keeping).discard();
        let field = iced::widget::operation::focus(composer::FIELD_ID);
        let there = if self.gui.composer_area().draft() == Some(&draft) {
            Task::none()
        } else {
            self.go_to_draft(draft)
        };
        Task::batch([keeping, there.chain(field)])
    }

    fn go_to_draft(&mut self, draft: DraftId) -> Task<Message> {
        let (room, thread) = match draft {
            DraftId::Composer(room) => (room, None),
            DraftId::Thread { room, root } => (room, Some(root)),
            _ => return Task::none(),
        };
        let opened = if self.gui.open_room_id() == Some(&room) {
            Task::none()
        } else {
            self.open_room(room)
        };
        let next = thread.map_or_else(
            || TimelineMsg::CloseThread,
            TimelineMsg::OpenThread,
        );
        opened.chain(Task::done(Message::Timeline(next)))
    }

    /// Show the open draft as the core has it now.
    fn show_written(&mut self) {
        let Some(draft) = self.gui.composer_area().draft().cloned() else {
            return;
        };
        let shown = self.core.draft(&draft);
        self.gui.composer_area().show_draft(&draft, &shown);
        self.show_reply_of(&draft);
    }
}
