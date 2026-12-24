//! Browsing the homeserver's public rooms.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::explore::ExploreMsg;
use crate::explore::SEARCH_FIELD;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn explore(&mut self, message: ExploreMsg) -> Task<Message> {
        match message {
            ExploreMsg::Open => {
                self.gui.explore.set_query(String::new());
                let search = self.search_rooms();
                Task::batch([search, iced::widget::operation::focus(SEARCH_FIELD)])
            }
            ExploreMsg::Space(space) => {
                let Held::SignedIn(session) = &self.session else {
                    return Task::none();
                };
                tracing::info!(%space, "exploring a space");
                let page = self.core.explore_space(session, space);
                self.refresh();
                page.map_or_else(Task::none, |page| {
                    Task::perform(page, |()| Message::Explore(ExploreMsg::Loaded))
                })
            }
            ExploreMsg::Query(query) => {
                self.gui.explore.set_query(query);
                Task::none()
            }
            ExploreMsg::Search => self.search_rooms(),
            ExploreMsg::More => {
                let Held::SignedIn(session) = &self.session else {
                    return Task::none();
                };
                let page = self.core.more_rooms(session);
                self.refresh();
                page.map_or_else(Task::none, |page| {
                    Task::perform(page, |()| Message::Explore(ExploreMsg::Loaded))
                })
            }
            ExploreMsg::JoinAll => {
                let Held::SignedIn(session) = &self.session else {
                    return Task::none();
                };
                let joining = self.core.join_listed(session);
                self.refresh();
                joining.map_or_else(Task::none, |joining| {
                    tracing::info!("joining every room listed");
                    Task::perform(joining, |()| Message::Explore(ExploreMsg::Loaded))
                })
            }
            ExploreMsg::Loaded => {
                self.refresh();
                Task::none()
            }
            ExploreMsg::Close => {
                self.core.close_explore();
                self.refresh();
                Task::none()
            }
        }
    }

    fn search_rooms(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("explore ignored: nobody is signed in");
            return Task::none();
        };
        tracing::info!("browsing public rooms");
        let page = self.core.browse_rooms(session, self.gui.explore.query());
        self.refresh();
        Task::perform(page, |()| Message::Explore(ExploreMsg::Loaded))
    }
}
