//! The menu of a room in the list: opening it, and handing what it asks to the core.

use iced::Task;
use iced::widget::operation::focus;
use photon_api::PhotonCore;
use photon_api::room_menu::OWN_SECTION_MAX_CHARS;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;

use super::Held;
use super::Message;
use super::Shell;
use crate::room_menu;
use crate::room_menu::RoomMenuMsg;

impl<C: PhotonCore> Shell<C> {
    /// Open or close the menu, or do what one of its lines asks.
    pub(super) fn room_menu(&mut self, message: RoomMenuMsg) -> Task<Message> {
        let task = match message {
            RoomMenuMsg::Archive(archived) => {
                self.ask_room_menu(|core, session| core.archive_room(session, archived))
            }
            RoomMenuMsg::Back => {
                self.gui.room_list.pick_section(None);
                focus(room_menu::FIRST_LINE)
            }
            RoomMenuMsg::Close => {
                self.core.close_room_menu();
                Task::none()
            }
            RoomMenuMsg::CopyLink(room) => {
                self.core.close_room_menu();
                self.copy_room_link(&room)
            }
            RoomMenuMsg::CloseRoom => return self.close_room(),
            RoomMenuMsg::MarkOpenRead => self.gui.open_room_id().map_or_else(Task::none, |room| {
                self.ask_room_menu(|core, session| core.mark_notified_read(session, room))
            }),
            RoomMenuMsg::MarkRead => self.ask_room_menu(C::mark_room_read),
            RoomMenuMsg::MarkUnread => self.ask_room_menu(C::mark_room_unread),
            RoomMenuMsg::Marked => Task::none(),
            RoomMenuMsg::Move(step) => {
                self.ask_room_menu(|core, session| core.move_room(session, step))
            }
            RoomMenuMsg::Mute(muted) => {
                self.ask_room_menu(|core, session| core.mute_room(session, muted))
            }
            RoomMenuMsg::Open(room) => {
                self.core.open_room_menu(&room);
                self.ask_room_menu(C::read_room_menu)
            }
            RoomMenuMsg::OpenByKey(room) => {
                self.core.open_room_menu(&room);
                Task::batch([
                    self.ask_room_menu(C::read_room_menu),
                    focus(room_menu::FIRST_LINE),
                ])
            }
            RoomMenuMsg::NewSection(name) => {
                let name = name.chars().take(OWN_SECTION_MAX_CHARS).collect();
                self.gui.room_list.pick_section(Some(name));
                Task::none()
            }
            RoomMenuMsg::PickSection => {
                self.gui.room_list.pick_section(Some(String::new()));
                focus(room_menu::SECTION_FIELD)
            }
            RoomMenuMsg::Section(section) => self.ask_room_menu(|core, session| {
                core.set_own_section(session, section.as_deref())
            }),
            RoomMenuMsg::Snooze(snooze) => {
                self.core.snooze_room(snooze);
                Task::none()
            }
            RoomMenuMsg::Tag(tag) => {
                self.ask_room_menu(|core, session| core.tag_room(session, tag))
            }
        };
        self.refresh();
        task
    }

    /// Escape in the menu: close it, with the keyboard back on its room.
    pub(super) fn dismiss_room_menu(&mut self) -> Task<Message> {
        let row = self
            .gui
            .room_list
            .menu()
            .map(|menu| room_menu::row_id(&menu.room));
        let closed = self.room_menu(RoomMenuMsg::Close);
        match row {
            Some(row) => closed.chain(focus(row)),
            None => closed,
        }
    }

    /// Send off `request`, if someone is signed in and it asks for anything.
    pub(super) fn ask_room_menu(
        &self,
        request: impl FnOnce(&C, &Session<SignedIn>) -> Option<BoxFuture<()>>,
    ) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("room menu ignored: nobody is signed in");
            return Task::none();
        };
        request(&self.core, session).map_or_else(Task::none, |asked| {
            Task::perform(asked, |()| Message::RoomMenu(RoomMenuMsg::Marked))
        })
    }
}
