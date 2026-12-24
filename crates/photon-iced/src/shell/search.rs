//! The message search in the shell: typing in it, going to what it found, and its index.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;

use super::Held;
use super::Message;
use super::Shell;
use crate::search::FIELD_ID;
use crate::search::SearchMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn search(&mut self, message: SearchMsg) -> Task<Message> {
        match message {
            SearchMsg::Chosen(room, event) => {
                self.core.keep_search();
                self.show_message(room, &event)
            }
            SearchMsg::Close => self.close_search(),
            SearchMsg::Found => {
                self.refresh();
                Task::none()
            }
            SearchMsg::Mentions => self.open_mentions(),
            SearchMsg::More => self.run_search(C::more_results),
            SearchMsg::Open => {
                self.close_other_pages();
                Task::batch([
                    self.follow_search(),
                    iced::widget::operation::focus(FIELD_ID),
                ])
            }
            SearchMsg::Scope(scope) => {
                self.run_search(|core, session| core.search_in(session, scope))
            }
            SearchMsg::Submit => {
                self.core.keep_search();
                Task::none()
            }
            SearchMsg::Suggested(text) => {
                let typed = self.search_typed(&text);
                Task::batch([
                    typed,
                    iced::widget::operation::focus(FIELD_ID),
                    iced::widget::operation::text_input::move_cursor_to_end(FIELD_ID),
                ])
            }
            SearchMsg::Typed(text) => self.search_typed(&text),
        }
    }

    /// One page of the side panel shows at a time.
    fn close_other_pages(&self) {
        self.core.close_members();
        self.core.close_room_files();
        self.core.close_room_info();
        self.core.close_thread_list();
    }

    /// List the user's mentions on the search page, with the text that asks for them in its
    /// field, to go on from.
    fn open_mentions(&mut self) -> Task<Message> {
        self.close_other_pages();
        let searching = self.run_search(|core, session| Some(core.open_mentions(session)));
        if let Some(search) = self.core.search().snapshot().as_ref() {
            self.gui.search.edit(search.text.to_string());
        }
        searching
    }

    /// Open the search on the open room, or move it there.
    pub(super) fn follow_search(&mut self) -> Task<Message> {
        self.run_search(C::open_search)
    }

    pub(super) fn close_search(&mut self) -> Task<Message> {
        self.core.close_search();
        self.refresh();
        Task::none()
    }

    fn search_typed(&mut self, text: &str) -> Task<Message> {
        self.gui.search.edit(text.to_owned());
        self.run_search(|core, session| core.type_search(session, text))
    }

    /// Start something of the search and run what it takes to end it.
    fn run_search(
        &mut self,
        start: impl FnOnce(&C, &Session<SignedIn>) -> Option<BoxFuture<()>>,
    ) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("search ignored: nobody is signed in");
            return Task::none();
        };
        let started = start(&self.core, session);
        self.refresh();
        started.map_or_else(Task::none, |running| {
            Task::perform(running, |()| Message::Search(SearchMsg::Found))
        })
    }

    /// Read older messages into the index. That takes memory which `malloc` keeps once it is
    /// free, so it is handed back at the end.
    pub(super) fn index_messages(&self) -> Task<Message> {
        self.search_index(|core, session| {
            let reading = core.index_messages(session);
            Box::pin(async move {
                reading.await;
                photon_native::allocator::release_soon("read older messages for the search");
            })
        })
    }

    /// Something about the index that ends by publishing its settings page.
    pub(super) fn search_index(
        &self,
        start: impl FnOnce(&C, &Session<SignedIn>) -> BoxFuture<()>,
    ) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        Task::perform(start(&self.core, session), |()| Message::CoreChanged)
    }
}
