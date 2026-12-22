//! [`SearchApi`](photon_api) for [`Core`].

use std::sync::Arc;
use std::time::Duration;

use photon_api::Observable;
use photon_api::UserId;
use photon_api::rooms::RoomRow;
use photon_api::search::SearchApi;
use photon_api::search::SearchScope;
use photon_api::search::SearchVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::settings::Page;
use tracing::Instrument;

use crate::Core;
use crate::client_port::ClientPortError;
use crate::client_port::IndexState;
use crate::client_port::RoomsPort;
use crate::client_port::SearchPort;
use crate::rooms::RoomsShared;
use crate::runtime;
use crate::search::SearchShared;
use crate::settings::sections::search as search_page;

/// What a search needs once its future runs.
struct Searching<P> {
    port: P,
    search: Arc<SearchShared>,
    rooms: Arc<RoomsShared>,
    own: UserId,
}

impl<P: SearchPort> Searching<P> {
    fn rows(&self) -> Arc<[RoomRow]> {
        self.rooms.list().snapshot()
    }

    /// Search for what the user typed or chose, unless they went on since.
    async fn run(self, generation: u64) {
        let rows = self.rows();
        let now = runtime::unix_now_ms();
        let Some(ask) = self.search.ask(generation, &self.own, &rows, now) else {
            return;
        };
        let answer = self.port.search_messages(ask.query.clone(), ask.skip).await;
        self.search.answered(ask, answer, &self.rows());
    }
}

impl<P: SearchPort + RoomsPort + Clone + Send + 'static> SearchApi for Core<P> {
    fn search(&self) -> &Observable<Option<SearchVm>> {
        self.search.vm()
    }

    #[tracing::instrument(name = "search.open", skip_all)]
    fn open_search(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let rows = self.rooms.list().snapshot();
        let open = self.timeline.vm().snapshot().room.clone();
        let room = rows.iter().find(|row| Some(&row.id) == open.as_ref());
        let was_open = self.search.vm().snapshot().is_some();
        self.search.open(room, &rows);
        let again = if was_open { self.search.again() } else { None };
        let members = room.map(|room| {
            let id = room.id.clone();
            (id, self.port.room_members(room.id.to_string()))
        });
        let searching = self.searching(session);
        Some(Box::pin(
            async move {
                if let Some((room, read)) = members {
                    match read.await {
                        Ok(members) => {
                            let rows = searching.rows();
                            searching.search.members(&room, members, &rows);
                        }
                        Err(error) => tracing::debug!(%error, "members not read; people can be named by id"),
                    }
                }
                if let Some(generation) = again {
                    searching.run(generation).await;
                }
            }
            .instrument(tracing::info_span!("search.opened")),
        ))
    }

    fn type_search(&self, session: &Session<SignedIn>, text: &str) -> Option<BoxFuture<()>> {
        let generation = self.search.typed(text, &self.rooms.list().snapshot())?;
        let pause = self.search.pause();
        let searching = self.searching(session);
        Some(Box::pin(
            async move {
                if !pause.is_zero() {
                    runtime::sleep(pause).await;
                }
                searching.run(generation).await;
            }
            .instrument(tracing::info_span!("search.typed")),
        ))
    }

    fn search_in(&self, session: &Session<SignedIn>, scope: SearchScope) -> Option<BoxFuture<()>> {
        let generation = self.search.scoped(scope)?;
        let searching = self.searching(session);
        Some(Box::pin(
            searching
                .run(generation)
                .instrument(tracing::info_span!("search.scoped")),
        ))
    }

    fn more_results(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let ask = self.search.ask_more()?;
        let searching = self.searching(session);
        Some(Box::pin(
            async move {
                let answer = searching
                    .port
                    .search_messages(ask.query.clone(), ask.skip)
                    .await;
                searching.search.answered(ask, answer, &searching.rows());
            }
            .instrument(tracing::info_span!("search.more")),
        ))
    }

    fn keep_search(&self) {
        self.search.keep();
    }

    #[tracing::instrument(name = "search.close", skip_all)]
    fn close_search(&self) {
        self.search.close();
    }

    fn index_messages(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        let port = self.port.clone();
        Box::pin(
            async move {
                if let Err(error) = port.index_messages().await {
                    tracing::debug!(%error, "older messages are not read for the search");
                }
            }
            .instrument(tracing::info_span!("search.index_messages")),
        )
    }

    fn read_search_index(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        let read = self.port.index_state();
        let show = self.show_index();
        Box::pin(
            async move { show(read.await) }.instrument(tracing::info_span!("search.read_index")),
        )
    }

    fn clear_search_index(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        let port = self.port.clone();
        let show = self.show_index();
        Box::pin(
            async move {
                let cleared = port.clear_index().await;
                show(match cleared {
                    Ok(()) => port.index_state().await,
                    Err(error) => Err(error),
                });
            }
            .instrument(tracing::info_span!("search.clear_index")),
        )
    }
}

impl<P: Clone> Core<P> {
    fn searching(&self, session: &Session<SignedIn>) -> Searching<P> {
        Searching {
            port: self.port.clone(),
            search: Arc::clone(&self.search),
            rooms: Arc::clone(&self.rooms),
            own: session.user().user_id.clone(),
        }
    }

    /// Shows the index on its settings page.
    fn show_index(&self) -> impl Fn(Result<IndexState, ClientPortError>) + Send + 'static {
        let settings = Arc::clone(&self.settings);
        move |state| {
            if let Err(error) = &state {
                tracing::warn!(%error, cause = ?std::error::Error::source(error), "search index not read or cleared");
            }
            settings.show(Page {
                info: search_page::PAGE,
                rows: search_page::rows(state.as_ref()),
            });
        }
    }
}

impl<P> Core<P> {
    /// Wait `pause` for the typing to pause before each message search.
    pub fn set_search_pause(&self, pause: Duration) {
        self.search.set_pause(pause);
    }
}
