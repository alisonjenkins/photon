//! The room list's filter: its menu, and handing what it asks to the core.

use iced::Task;
use iced::widget::operation::focus;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::room_filter::BUTTON;
use crate::room_filter::FilterMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn room_filter(&mut self, message: FilterMsg) -> Task<Message> {
        match message {
            FilterMsg::Open => {
                self.gui.room_list.set_picking_filter(true);
                Task::none()
            }
            FilterMsg::Close => {
                self.gui.room_list.set_picking_filter(false);
                Task::none()
            }
            FilterMsg::Pick(filter) => {
                self.gui.room_list.set_picking_filter(false);
                self.core.filter_rooms(filter);
                self.refresh();
                focus(BUTTON)
            }
            FilterMsg::Sort(sort) => {
                self.gui.room_list.set_picking_filter(false);
                self.core.sort_rooms(sort);
                self.refresh();
                focus(BUTTON)
            }
            FilterMsg::FavouritesEverywhere(everywhere) => {
                self.gui.room_list.set_picking_filter(false);
                self.core.show_favourites_everywhere(everywhere);
                self.refresh();
                focus(BUTTON)
            }
            FilterMsg::Fold(section, folded) => {
                self.core.fold_section(section, folded);
                self.refresh();
                Task::none()
            }
            FilterMsg::HideSpaces(hidden) => {
                self.gui.room_list.set_picking_filter(false);
                self.core.hide_rail(hidden);
                self.refresh();
                focus(BUTTON)
            }
            FilterMsg::MarkAllRead => self.mark_listed_read(),
            // The menu stays open on a failure, to say it.
            FilterMsg::Marked => {
                let failed = self.core.mark_all_read().snapshot().failure.is_some();
                let closes = self.gui.room_list.is_picking_filter() && !failed;
                self.refresh();
                if closes {
                    self.gui.room_list.set_picking_filter(false);
                    focus(BUTTON)
                } else {
                    Task::none()
                }
            }
        }
    }

    fn mark_listed_read(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("marking rooms read ignored: nobody is signed in");
            return Task::none();
        };
        let run = self.core.mark_listed_read(session);
        self.refresh();
        run.map_or_else(Task::none, |run| {
            Task::perform(run, |()| Message::RoomFilter(FilterMsg::Marked))
        })
    }

    /// Escape in the menu: close it, with the keyboard back on its button.
    pub(super) fn dismiss_room_filter(&mut self) -> Task<Message> {
        self.room_filter(FilterMsg::Close).chain(focus(BUTTON))
    }
}
