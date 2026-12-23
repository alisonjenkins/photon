//! The list of the open room's threads: opening it, reading on, and closing it.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::session::BoxFuture;

use super::Held;
use super::Message;
use super::Shell;
use crate::thread_list::ThreadListMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn thread_list(&mut self, message: ThreadListMsg) -> Task<Message> {
        match message {
            ThreadListMsg::Toggle if !self.gui.thread_list.is_open() => self.list_threads(false),
            ThreadListMsg::Toggle | ThreadListMsg::Close => {
                self.core.close_thread_list();
                self.refresh();
                Task::none()
            }
            ThreadListMsg::List(mine) => self.list_threads(mine),
            ThreadListMsg::More => {
                let page = self.core.more_threads();
                self.refresh();
                page.map_or_else(Task::none, read)
            }
            ThreadListMsg::Read => {
                self.refresh();
                Task::none()
            }
        }
    }

    /// List the open room's threads, or with `mine` this account's, in place of the page there
    /// is.
    pub(super) fn list_threads(&mut self, mine: bool) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("thread list ignored: nobody is signed in");
            return Task::none();
        };
        let Some(room) = self.core.timeline().snapshot().room.clone() else {
            tracing::debug!("thread list ignored: no room is open");
            return Task::none();
        };
        tracing::info!(%room, mine, "listing the threads");
        // One page shows at a time.
        self.core.close_search();
        let page = self.core.list_threads(session, room, mine);
        self.core.close_members();
        self.core.close_room_info();
        self.refresh();
        read(page)
    }
}

fn read(page: BoxFuture<()>) -> Task<Message> {
    Task::perform(page, |()| Message::ThreadList(ThreadListMsg::Read))
}
