//! The captions of the running call, served through `CaptionsApi` (spec 021 B16).
//!
//! They follow one kept choice: while it is on, every call this device is in is written down.
//! A line stays for some seconds after it last changed.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use photon_api::calls::{CallStatus, CallVm};
use photon_api::captions::{CaptionLine, Captions, CaptionsVm};
use photon_api::{Observable, UserId};
use photon_platform::captions::{CaptionNews, Captioner, ModelPart, PartWriter};
use serde::{Deserialize, Serialize};

use crate::calls::CallSpawn;
use crate::request_ui_wake;
use crate::runtime::{KeyClock, shared_clock, sleep};
use crate::settings::{Setting, SettingsService};

/// Lines shown at a time; more would hide the pictures.
const LINES: usize = 3;
/// How long a line stays after it last changed.
const STAYS: Duration = Duration::from_secs(6);

/// Whether calls are captioned.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeptCaptions {
    on: bool,
}

impl Setting for KeptCaptions {
    const KEY: &'static str = "captions";
}

pub struct CaptionsShared {
    vm: Observable<CaptionsVm>,
    state: Mutex<State>,
    spawn: OnceLock<CallSpawn>,
    clock: Arc<dyn KeyClock + Send + Sync>,
}

#[derive(Default)]
struct State {
    /// Set once by the frontend, where the platform can write down speech.
    captioner: Option<Arc<dyn Captioner>>,
    settings: Option<Arc<SettingsService>>,
    in_call: bool,
    wanted: bool,
    /// Bytes of the speech model that are not here.
    to_fetch: u64,
    /// Counts the starts and stops, so that late words on an old one are not taken for new.
    run: u64,
    lines: Lines,
    /// A task waits to take the lines away.
    clearing: bool,
}

/// The latest lines, the newest last.
#[derive(Default)]
struct Lines(Vec<Line>);

struct Line {
    user: Arc<str>,
    text: String,
    ended: bool,
    changed: Duration,
}

impl Lines {
    /// `user` is saying `text`, all of a line so far.
    fn say(&mut self, user: Arc<str>, text: String, ended: bool, now: Duration) {
        let going = |line: &&mut Line| line.user == user && !line.ended;
        if let Some(line) = self.0.iter_mut().find(going) {
            line.text = text;
            line.ended = ended;
            line.changed = now;
            return;
        }
        self.0.push(Line {
            user,
            text,
            ended,
            changed: now,
        });
        let over = self.0.len().saturating_sub(LINES);
        self.0.drain(..over);
    }

    /// Takes away what is old, and says how long until the next is.
    fn clear(&mut self, now: Duration) -> Option<Duration> {
        self.0
            .retain(|line| now.saturating_sub(line.changed) < STAYS);
        let oldest = self.0.iter().map(|line| line.changed).min()?;
        Some(STAYS.saturating_sub(now.saturating_sub(oldest)))
    }

    fn vm(&self) -> Vec<CaptionLine> {
        let line = |line: &Line| CaptionLine {
            user: UserId::new(&*line.user),
            text: line.text.clone(),
        };
        self.0.iter().map(line).collect()
    }
}

impl std::fmt::Debug for CaptionsShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaptionsShared")
            .field("offered", &self.vm.snapshot().offered)
            .finish_non_exhaustive()
    }
}

/// One part of the model on its way.
pub struct Fetch {
    shared: Arc<CaptionsShared>,
    run: u64,
    writer: Option<Box<dyn PartWriter>>,
    /// Bytes of the model that are here, and of all of it.
    here: u64,
    all: u64,
    failed: Option<String>,
}

impl Fetch {
    /// Keeps `bytes`; `false` when no more are wanted.
    pub fn take(&mut self, bytes: &[u8]) -> bool {
        let Some(writer) = &mut self.writer else {
            return false;
        };
        if let Err(reason) = writer.write(bytes) {
            self.failed = Some(reason);
            return false;
        }
        let count = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        self.here = self.here.saturating_add(count);
        let percent = self.here.saturating_mul(100).checked_div(self.all);
        let percent = percent.and_then(|percent| u8::try_from(percent).ok());
        self.shared.fetched(self.run, percent.unwrap_or(100))
    }
}

impl Fetch {
    /// Keeps the part, unless it did not come or could not be written.
    fn finish(this: &Mutex<Self>, got: Result<(), String>) -> Result<(), String> {
        let mut fetch = this.lock().unwrap_or_else(PoisonError::into_inner);
        let (failed, writer) = (fetch.failed.take(), fetch.writer.take());
        drop(fetch);
        failed.map_or(got, Err)?;
        writer.map_or(Ok(()), PartWriter::finish)
    }
}

impl CaptionsShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(CaptionsVm::default(), request_ui_wake),
            state: Mutex::default(),
            spawn: OnceLock::new(),
            clock: shared_clock(),
        }
    }

    pub const fn vm(&self) -> &Observable<CaptionsVm> {
        &self.vm
    }

    /// Where the task that takes old lines away runs.
    pub fn use_spawn(&self, spawn: CallSpawn) {
        let _ = self.spawn.set(spawn);
    }

    /// Write calls down with `captioner`, if `settings` say so.
    pub fn use_captioner(&self, captioner: Arc<dyn Captioner>, settings: Arc<SettingsService>) {
        let mut state = self.lock();
        settings.keep::<KeptCaptions>();
        state.wanted = settings.value::<KeptCaptions>().is_some_and(|kept| kept.on);
        state.settings = Some(settings);
        state.to_fetch = bytes_of(&captioner.missing());
        state.captioner = Some(captioner);
        self.stands(&state, Captions::Off);
        drop(state);
    }

    /// The call changed. Captions go with it.
    pub fn call(self: &Arc<Self>, call: &CallVm) {
        let in_call = matches!(call.status, CallStatus::Connected);
        let mut state = self.lock();
        if state.in_call == in_call || state.captioner.is_none() {
            return;
        }
        state.in_call = in_call;
        // The model goes on coming after a call, for the next one.
        if matches!(self.vm.snapshot().captions, Captions::Fetching { .. }) {
            return;
        }
        if in_call && state.wanted {
            self.start(&mut state);
        } else {
            self.end(&mut state, Captions::Off);
        }
        drop(state);
    }

    /// Captions are wanted, or not any more. `true` when the model is to be fetched first,
    /// with [`Self::fetch`].
    pub fn show(self: &Arc<Self>, on: bool) -> bool {
        let mut state = self.lock();
        let Some(captioner) = state.captioner.clone() else {
            return false;
        };
        if state.wanted == on && self.vm.snapshot().wanted() == on {
            return false;
        }
        state.wanted = on;
        if let Some(settings) = &state.settings
            && let Err(error) = settings.set(&KeptCaptions { on })
        {
            tracing::warn!(%error, "whether calls are captioned was not kept");
        }
        let fetch = on && !captioner.missing().is_empty();
        if fetch {
            self.end(&mut state, Captions::Fetching { percent: 0 });
        } else if on && state.in_call {
            self.start(&mut state);
        } else {
            self.end(&mut state, Captions::Off);
        }
        drop(state);
        fetch
    }

    /// Fetches what is missing of the model with `get`, which hands each file's bytes to its
    /// [`Fetch`], then starts.
    pub async fn fetch<G, F, E>(self: Arc<Self>, get: G)
    where
        G: Fn(String, Arc<Mutex<Fetch>>) -> F,
        F: Future<Output = Result<(), E>>,
        E: std::fmt::Display,
    {
        let Some((run, captioner)) = self.running() else {
            return;
        };
        let missing = captioner.missing();
        let all = bytes_of(&missing);
        let mut here = 0;
        for part in missing {
            let writer = match captioner.begin(&part) {
                Ok(writer) => writer,
                Err(reason) => return self.not_fetched(run, &part, reason),
            };
            let fetch = Arc::new(Mutex::new(Fetch {
                shared: Arc::clone(&self),
                run,
                writer: Some(writer),
                here,
                all,
                failed: None,
            }));
            let got = get(part.url.clone(), Arc::clone(&fetch)).await;
            if let Err(reason) = Fetch::finish(&fetch, got.map_err(|error| error.to_string())) {
                return self.not_fetched(run, &part, reason);
            }
            here = here.saturating_add(part.bytes);
        }
        self.all_fetched(run);
    }

    /// The number of this run, and what writes it down.
    fn running(&self) -> Option<(u64, Arc<dyn Captioner>)> {
        let state = self.lock();
        let (run, captioner) = (state.run, state.captioner.clone());
        drop(state);
        captioner.map(|captioner| (run, captioner))
    }

    fn not_fetched(self: &Arc<Self>, run: u64, part: &ModelPart, reason: String) {
        tracing::warn!(part = %part.name, %reason, "the speech model was not fetched");
        self.told(run, CaptionNews::Failed { reason });
    }

    fn all_fetched(self: &Arc<Self>, run: u64) {
        let mut state = self.lock();
        if state.run != run {
            return;
        }
        tracing::info!("the speech model is here");
        state.to_fetch = 0;
        if state.in_call {
            self.start(&mut state);
        } else {
            self.end(&mut state, Captions::Off);
        }
        drop(state);
    }

    /// Says how much of the model is here; `false` when it is not wanted any more.
    fn fetched(&self, run: u64, percent: u8) -> bool {
        let state = self.lock();
        let wanted = state.run == run;
        if wanted {
            self.stands(&state, Captions::Fetching { percent });
        }
        drop(state);
        wanted
    }

    fn start(self: &Arc<Self>, state: &mut State) {
        let Some(captioner) = state.captioner.clone() else {
            return;
        };
        if !captioner.missing().is_empty() {
            self.end(state, Captions::Off);
            return;
        }
        state.run = state.run.wrapping_add(1);
        let run = state.run;
        let shared = Arc::downgrade(self);
        captioner.listen(Arc::new(move |news| {
            if let Some(shared) = shared.upgrade() {
                shared.told(run, news);
            }
        }));
        self.stands(state, Captions::Starting);
    }

    fn end(&self, state: &mut State, captions: Captions) {
        state.run = state.run.wrapping_add(1);
        if let Some(captioner) = &state.captioner {
            captioner.stop();
        }
        state.lines = Lines::default();
        self.stands(state, captions);
    }

    /// News of run number `run`.
    fn told(self: &Arc<Self>, run: u64, news: CaptionNews) {
        let mut state = self.lock();
        if state.run != run {
            return;
        }
        match news {
            CaptionNews::Listening => self.stands(&state, Captions::On),
            CaptionNews::Failed { reason } => {
                // It is not tried again by itself in every call.
                state.wanted = false;
                if let Some(captioner) = &state.captioner {
                    state.to_fetch = bytes_of(&captioner.missing());
                }
                self.end(
                    &mut state,
                    Captions::Failed {
                        reason: Arc::from(reason),
                    },
                );
            }
            CaptionNews::Said {
                user_id,
                text,
                ended,
            } => {
                let now = self.now();
                state.lines.say(user_id, text, ended, now);
                self.show_lines(&state);
                if !std::mem::replace(&mut state.clearing, true) {
                    self.clear_later();
                }
            }
        }
        drop(state);
    }

    /// Runs until every line is gone.
    fn clear_later(self: &Arc<Self>) {
        let Some(spawn) = self.spawn.get() else {
            return;
        };
        let shared = Arc::downgrade(self);
        spawn(Box::pin(async move {
            let mut wait = STAYS;
            loop {
                sleep(wait).await;
                let Some(shared) = shared.upgrade() else {
                    return;
                };
                let mut state = shared.lock();
                let next = state.lines.clear(shared.now());
                shared.show_lines(&state);
                state.clearing = next.is_some();
                drop(state);
                match next {
                    Some(next) => wait = next,
                    None => return,
                }
            }
        }));
    }

    fn show_lines(&self, state: &State) {
        self.stands(state, self.vm.snapshot().captions.clone());
    }

    /// Publishes with `state` held, so that publishes keep order.
    fn stands(&self, state: &State, captions: Captions) {
        let shown = CaptionsVm {
            offered: state.captioner.is_some(),
            to_fetch: state.to_fetch,
            lines: state.lines.vm(),
            captions,
        };
        if *self.vm.snapshot() != shown {
            self.vm.publish(shown);
        }
    }

    fn now(&self) -> Duration {
        Duration::from_millis(self.clock.now_ms())
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn bytes_of(parts: &[ModelPart]) -> u64 {
    parts.iter().map(|part| part.bytes).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn at(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    fn texts(lines: &Lines) -> Vec<String> {
        lines.vm().into_iter().map(|line| line.text).collect()
    }

    #[test]
    fn each_person_has_one_line_that_grows_until_it_is_done() {
        let mut lines = Lines::default();
        lines.say(Arc::from("@a:x"), "So".to_owned(), false, at(1));
        lines.say(Arc::from("@b:x"), "Yes".to_owned(), true, at(2));
        lines.say(Arc::from("@a:x"), "So we".to_owned(), true, at(3));
        lines.say(Arc::from("@a:x"), "Then".to_owned(), false, at(4));
        assert_eq!(texts(&lines), ["So we", "Yes", "Then"]);
        lines.say(Arc::from("@b:x"), "No".to_owned(), false, at(5));
        assert_eq!(texts(&lines), ["Yes", "Then", "No"]);
    }

    #[test]
    fn a_line_goes_some_seconds_after_it_last_changed() {
        let mut lines = Lines::default();
        lines.say(Arc::from("@a:x"), "Old".to_owned(), true, at(1));
        lines.say(Arc::from("@b:x"), "New".to_owned(), false, at(4));
        assert_eq!(lines.clear(at(5)), Some(at(2)));
        assert_eq!(lines.clear(at(7)), Some(at(3)));
        assert_eq!(texts(&lines), ["New"]);
        assert_eq!(lines.clear(at(10)), None);
    }
}
