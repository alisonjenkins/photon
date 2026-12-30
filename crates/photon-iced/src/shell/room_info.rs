//! The open room's panel: opening it, closing it, and following the room while it is open.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::edit_room::RoomEdit;
use photon_api::join_requests::Answer;
use photon_api::room_notify::NotifyMode;
use photon_api::room_notify::RoomAlerts;

use super::Held;
use super::Message;
use super::Shell;
use crate::attach::Chosen;
use crate::panels::PanelMsg;
use crate::room_info::INVITE_FIELD;
use crate::room_info::NAME_FIELD;
use crate::room_info::RoomInfoMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn room_info(&mut self, message: RoomInfoMsg) -> Task<Message> {
        match message {
            RoomInfoMsg::Toggle if !self.gui.room_info.is_open() => self.open_room_info(),
            RoomInfoMsg::Space(space) => {
                let panel = self.open_panel(space.clone(), true);
                Task::batch([panel, self.open_space_rooms(space)])
            }
            RoomInfoMsg::Toggle | RoomInfoMsg::Close => {
                self.core.close_room_info();
                self.core.close_space_rooms();
                self.refresh();
                Task::none()
            }
            RoomInfoMsg::Edit => {
                self.gui.room_info.edit();
                iced::widget::operation::focus(NAME_FIELD)
            }
            RoomInfoMsg::Name(name) => {
                self.gui.room_info.type_name(name);
                Task::none()
            }
            RoomInfoMsg::Topic(action) => {
                self.gui.room_info.type_topic(action);
                Task::none()
            }
            RoomInfoMsg::CancelEdit => {
                self.gui.room_info.stop_editing();
                Task::none()
            }
            RoomInfoMsg::Save => {
                let edits = self.gui.room_info.edits();
                self.save_room(edits, RoomInfoMsg::Saved)
            }
            RoomInfoMsg::Saved(saved) => {
                if saved {
                    self.gui.room_info.stop_editing();
                }
                self.refresh();
                Task::none()
            }
            RoomInfoMsg::ChoosePicture => self.choose_room_picture(),
            RoomInfoMsg::Chosen(room, chosen) => self.room_picture_chosen(&room, chosen),
            RoomInfoMsg::RemovePicture => {
                self.save_room(vec![RoomEdit::NoPicture], |_| RoomInfoMsg::PanelSaved)
            }
            RoomInfoMsg::Access(message) => {
                let edit = self.gui.room_info.access_mut().update(message);
                self.save_picked(edit)
            }
            RoomInfoMsg::Rules(message) => {
                let edit = self.gui.room_info.rules_mut().update(message);
                self.save_picked(edit)
            }
            RoomInfoMsg::Addresses(message) => self.addresses(message),
            RoomInfoMsg::Invite => self.toggle_inviting(),
            RoomInfoMsg::InviteMessage(typed) => {
                self.gui.room_info.type_invite_message(&typed);
                Task::none()
            }
            RoomInfoMsg::Person(typed) => {
                self.gui.room_info.type_person(typed.clone());
                self.find_people(&typed)
            }
            RoomInfoMsg::SubmitPerson => {
                let person = self.gui.room_info.submitted_person();
                person.map_or_else(Task::none, |person| self.invite(person))
            }
            RoomInfoMsg::PickPerson(person) => self.invite(person),
            RoomInfoMsg::Answer(person, answer) => self.answer_request(&person, answer),
            RoomInfoMsg::Invited(sent) => {
                if sent && self.gui.room_info.is_inviting() {
                    // Ready for the next person.
                    self.core.forget_people();
                    self.gui.room_info.start_inviting();
                }
                self.refresh();
                Task::none()
            }
            RoomInfoMsg::Alerts(alerts) => self.set_room_alerts(alerts),
            RoomInfoMsg::ShowAlerts => {
                self.gui.room_info.toggle_alerts();
                Task::none()
            }
            RoomInfoMsg::Notify(choice) => self.set_room_notify(choice),
            RoomInfoMsg::PanelSaved | RoomInfoMsg::NotifySaved => {
                self.refresh();
                Task::none()
            }
            RoomInfoMsg::Read(goes_on) => {
                self.refresh();
                if goes_on {
                    self.follow_room_info()
                } else {
                    Task::none()
                }
            }
        }
    }

    fn set_room_alerts(&mut self, alerts: RoomAlerts) -> Task<Message> {
        if let Some(room) = self.gui.room_info.room() {
            self.core.set_room_alerts(room, alerts);
        }
        self.refresh();
        Task::none()
    }

    fn choose_room_picture(&mut self) -> Task<Message> {
        let Some(room) = self.gui.room_info.room().cloned() else {
            return Task::none();
        };
        self.attachments.choose().map_or_else(Task::none, |choose| {
            tracing::info!("choosing a room picture");
            Task::perform(choose, move |chosen| {
                Message::RoomInfo(RoomInfoMsg::Chosen(room, chosen))
            })
        })
    }

    fn room_picture_chosen(&mut self, room: &RoomId, chosen: Chosen) -> Task<Message> {
        self.attachments.choose_ended();
        if self.gui.room_info.room() != Some(room) {
            tracing::info!("room picture dropped: the panel shows another room");
            return Task::none();
        }
        let (file, failure) = match chosen {
            Ok(file) => (file, None),
            Err(why) => {
                tracing::warn!(%why, "no room picture chosen");
                (None, Some(why))
            }
        };
        self.gui.room_info.choosing_ended(failure);
        file.map_or_else(Task::none, |file| {
            self.save_room(vec![RoomEdit::Picture(file.bytes)], |_| {
                RoomInfoMsg::PanelSaved
            })
        })
    }

    fn read_who_is_there(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        self.core
            .read_who_is_there(session)
            .map_or_else(Task::none, |read| {
                Task::perform(read, |()| Message::RoomInfo(RoomInfoMsg::PanelSaved))
            })
    }

    /// Open the search for someone to invite, or close it.
    fn toggle_inviting(&mut self) -> Task<Message> {
        self.core.forget_people();
        if self.gui.room_info.is_inviting() {
            self.gui.room_info.stop_inviting();
            return Task::none();
        }
        self.gui.room_info.start_inviting();
        let focus = iced::widget::operation::focus(INVITE_FIELD);
        Task::batch([focus, self.read_who_is_there()])
    }

    /// Open `room`, if it is not open yet, with its panel at the search for someone to invite.
    pub(super) fn invite_to(&mut self, room: RoomId) -> Task<Message> {
        self.gui.panels_update(PanelMsg::RoomPicked);
        let opened = if self.gui.open_room_id() == Some(&room) {
            Task::none()
        } else {
            self.open_room(room.clone())
        };
        // A search that is open starts again, as the message below would close it.
        self.gui.room_info.stop_inviting();
        // Whether the account may invite is known, and the field there, once the room is read.
        let panel = self
            .open_panel(room, false)
            .chain(Task::done(Message::RoomInfo(RoomInfoMsg::Invite)));
        Task::batch([opened, panel])
    }

    fn invite(&mut self, person: UserId) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("invite ignored: nobody is signed in");
            return Task::none();
        };
        let message = self.gui.room_info.invite_message();
        let invite = self.core.invite(session, person, message);
        self.refresh();
        invite.map_or_else(Task::none, |invite| {
            Task::perform(invite, |sent| Message::RoomInfo(RoomInfoMsg::Invited(sent)))
        })
    }

    fn answer_request(&mut self, person: &UserId, answer: Answer) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("answer ignored: nobody is signed in");
            return Task::none();
        };
        let answered = self.core.answer_request(session, person, answer);
        self.refresh();
        answered.map_or_else(Task::none, |answered| {
            Task::perform(answered, |()| Message::RoomInfo(RoomInfoMsg::PanelSaved))
        })
    }

    fn set_room_notify(&mut self, choice: Option<NotifyMode>) -> Task<Message> {
        let (Held::SignedIn(session), Some(room)) = (&self.session, self.gui.room_info.room())
        else {
            tracing::debug!("notification choice ignored: no panel is open");
            return Task::none();
        };
        let save = self.core.set_room_notify(session, room.clone(), choice);
        self.refresh();
        save.map_or_else(Task::none, |save| {
            Task::perform(save, |_| Message::RoomInfo(RoomInfoMsg::NotifySaved))
        })
    }

    /// Save what was picked in one of the panel's lists, if anything was.
    fn save_picked(&mut self, edit: Option<RoomEdit>) -> Task<Message> {
        edit.map_or_else(Task::none, |edit| {
            self.save_room(vec![edit], |_| RoomInfoMsg::PanelSaved)
        })
    }

    fn save_room(
        &mut self,
        edits: Vec<RoomEdit>,
        ended: impl Fn(bool) -> RoomInfoMsg + Send + 'static,
    ) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("room edit ignored: nobody is signed in");
            return Task::none();
        };
        let save = self.core.edit_room(session, edits);
        self.refresh();
        save.map_or_else(Task::none, |save| {
            Task::perform(save, move |saved| Message::RoomInfo(ended(saved)))
        })
    }

    /// Open the open room's panel in place of the page there is, and run the read that fills it.
    pub(super) fn open_room_info(&mut self) -> Task<Message> {
        let Some(room) = self.core.timeline().snapshot().room.clone() else {
            tracing::debug!("room panel ignored: no room is open");
            return Task::none();
        };
        self.open_panel(room, false)
    }

    /// Open the panel of `room`, which is a space or the open room.
    fn open_panel(&mut self, room: RoomId, space: bool) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("room panel ignored: nobody is signed in");
            return Task::none();
        };
        // One page shows at a time.
        self.core.close_search();
        self.core.close_room_files();
        let read = self.core.open_room_info(session, room);
        self.core.close_members();
        self.core.close_thread_list();
        self.gui.room_info.set_space(space);
        self.refresh();
        read.map_or_else(Task::none, |read| {
            Task::perform(read, |goes_on| {
                Message::RoomInfo(RoomInfoMsg::Read(goes_on))
            })
        })
    }

    /// Wait for the room's next change. The core hands out one wait at a time and ends it once
    /// the panel closes, so at most one chain runs.
    fn follow_room_info(&self) -> Task<Message> {
        self.core
            .follow_room_info()
            .map_or_else(Task::none, |next| {
                Task::perform(next, |goes_on| {
                    Message::RoomInfo(RoomInfoMsg::Read(goes_on))
                })
            })
    }

    /// The spaces the open panel's room is in, for the panel to name.
    pub(super) fn show_room_spaces(&mut self) {
        let Some(room) = self.gui.room_info.room() else {
            return;
        };
        let spaces = self.core.spaces_of(room);
        let shown = self.core.navigation().snapshot().shown.clone();
        self.gui.room_info.show_spaces(spaces, shown);
    }
}
