//! The game being played, shown to others as the user's status (spec 021, B108).
//!
//! Off until the user turns it on, and nothing watches for games until then. The status is one
//! others can read, so it never replaces one the user wrote, and it goes when the game ends,
//! when the user is invisible, when Photon quits, and at the next start if none of those could
//! take it away.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_util::future::{Either, select};
use photon_api::UserId;
use photon_api::settings::{Edit, Page, PageInfo, Row, SettingsEditError};
use photon_platform::BoxFuture;
use photon_platform::games::{GameWatch, Watching};
use serde::{Deserialize, Serialize};
use tracing::Instrument as _;

use crate::calls::CallSpawn;
use crate::client_port::ClientPortError;
use crate::profile::Status;
use crate::settings::{Setting, SettingsService};

/// The page's place in the list: after the account.
pub const PAGE: PageInfo = PageInfo {
    id: "activity",
    title: "Activity",
    order: 12,
};

/// The row that says whether others see the game.
pub const SHOW_GAME: &str = "show-game";

/// The emoji of the status.
const EMOJI: &str = "🎮";
/// The limit MSC4426 sets to a status's text, in bytes.
const TEXT_MAX_BYTES: usize = 256;
/// The wait before the first retry; each one after waits that much longer.
const RETRY: Duration = Duration::from_secs(30);
/// The longest a sign-out or the end of Photon waits for the status to go.
const LAST_WAIT: Duration = Duration::from_secs(2);
/// How often a status the homeserver did not take is sent again.
const RETRIES: u32 = 5;

/// What it needs of the signed-in account.
pub trait StatusAccount: Send + Sync {
    /// The status `user` has.
    fn read(&self, user: &UserId) -> BoxFuture<'static, Result<Option<Status>, ClientPortError>>;

    /// Give `user`, who is signed in, `status`.
    fn write(
        &self,
        user: &UserId,
        status: Option<Status>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>>;

    /// Sign out of the account.
    fn sign_out(&self) -> BoxFuture<'static, Result<(), ClientPortError>>;
}

/// What is kept between starts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct PlayingPrefs {
    show: bool,
    /// What this device gave the account as its status and may still be there.
    sent: Option<Sent>,
}

impl Setting for PlayingPrefs {
    const KEY: &'static str = "playing";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Sent {
    user: String,
    /// More than one only while the homeserver has not confirmed the last.
    texts: Vec<String>,
}

/// What a frontend hands over for it to work.
#[derive(Clone)]
struct Wired {
    games: Arc<dyn GameWatch>,
    account: Arc<dyn StatusAccount>,
    spawn: CallSpawn,
    settings: Arc<SettingsService>,
}

#[derive(Default)]
struct State {
    wired: Option<Wired>,
    /// Keeps the watch for games going.
    watch: Option<Watching>,
    /// The status text for the game that runs.
    game: Option<String>,
    user: Option<UserId>,
    invisible: bool,
    /// A future is bringing the status in step.
    running: bool,
    /// The status the homeserver took from this run.
    confirmed: Option<String>,
    /// The game the user's own status hides.
    given_way: Option<String>,
}

/// Keeps the account's status in step with the game being played.
#[derive(Default)]
pub struct Playing {
    state: Mutex<State>,
}

impl std::fmt::Debug for Playing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Playing").finish_non_exhaustive()
    }
}

/// One change to make on the homeserver.
struct Step {
    account: Arc<dyn StatusAccount>,
    settings: Arc<SettingsService>,
    user: UserId,
    wanted: Option<String>,
    sent: Vec<String>,
}

/// How a [`Step`] went.
#[derive(Debug, PartialEq, Eq)]
enum Taken {
    Done,
    /// A status the user wrote is in the way.
    GaveWay,
}

impl State {
    fn prefs(&self) -> PlayingPrefs {
        self.wired
            .as_ref()
            .and_then(|wired| wired.settings.value::<PlayingPrefs>())
            .unwrap_or_default()
    }

    /// What is left to do for the signed-in user, if anything.
    fn step(&self) -> Option<Step> {
        self.step_to(self.game.clone().filter(|_| !self.invisible))
    }

    /// What is left to do for the status to be `wanted`, if anything.
    fn step_to(&self, wanted: Option<String>) -> Option<Step> {
        let wired = self.wired.as_ref()?;
        let user = self.user.clone()?;
        let sent = self
            .prefs()
            .sent
            .filter(|sent| sent.user == user.as_str())
            .map(|sent| sent.texts)
            .unwrap_or_default();
        let done = match &wanted {
            Some(_) => wanted == self.confirmed || wanted == self.given_way,
            None => sent.is_empty(),
        };
        if done {
            return None;
        }
        Some(Step {
            account: Arc::clone(&wired.account),
            settings: Arc::clone(&wired.settings),
            user,
            wanted,
            sent,
        })
    }
}

impl Playing {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Offer the switch, and watch `games` if it is on. `spawn` runs what asks the homeserver.
    pub(crate) fn wire(
        self: &Arc<Self>,
        games: Arc<dyn GameWatch>,
        account: Arc<dyn StatusAccount>,
        spawn: CallSpawn,
        settings: Arc<SettingsService>,
    ) {
        settings.keep::<PlayingPrefs>();
        self.state().wired = Some(Wired {
            games,
            account,
            spawn,
            settings,
        });
        self.follow();
    }

    /// Apply `edit` to `row` of the page.
    pub(crate) fn edit(self: &Arc<Self>, row: &str, edit: &Edit) -> Result<(), SettingsEditError> {
        let wired = self.state().wired.clone();
        let wired = wired.ok_or_else(|| SettingsEditError::UnknownPage {
            page: PAGE.id.to_owned(),
        })?;
        let (SHOW_GAME, Edit::Toggle(show)) = (row, edit) else {
            return Err(SettingsEditError::UnknownRow {
                page: PAGE.id.to_owned(),
                row: row.to_owned(),
            });
        };
        let kept = keep(&wired.settings, |prefs| prefs.show = *show);
        self.follow();
        kept
    }

    /// Who is signed in changed.
    pub(crate) fn user(self: &Arc<Self>, user: Option<UserId>) {
        {
            let mut state = self.state();
            if state.user != user {
                state.confirmed = None;
                state.given_way = None;
            }
            state.user = user;
        }
        self.settle();
    }

    /// Whether the user chose to look offline to others.
    pub(crate) fn invisible(self: &Arc<Self>, invisible: bool) {
        self.state().invisible = invisible;
        self.settle();
    }

    /// The sign-out to do in place of the plain one when there is a status to take away first.
    pub(crate) fn sign_out(&self) -> Option<BoxFuture<'static, Result<(), ClientPortError>>> {
        let status = self.leave()?;
        let account = Arc::clone(&self.state().wired.as_ref()?.account);
        Some(Box::pin(async move {
            status.await;
            account.sign_out().await
        }))
    }

    /// The account is about to sign out or Photon to quit: the future that takes the status
    /// away, if there is one. It ends within [`LAST_WAIT`].
    pub(crate) fn leave(&self) -> Option<BoxFuture<'static, ()>> {
        let step = {
            let mut state = self.state();
            let step = state.step_to(None);
            // What still runs, or is told of a game now, finds nothing to do.
            state.user = None;
            state.confirmed = None;
            step
        }?;
        Some(Box::pin(async move {
            let wait = crate::runtime::sleep(LAST_WAIT);
            match select(Box::pin(step.take()), Box::pin(wait)).await {
                Either::Left((Ok(_), _)) => {}
                Either::Left((Err(error), _)) => {
                    tracing::warn!(%error, "the game's status stays until the next start");
                }
                Either::Right(_) => {
                    tracing::warn!(
                        "no answer in time; the game's status stays until the next start"
                    );
                }
            }
        }))
    }

    /// Show the page, and watch for games only while the switch is on.
    fn follow(self: &Arc<Self>) {
        let (wired, prefs) = {
            let state = self.state();
            (state.wired.clone(), state.prefs())
        };
        let Some(wired) = wired else {
            return;
        };
        wired.settings.show(page(prefs.show));
        if !prefs.show {
            let watch = {
                let mut state = self.state();
                state.game = None;
                state.watch.take()
            };
            // Outside the lock: the watch may be telling of a change right now.
            drop(watch);
            // One such change can have come in between.
            self.state().game = None;
        } else if self.state().watch.is_none() {
            let playing = Arc::downgrade(self);
            let watch = wired.games.watch(Arc::new(move |game| {
                if let Some(playing) = playing.upgrade() {
                    playing.game(game);
                }
            }));
            self.state().watch = Some(watch);
        }
        self.settle();
    }

    fn game(self: &Arc<Self>, game: Option<String>) {
        // The name says what the person does, so it is not logged.
        tracing::debug!(playing = game.is_some(), "the game changed");
        {
            let mut state = self.state();
            state.game = game.map(|name| text_of(&name));
            state.given_way = None;
        }
        self.settle();
    }

    /// Bring the homeserver in step, unless a future does so already.
    fn settle(self: &Arc<Self>) {
        let spawn = {
            let mut state = self.state();
            if state.running || state.step().is_none() {
                return;
            }
            let Some(wired) = &state.wired else {
                return;
            };
            let spawn = Arc::clone(&wired.spawn);
            state.running = true;
            spawn
        };
        let playing = Arc::clone(self);
        spawn(Box::pin(
            async move { playing.run().await }.instrument(tracing::info_span!("playing.settle")),
        ));
    }

    async fn run(self: Arc<Self>) {
        let mut failures = 0;
        loop {
            let step = {
                let mut state = self.state();
                let step = state.step().filter(|_| failures < RETRIES);
                state.running = step.is_some();
                step
            };
            let Some(step) = step else {
                return;
            };
            let wanted = step.wanted.clone();
            match step.take().await {
                Ok(taken) => {
                    failures = 0;
                    let mut state = self.state();
                    if taken == Taken::Done {
                        state.confirmed = wanted;
                    } else {
                        tracing::debug!("the user's own status stays");
                        state.confirmed = None;
                        state.given_way = wanted;
                    }
                }
                Err(error) => {
                    failures = failures.saturating_add(1);
                    tracing::warn!(%error, failures, "could not change the game's status");
                    crate::runtime::sleep(RETRY.saturating_mul(failures)).await;
                }
            }
        }
    }
}

impl Step {
    async fn take(self) -> Result<Taken, ClientPortError> {
        let shown = self.account.read(&self.user).await?;
        let ours = shown.as_ref().is_some_and(|shown| {
            shown.emoji.as_deref() == Some(EMOJI)
                && shown
                    .text
                    .as_ref()
                    .is_some_and(|text| self.sent.contains(text))
        });
        if shown.is_some() && !ours {
            self.keep_sent(Vec::new());
            return Ok(Taken::GaveWay);
        }
        if let Some(text) = &self.wanted {
            // Kept first: after a crash or a lost answer it is still known whose status it is.
            let mut texts = self.sent.clone();
            if !texts.contains(text) {
                texts.push(text.clone());
            }
            self.keep_sent(texts);
        }
        let status = self.wanted.clone().map(|text| Status {
            emoji: Some(EMOJI.to_owned()),
            text: Some(text),
        });
        if status != shown {
            self.account.write(&self.user, status).await?;
        }
        self.keep_sent(self.wanted.iter().cloned().collect());
        Ok(Taken::Done)
    }

    fn keep_sent(&self, texts: Vec<String>) {
        // A failure is logged where it happens; the value still holds until Photon quits.
        let _ = keep(&self.settings, |prefs| {
            prefs.sent = (!texts.is_empty()).then(|| Sent {
                user: self.user.as_str().to_owned(),
                texts,
            });
        });
    }
}

fn keep(
    settings: &SettingsService,
    change: impl FnOnce(&mut PlayingPrefs),
) -> Result<(), SettingsEditError> {
    let mut prefs = settings.value::<PlayingPrefs>().unwrap_or_default();
    change(&mut prefs);
    settings.set(&prefs).map(drop).map_err(|error| {
        tracing::warn!(%error, "could not keep the activity settings");
        SettingsEditError::Save {
            page: PAGE.id.to_owned(),
            reason: error.to_string(),
        }
    })
}

/// The status text for the game `name`.
fn text_of(name: &str) -> String {
    let mut text = format!("Playing {}", name.trim());
    text.truncate(text.floor_char_boundary(TEXT_MAX_BYTES));
    text
}

fn page(show: bool) -> Page {
    let row = Row::toggle(SHOW_GAME, "Show the Steam game I am playing", show).hint(
        "Your status says so while it runs, to everyone who can see your profile. A status you \
         wrote yourself stays, and nothing shows while you are invisible.",
    );
    Page {
        info: PAGE,
        rows: vec![row],
    }
}
