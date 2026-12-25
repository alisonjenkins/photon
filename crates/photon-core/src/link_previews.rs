//! The previews of links in the open room, served through `LinkPreviewsApi`.
//!
//! They are kept for one room at a time: another room starts with none, so nothing looked up
//! in one room shows in a room where previews are off.

use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use photon_api::Observable;
use photon_api::RoomId;
use photon_api::link_previews::LinkPreview;
use photon_api::link_previews::LinkPreviewsVm;
use photon_client::LinkedPage;

use crate::link_disguise::site;
use crate::present::preview;
use crate::request_ui_wake;

/// How many links are looked up at once.
const AT_ONCE: usize = 4;

/// How much of a page's title and description a card is given, in characters.
const TITLE_CHARS: usize = 120;
const DESCRIPTION_CHARS: usize = 200;

/// The previews of the open room.
#[derive(Debug)]
pub struct LinkPreviewsShared {
    vm: Observable<LinkPreviewsVm>,
    state: Mutex<State>,
}

/// What decides which links are looked up: nothing is worked out again until it changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Showing {
    pub room: Option<RoomId>,
    /// Previews may be shown in the room.
    pub allowed: bool,
    /// The versions of the timeline and the open thread.
    pub rows: (u64, u64),
}

#[derive(Debug, Default)]
struct State {
    /// Whose links `cards` and `asked` are; a look-up for a room before is dropped.
    generation: u64,
    room: Option<RoomId>,
    /// What was shown when every link in it had been looked up.
    done: Option<Showing>,
    loading: bool,
    cards: HashMap<Arc<str>, LinkPreview>,
    /// Every link looked up, those that led nowhere too.
    asked: HashSet<Arc<str>>,
}

/// Links of `room` to look up.
pub struct Batch {
    pub generation: u64,
    pub room: RoomId,
    pub links: Vec<Arc<str>>,
}

impl LinkPreviewsShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(LinkPreviewsVm::default(), request_ui_wake),
            state: Mutex::default(),
        }
    }

    pub const fn vm(&self) -> &Observable<LinkPreviewsVm> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next links to look up among those `showing` has, which `links` names, the newest
    /// first.
    pub fn next(
        &self,
        showing: Showing,
        links: impl FnOnce() -> Vec<Arc<str>>,
    ) -> Option<Batch> {
        let mut state = self.state();
        if state.done.as_ref() == Some(&showing) {
            return None;
        }
        let room = showing.room.clone().filter(|_| showing.allowed);
        if state.room != room {
            state.start(room.clone());
            self.publish(&state);
        }
        let Some(room) = room else {
            state.done = Some(showing);
            return None;
        };
        if state.loading {
            return None;
        }
        let mut batch = Vec::new();
        for link in links() {
            if batch.len() < AT_ONCE && state.asked.insert(Arc::clone(&link)) {
                batch.push(link);
            }
        }
        if batch.is_empty() {
            state.done = Some(showing);
            return None;
        }
        state.loading = true;
        Some(Batch {
            generation: state.generation,
            room,
            links: batch,
        })
    }

    /// The look-up of `generation` ended with these.
    pub fn arrived(&self, generation: u64, found: Vec<(Arc<str>, LinkedPage)>) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        state.loading = false;
        tracing::debug!(found = found.len(), "links looked up");
        for (link, page) in found {
            // An address no browser reads has no site to name, and gets no card.
            if let Some(opens) = site(&link) {
                state.cards.insert(link, card(&opens, &page));
            }
        }
        // Also when nothing was found: the wake asks for the next links.
        self.publish(&state);
        drop(state);
    }

    /// Forget every preview.
    pub fn clear(&self) {
        let mut state = self.state();
        state.start(None);
        self.publish(&state);
        drop(state);
    }

    fn publish(&self, state: &State) {
        self.vm.publish(LinkPreviewsVm {
            room: state.room.clone(),
            cards: Arc::new(state.cards.clone()),
        });
    }
}

impl State {
    /// Begin on `room`, with nothing looked up.
    fn start(&mut self, room: Option<RoomId>) {
        *self = Self {
            generation: self.generation.wrapping_add(1),
            room,
            ..Self::default()
        };
    }
}

fn card(opens: &str, page: &LinkedPage) -> LinkPreview {
    let short = |words: &str, most| Arc::from(preview(words, most));
    LinkPreview {
        title: short(&page.title, TITLE_CHARS),
        opens: opens.into(),
        site: page.site.as_ref().map(|site| short(site, TITLE_CHARS)),
        description: page
            .description
            .as_ref()
            .map(|words| short(words, DESCRIPTION_CHARS)),
        picture: page.picture.as_deref().map(Arc::from),
    }
}
