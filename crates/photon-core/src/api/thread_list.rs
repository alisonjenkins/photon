//! [`ThreadListApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::Observable;
use photon_api::RoomId;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::thread_list::ThreadListApi;
use photon_api::thread_list::ThreadListVm;
use tracing::Instrument;

use crate::Core;
use crate::client_port::ThreadsPort;
use crate::thread_list::Ask;

impl<P: ThreadsPort> Core<P> {
    /// Read the page `ask` names.
    fn read_threads(&self, ask: Ask) -> BoxFuture<()> {
        let Ask {
            generation,
            room,
            mine,
            from,
        } = ask;
        let page = self.port.threads(room, mine, from);
        let shared = Arc::clone(&self.thread_list);
        Box::pin(
            async move { shared.arrived(generation, page.await) }
                .instrument(tracing::info_span!("thread_list.read", mine)),
        )
    }
}

impl<P: ThreadsPort> ThreadListApi for Core<P> {
    fn thread_list(&self) -> &Observable<Option<ThreadListVm>> {
        self.thread_list.vm()
    }

    fn list_threads(&self, _: &Session<SignedIn>, room: RoomId, mine: bool) -> BoxFuture<()> {
        let ask = self.thread_list.list(room, mine);
        self.read_threads(ask)
    }

    fn more_threads(&self) -> Option<BoxFuture<()>> {
        let ask = self.thread_list.more()?;
        Some(self.read_threads(ask))
    }

    fn close_thread_list(&self) {
        self.thread_list.close();
    }
}
