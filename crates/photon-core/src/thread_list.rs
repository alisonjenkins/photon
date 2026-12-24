//! The open list of a room's threads, served through `ThreadListApi`.
//!
//! Each listing bumps a generation, so a page for a list that was closed or replaced is
//! dropped.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use photon_api::EventId;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::thread_list::ThreadListVm;
use photon_api::thread_list::ThreadRow;
use photon_api::timeline::TrustIssue;
use photon_client::RoomThread;
use photon_client::ThreadMessage;
use photon_client::ThreadsPage;

use crate::client_port::ClientPortError;
use crate::local_time::Clock;
use crate::present::doubt_about;
use crate::present::is_deleted;
use crate::present::preview;
use crate::present::replies_label;
use crate::present::said;
use crate::request_ui_wake;
use crate::settings::sections::time::TimePrefs;

/// How much of a message the list is given, in characters.
const THREAD_CHARS: usize = 100;

/// The open list of a room's threads.
#[derive(Debug)]
pub struct ThreadListShared {
    vm: Observable<Option<ThreadListVm>>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    generation: u64,
    open: Option<ThreadListVm>,
    /// What the next page is asked for with; `None` for the first.
    from: Option<String>,
    /// How the time of a newest reply is told.
    time: TimePrefs,
}

/// A page to ask the homeserver for.
#[derive(Debug, PartialEq, Eq)]
pub struct Ask {
    pub generation: u64,
    pub room: String,
    pub mine: bool,
    pub from: Option<String>,
}

impl ThreadListShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::new(State::default()),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<ThreadListVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tell times as `prefs` says, from the next page read on.
    pub fn use_time(&self, prefs: &TimePrefs) {
        self.state().time = prefs.clone();
    }

    /// Start listing the threads of `room`, in place of any open list.
    pub fn list(&self, room: RoomId, mine: bool) -> Ask {
        let mut state = self.state();
        let generation = state.generation.wrapping_add(1);
        let ask = Ask {
            generation,
            room: room.to_string(),
            mine,
            from: None,
        };
        let vm = ThreadListVm {
            room,
            mine,
            threads: Arc::from([]),
            loading: true,
            failed: false,
            more: false,
        };
        state.generation = generation;
        state.open = Some(vm.clone());
        state.from = None;
        drop(state);
        self.vm.publish(Some(vm));
        ask
    }

    /// Ask for the next page, or the one that failed again.
    pub fn more(&self) -> Option<Ask> {
        let mut state = self.state();
        let (generation, from) = (state.generation, state.from.clone());
        let open = state
            .open
            .as_mut()
            .filter(|open| !open.loading && (open.more || open.failed))?;
        open.loading = true;
        open.failed = false;
        let vm = open.clone();
        drop(state);
        let ask = Ask {
            generation,
            room: vm.room.to_string(),
            mine: vm.mine,
            from,
        };
        self.vm.publish(Some(vm));
        Some(ask)
    }

    /// The page asked for as `generation` arrived, or could not be read.
    pub fn arrived(&self, generation: u64, answer: Result<ThreadsPage, ClientPortError>) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        let clock = state.time.clock();
        let Some(open) = state.open.as_mut() else {
            return;
        };
        open.loading = false;
        let mut next = None;
        match answer {
            Ok(page) => {
                open.more = page.next.is_some();
                next = page.next;
                // A thread answered while the pages were read moves up, so it can come twice.
                let known = |thread: &&RoomThread| {
                    let mut listed = open.threads.iter();
                    !listed.any(|row| row.root.as_str() == thread.root_id)
                };
                let new = page.threads.iter().filter(known).map(|thread| row(thread, &clock));
                open.threads = open.threads.iter().cloned().chain(new).collect();
            }
            Err(error) => {
                tracing::debug!(%error, "threads not listed");
                open.failed = true;
            }
        }
        let vm = open.clone();
        if !vm.failed {
            state.from = next;
        }
        drop(state);
        self.vm.publish(Some(vm));
    }

    /// The thread of `root` was opened, so nothing in it is unread.
    pub fn opened(&self, root: &EventId) {
        let mut state = self.state();
        let Some(open) = state.open.as_mut() else {
            return;
        };
        if !open.threads.iter().any(|row| row.root == *root && row.unread) {
            return;
        }
        open.threads = open
            .threads
            .iter()
            .map(|row| ThreadRow {
                unread: row.unread && row.root != *root,
                ..row.clone()
            })
            .collect();
        let vm = open.clone();
        drop(state);
        self.vm.publish(Some(vm));
    }

    pub fn close(&self) {
        let mut state = self.state();
        state.generation = state.generation.wrapping_add(1);
        if state.open.take().is_none() {
            return;
        }
        drop(state);
        self.vm.publish(None);
    }
}

fn row(thread: &RoomThread, clock: &Clock) -> ThreadRow {
    let (sender, text) = said(&thread.root);
    let newest = thread.latest.as_ref().unwrap_or(&thread.root);
    let day = clock.day(newest.sent_ms);
    let time = clock.time(newest.sent_ms);
    ThreadRow {
        root: EventId::new(thread.root_id.as_str()),
        sender: Arc::from(sender),
        text: Arc::from(preview(&text, THREAD_CHARS)),
        replies: Arc::from(replies_label(thread.replies)),
        latest: thread.latest.as_ref().map(|latest| {
            let (sender, text) = said(latest);
            Arc::from(format!("{sender}: {}", preview(&text, THREAD_CHARS)))
        }),
        when: Arc::from(format!("{day}, {time}")),
        unread: thread.unread,
        trust: doubt(&thread.root),
        latest_trust: thread.latest.as_ref().and_then(doubt),
    }
}

/// What to say of where `message` came from. A deleted one has nothing left to doubt.
fn doubt(message: &ThreadMessage) -> Option<TrustIssue> {
    if is_deleted(&message.content) {
        None
    } else {
        doubt_about(&message.decryption)
    }
}
