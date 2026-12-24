//! The account's notification rules on the notifications page (spec 021 R7).
//!
//! An edit shows at once and is saved in turn; one the homeserver refuses is taken back.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures_util::StreamExt as _;
use futures_util::future::{AbortHandle, AbortRegistration, Either, select};
use photon_api::account_notify::{AccountNotify, NotifyChange};
use photon_api::room_notify::NotifyMode;
use photon_api::settings::{Edit, Row, SettingsEditError};

use crate::client_port::RoomsPort;
use crate::request_ui_wake;
use crate::settings::SettingsService;
use crate::settings::sections::notifications::PAGE;

const DIRECT: &str = "account-direct";
const EVERYONE: &str = "account-everyone";
const GROUPS: &str = "account-groups";
const KEYWORDS: &str = "account-keywords";
const FAILED: &str = "account-failed";

/// What a kind of room can do by default. Muting is a choice for one room.
const MODES: [NotifyMode; 2] = [NotifyMode::All, NotifyMode::Mentions];

/// Whether `row` of the notifications page is one of the account's.
pub fn takes(row: &str) -> bool {
    [DIRECT, GROUPS, EVERYONE, KEYWORDS].contains(&row)
}

/// The account's rules and the edits on their way to the homeserver.
#[derive(Debug)]
pub struct AccountNotifyShared {
    state: Mutex<State>,
}

#[derive(Debug)]
struct State {
    settings: Arc<SettingsService>,
    /// Bumped at sign-out, so that nothing of the old account arrives after it.
    generation: u64,
    /// The rules as the homeserver has them; `None` until they are read.
    rules: Option<AccountNotify>,
    /// The edits not yet saved, oldest first. The first one is being saved.
    pending: VecDeque<NotifyChange>,
    /// The last save was refused.
    failed: bool,
    /// The rules were asked for since the sign-in.
    asked: bool,
    running: Option<Running>,
}

/// The one future that reads and saves.
#[derive(Debug)]
struct Running {
    /// Tells it there is an edit.
    edited: UnboundedSender<()>,
    stop: AbortHandle,
}

/// What [`AccountNotifyShared::start`] hands the future to run.
pub struct Start {
    generation: u64,
    edited: UnboundedReceiver<()>,
    pub stop: AbortRegistration,
}

impl AccountNotifyShared {
    #[must_use]
    pub const fn new(settings: Arc<SettingsService>) -> Self {
        Self {
            state: Mutex::new(State {
                settings,
                generation: 0,
                rules: None,
                pending: VecDeque::new(),
                failed: false,
                asked: false,
                running: None,
            }),
        }
    }

    /// Show the rows in `settings` from now on.
    pub fn use_settings(&self, settings: Arc<SettingsService>) {
        let mut state = self.state();
        state.settings = settings;
        state.show();
    }

    /// Forget the account, as it signs out.
    pub fn clear(&self) {
        let mut state = self.state();
        if let Some(running) = state.running.take() {
            running.stop.abort();
        }
        state.generation = state.generation.wrapping_add(1);
        state.rules = None;
        state.pending.clear();
        state.failed = false;
        state.asked = false;
        state.show();
    }

    /// Show `edit` to `row`, and leave it to be saved.
    ///
    /// # Errors
    /// [`SettingsEditError::UnknownRow`] before the rules are read, and for an edit the row
    /// does not take.
    pub fn edit(&self, row: &str, edit: &Edit) -> Result<(), SettingsEditError> {
        let mut state = self.state();
        let changes = state
            .shown()
            .and_then(|shown| changes(&shown, row, edit))
            .ok_or_else(|| SettingsEditError::UnknownRow {
                page: PAGE.id.to_owned(),
                row: row.to_owned(),
            })?;
        if changes.is_empty() {
            return Ok(());
        }
        state.pending.extend(changes);
        state.failed = false;
        state.show();
        if let Some(running) = &state.running {
            let _ = running.edited.unbounded_send(());
        }
        drop(state);
        Ok(())
    }

    /// Start the one future that reads and saves, if none runs and there is work for it.
    pub fn start(&self) -> Option<Start> {
        let mut state = self.state();
        if state.running.is_some() || (state.asked && state.pending.is_empty()) {
            return None;
        }
        state.asked = true;
        let (sender, edited) = unbounded();
        let (handle, stop) = AbortHandle::new_pair();
        state.running = Some(Running {
            edited: sender,
            stop: handle,
        });
        Some(Start {
            generation: state.generation,
            edited,
            stop,
        })
    }

    /// Save each edit, and between them wait for the homeserver's rules to change.
    pub async fn run(&self, port: impl RoomsPort, generation: u64, mut edited: UnboundedReceiver<()>) {
        loop {
            if let Some(change) = self.next(generation) {
                let saved = port.change_account_notify(change).await;
                if let Err(error) = &saved {
                    tracing::warn!(%error, "account notifications not changed");
                }
                self.saved(generation, saved.is_ok());
                continue;
            }
            let read = port.account_notify(self.state().rules.clone());
            match select(read, edited.next()).await {
                Either::Left((Ok(rules), _)) => self.read(generation, rules),
                Either::Left((Err(error), _)) => {
                    tracing::debug!(%error, "account notifications no longer followed");
                    break;
                }
                Either::Right(_) => {}
            }
        }
        self.ended(generation);
    }

    fn next(&self, generation: u64) -> Option<NotifyChange> {
        let state = self.state();
        (state.generation == generation)
            .then(|| state.pending.front().cloned())
            .flatten()
    }

    fn saved(&self, generation: u64, saved: bool) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        if let Some(change) = state.pending.pop_front()
            && saved
            && let Some(rules) = &mut state.rules
        {
            rules.apply(&change);
        }
        state.failed |= !saved;
        state.show();
    }

    fn read(&self, generation: u64, rules: AccountNotify) {
        let mut state = self.state();
        if state.generation == generation {
            state.rules = Some(rules);
            state.show();
        }
    }

    fn ended(&self, generation: u64) {
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        state.running = None;
        let left = !state.pending.is_empty();
        drop(state);
        if left {
            // An edit came as it ended: the next poll starts another.
            request_ui_wake();
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Start {
    /// The generation to run for, and where it hears of edits.
    pub fn into_parts(self) -> (u64, UnboundedReceiver<()>, AbortRegistration) {
        (self.generation, self.edited, self.stop)
    }
}

impl State {
    /// The rules with the edits on their way made.
    fn shown(&self) -> Option<AccountNotify> {
        let mut shown = self.rules.clone()?;
        for change in &self.pending {
            shown.apply(change);
        }
        Some(shown)
    }

    fn show(&self) {
        let rows = self
            .shown()
            .map_or_else(Vec::new, |shown| rows(&shown, self.failed));
        self.settings.show_more(PAGE.id, rows);
    }
}

fn rows(rules: &AccountNotify, failed: bool) -> Vec<Row> {
    let choice = |id, label: &str, mode: Option<NotifyMode>| {
        let selected = MODES.iter().position(|offered| Some(*offered) == mode);
        // Past the end lights none.
        Row::choice(
            id,
            label,
            MODES.map(NotifyMode::label),
            selected.unwrap_or(MODES.len()),
        )
    };
    let mut rows = vec![
        choice(DIRECT, "Chats with one person", rules.direct),
        choice(GROUPS, "Larger rooms", rules.groups)
            .hint("For rooms with no choice of their own, in every app of your account."),
    ];
    if let Some(on) = rules.everyone {
        rows.push(Row::toggle(EVERYONE, "Mentions of everyone", on).hint(
            "A message to the whole room (@room) notifies like a mention of you. Off, it counts \
             as any other message.",
        ));
    }
    rows.push(
        Row::text(
            KEYWORDS,
            "Keywords",
            rules.keywords.join(", "),
            "None",
        )
        .hint("Messages with one of these words notify like a mention. Put commas between them."),
    );
    if failed {
        rows.push(Row::note(
            FAILED,
            "Your homeserver did not save the last change. Try it again.",
        ));
    }
    rows
}

/// What `edit` to `row` changes in `shown`; `None` when the row does not take it.
fn changes(shown: &AccountNotify, row: &str, edit: &Edit) -> Option<Vec<NotifyChange>> {
    let picked = |index: &usize| MODES.get(*index).copied();
    match (row, edit) {
        (DIRECT, Edit::Choose(index)) => {
            let mode = picked(index)?;
            Some(changed(shown.direct, mode, NotifyChange::Direct(mode)))
        }
        (GROUPS, Edit::Choose(index)) => {
            let mode = picked(index)?;
            Some(changed(shown.groups, mode, NotifyChange::Groups(mode)))
        }
        (EVERYONE, Edit::Toggle(on)) => {
            let now = shown.everyone?;
            Some(if now == *on { Vec::new() } else { vec![NotifyChange::Everyone(*on)] })
        }
        (KEYWORDS, Edit::Text(text)) => {
            let words: Vec<&str> = text
                .split(',')
                .map(str::trim)
                .filter(|word| !word.is_empty())
                .collect();
            let gone = shown
                .keywords
                .iter()
                .filter(|kept| !words.contains(&kept.as_str()))
                .cloned()
                .map(NotifyChange::RemoveKeyword);
            let new = words
                .iter()
                .filter(|word| !shown.keywords.iter().any(|kept| kept == *word))
                .map(|word| NotifyChange::AddKeyword((*word).to_owned()));
            Some(gone.chain(new).collect())
        }
        _ => None,
    }
}

fn changed(now: Option<NotifyMode>, mode: NotifyMode, change: NotifyChange) -> Vec<NotifyChange> {
    if now == Some(mode) {
        Vec::new()
    } else {
        vec![change]
    }
}
