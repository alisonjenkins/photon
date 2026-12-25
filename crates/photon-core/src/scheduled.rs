//! Messages to send later, served through `ScheduledApi`: what waits, how it is written down,
//! and when it is due.
//!
//! They are the user's messages, so nothing here logs them.

use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use photon_api::DraftId;
use photon_api::Observable;
use photon_api::scheduled::NotScheduled;
use photon_api::scheduled::ScheduledId;
use photon_api::scheduled::ScheduledRow;
use photon_api::scheduled::ScheduledState;
use photon_api::scheduled::ScheduledVm;
use serde::Deserialize;
use serde::Serialize;

use crate::kept_drafts::KeptDraft;
use crate::local_time::Clock;
use crate::mentions::room_of;
use crate::present::preview;
use crate::request_ui_wake;
use crate::runtime::unix_now_ms;
use crate::settings::sections::time::TimePrefs;

pub mod times;
pub use times::resolve;
pub use times::when;

/// How long past its time a message still goes. A computer that slept through it, or an app
/// started late, sends it up to then; after that the user is asked.
const LATE_MS: u64 = 60 * 60 * 1000;
/// How many may wait.
const MOST: usize = 200;
/// How much of a message its row shows, in characters.
const PREVIEW_CHARS: usize = 120;

/// One message as it is written down.
#[derive(Clone, Serialize, Deserialize)]
struct Kept {
    /// When it goes, in milliseconds since the Unix epoch.
    at: u64,
    /// It was handed over to be sent. Written before that is done, so that after a crash it
    /// is not sent twice.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    sending: bool,
    message: KeptDraft,
}

#[derive(Clone)]
struct Entry {
    id: ScheduledId,
    state: ScheduledState,
    kept: Kept,
}

/// What waits, as it is written down; `None` when nothing does.
pub struct Written(pub Option<String>);

#[derive(Default)]
struct State {
    /// Goes up when the account signs out, so that work begun before is known.
    session: u64,
    /// What was put aside before has been read, so that writing loses none.
    ready: bool,
    last_id: u64,
    entries: Vec<Entry>,
}

/// The messages to send later.
pub struct ScheduledShared {
    vm: Observable<ScheduledVm>,
    state: Mutex<State>,
    time: Mutex<TimePrefs>,
    now: Mutex<fn() -> u64>,
    /// Held through each write, so that two never end in the wrong order.
    pub writing: futures_util::lock::Mutex<()>,
}

// What waits is the user's messages.
impl std::fmt::Debug for ScheduledShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScheduledShared")
            .field("vm", &self.vm)
            .finish_non_exhaustive()
    }
}

impl ScheduledShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(ScheduledVm::default(), request_ui_wake),
            state: Mutex::default(),
            time: Mutex::default(),
            now: Mutex::new(unix_now_ms),
            writing: futures_util::lock::Mutex::default(),
        }
    }

    pub const fn vm(&self) -> &Observable<ScheduledVm> {
        &self.vm
    }

    /// Tell the time by `now` from now on.
    pub fn use_clock(&self, now: fn() -> u64) {
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) = now;
    }

    pub fn now(&self) -> u64 {
        let now = *self.now.lock().unwrap_or_else(PoisonError::into_inner);
        now()
    }

    /// Tell times as `prefs` says from now on, in what is shown already too.
    pub fn use_time(&self, prefs: &TimePrefs) {
        self.time
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone_from(prefs);
        self.publish();
    }

    /// How the user has times told.
    pub fn clock(&self) -> Clock {
        self.time
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clock()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The session work belongs to.
    pub fn session(&self) -> u64 {
        self.state().session
    }

    /// Show what waits now.
    fn publish(&self) {
        let clock = self.clock();
        let mut rows: Vec<(u64, ScheduledRow)> = self
            .state()
            .entries
            .iter()
            .filter_map(|entry| Some((entry.kept.at, row(entry, &clock)?)))
            .collect();
        rows.sort_by_key(|(at, row)| (*at, row.id));
        let vm = ScheduledVm {
            rows: rows.into_iter().map(|(_, row)| row).collect(),
        };
        if *self.vm.snapshot() != vm {
            self.vm.publish(vm);
        }
    }

    /// Whether one more may wait. Not before those of the last launch are back.
    ///
    /// # Errors
    /// Why not.
    pub fn check_room(&self) -> Result<(), NotScheduled> {
        let state = self.state();
        if !state.ready {
            Err(NotScheduled::NotKept)
        } else if state.entries.len() >= MOST {
            Err(NotScheduled::TooMany)
        } else {
            Ok(())
        }
    }

    /// Put `message` aside until `at`.
    pub fn add(&self, message: KeptDraft, at: u64) -> ScheduledId {
        let id = self.state().push(
            Kept {
                at,
                sending: false,
                message,
            },
            ScheduledState::Waiting,
        );
        self.publish();
        id
    }

    /// What was put aside before was `text`, read in `session`. `false` when that account has
    /// signed out since.
    pub fn was_read(&self, session: u64, text: Option<&str>) -> bool {
        let mut state = self.state();
        if state.session != session || state.ready {
            return false;
        }
        state.ready = true;
        for kept in text.map(read).unwrap_or_default() {
            let how = if kept.sending {
                ScheduledState::Unsure
            } else {
                ScheduledState::Waiting
            };
            state.push(kept, how);
        }
        tracing::info!(messages = state.entries.len(), "messages to send later read");
        drop(state);
        self.publish();
        true
    }

    /// What to write down for `session`; `None` when that account has signed out.
    pub fn written(&self, session: u64) -> Option<Written> {
        let state = self.state();
        if state.session != session || !state.ready {
            return None;
        }
        let kept: Vec<Kept> = state.entries.iter().map(|entry| entry.kept.clone()).collect();
        drop(state);
        if kept.is_empty() {
            return Some(Written(None));
        }
        serde_json::to_string(&kept)
            .inspect_err(|_| tracing::warn!("the messages to send later could not be written"))
            .ok()
            .map(|text| Written(Some(text)))
    }

    /// When the next message goes.
    pub fn next(&self) -> Option<u64> {
        self.state()
            .entries
            .iter()
            .filter(|entry| entry.state == ScheduledState::Waiting)
            .map(|entry| entry.kept.at)
            .min()
    }

    /// The messages whose time has come, the first first. Those long past it are held back.
    pub fn due(&self) -> Vec<ScheduledId> {
        let now = self.now();
        let mut due = Vec::new();
        for entry in &mut self.state().entries {
            if entry.state != ScheduledState::Waiting || entry.kept.at > now {
                continue;
            }
            if now.saturating_sub(entry.kept.at) > LATE_MS {
                entry.state = ScheduledState::Missed;
            } else {
                due.push((entry.kept.at, entry.id));
            }
        }
        self.publish();
        due.sort_unstable();
        due.into_iter().map(|(_, id)| id).collect()
    }

    /// Message `id` goes to be sent. `None` when it is on its way already, or gone.
    pub fn begin(&self, id: ScheduledId) -> Option<KeptDraft> {
        let mut state = self.state();
        let entry = state.at_rest(id)?;
        entry.state = ScheduledState::Sending;
        entry.kept.sending = true;
        let message = entry.kept.message.clone();
        drop(state);
        self.publish();
        Some(message)
    }

    /// Message `id`, which [`Self::begin`] gave out, was sent or was not.
    pub fn ended(&self, id: ScheduledId, sent: bool) {
        let mut state = self.state();
        if sent {
            state.entries.retain(|entry| entry.id != id);
        } else if let Some(entry) = state.entries.iter_mut().find(|entry| entry.id == id) {
            entry.state = ScheduledState::NotSent;
            entry.kept.sending = false;
        }
        drop(state);
        self.publish();
    }

    /// Take message `id` out. `None` when it is on its way, or gone.
    pub fn take(&self, id: ScheduledId) -> Option<KeptDraft> {
        let mut state = self.state();
        let message = state.at_rest(id)?.kept.message.clone();
        state.entries.retain(|entry| entry.id != id);
        drop(state);
        self.publish();
        Some(message)
    }

    /// The account signed out, and its store went with it.
    pub fn forget(&self) {
        let mut state = self.state();
        *state = State {
            session: state.session.wrapping_add(1),
            last_id: state.last_id,
            ..State::default()
        };
        drop(state);
        self.publish();
    }
}

impl State {
    fn push(&mut self, kept: Kept, state: ScheduledState) -> ScheduledId {
        self.last_id = self.last_id.wrapping_add(1);
        let id = ScheduledId(self.last_id);
        self.entries.push(Entry { id, state, kept });
        id
    }

    /// Message `id`, unless it is on its way.
    fn at_rest(&mut self, id: ScheduledId) -> Option<&mut Entry> {
        self.entries
            .iter_mut()
            .find(|entry| entry.id == id && entry.state != ScheduledState::Sending)
    }
}

fn row(entry: &Entry, clock: &Clock) -> Option<ScheduledRow> {
    let draft: DraftId = entry.kept.message.id();
    Some(ScheduledRow {
        id: entry.id,
        room: room_of(&draft)?.clone(),
        text: preview(entry.kept.message.text.trim(), PREVIEW_CHARS).into(),
        when: times::when(entry.kept.at, clock).into(),
        state: entry.state,
        draft,
    })
}

/// The messages `text` holds; none when it is not what [`ScheduledShared::written`] writes.
fn read(text: &str) -> Vec<Kept> {
    serde_json::from_str(text).unwrap_or_else(|error: serde_json::Error| {
        // Its words could quote a message, so only what kind of error it was is logged.
        tracing::warn!(kind = ?error.classify(), "the messages to send later could not be read");
        Vec::new()
    })
}
