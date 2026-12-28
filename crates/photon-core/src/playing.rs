//! The game being played, or the music playing, shown to others as the user's status (spec 021,
//! B108 and B114).
//!
//! Each is off until the user turns it on, and nothing watches for it until then. The status is
//! one others can read, so it never replaces one the user wrote, and it goes when the game or
//! the music ends, when the user is invisible, when Photon quits, and at the next start if none
//! of those could take it away. A game goes before music.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use futures_util::future::{Either, select};
use photon_api::UserId;
use photon_api::settings::Edit;
use photon_api::settings::Page;
use photon_api::settings::PageGroup;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use photon_api::settings::SettingsEditError;
use photon_platform::BoxFuture;
use photon_platform::games::{Game, GameWatch, Watching};
use photon_platform::music::{MusicWatch, Track};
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
    group: PageGroup::Account,
    order: 12,
};

/// The row that says whether others see the game.
pub const SHOW_GAME: &str = "show-game";

/// The row that says whether others see the music.
pub const SHOW_MUSIC: &str = "show-music";

/// How long a track plays, or the music rests, before the status says so: skipping through an
/// album or the gap between two tracks changes nothing.
const TRACK_SETTLES: Duration = Duration::from_secs(10);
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
    show_music: bool,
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

/// What the status can tell of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Doing {
    Game,
    Music,
}

impl Doing {
    /// Both, the one that goes first first.
    const ALL: [Self; 2] = [Self::Game, Self::Music];

    /// The emoji of its status.
    const fn emoji(self) -> &'static str {
        match self {
            Self::Game => "🎮",
            Self::Music => "🎵",
        }
    }
}

impl PlayingPrefs {
    const fn shows(&self, doing: Doing) -> bool {
        match doing {
            Doing::Game => self.show,
            Doing::Music => self.show_music,
        }
    }
}

/// A status this module gives the account.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Told {
    doing: Doing,
    text: String,
}

/// Starts a watch that tells `Playing` of each change.
type StartWatch = Arc<dyn Fn(&Arc<Playing>) -> Watching + Send + Sync>;

/// Games or music, as far as this computer can tell.
#[derive(Default)]
struct Source {
    /// How to watch for it; `None` where it cannot be told.
    start: Option<StartWatch>,
    /// Keeps the watch going.
    watch: Option<Watching>,
    /// The status text for what is on now.
    now: Option<String>,
}

/// What a frontend hands over for it to work.
#[derive(Clone)]
struct Wired {
    account: Arc<dyn StatusAccount>,
    spawn: CallSpawn,
    settings: Arc<SettingsService>,
}

#[derive(Default)]
struct State {
    wired: Option<Wired>,
    games: Source,
    /// Asked for the game that runs now, whether or not others see it.
    steam: Option<Arc<dyn GameWatch>>,
    music: Source,
    /// Counts the changes of the music, so only the last one is told once it has settled.
    music_changes: u64,
    user: Option<UserId>,
    invisible: bool,
    /// A future is bringing the status in step.
    running: bool,
    /// The status the homeserver took from this run.
    confirmed: Option<Told>,
    /// What the user's own status hides.
    given_way: Option<Told>,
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
    wanted: Option<Told>,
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

    const fn source(&mut self, doing: Doing) -> &mut Source {
        match doing {
            Doing::Game => &mut self.games,
            Doing::Music => &mut self.music,
        }
    }

    /// Forget what is on, and give back the watch for it.
    fn forget(&mut self, doing: Doing) -> Option<Watching> {
        if matches!(doing, Doing::Music) {
            // Music that is still settling is not told after this.
            self.music_changes = self.music_changes.wrapping_add(1);
        }
        let source = self.source(doing);
        source.now = None;
        source.watch.take()
    }

    /// How to watch for it, unless that is being done.
    fn to_start(&self, doing: Doing) -> Option<StartWatch> {
        let source = match doing {
            Doing::Game => &self.games,
            Doing::Music => &self.music,
        };
        source.start.clone().filter(|_| source.watch.is_none())
    }

    /// The status for what is on now, a game before music.
    fn told(&self) -> Option<Told> {
        let on = |doing, source: &Source| {
            let text = source.now.clone()?;
            Some(Told { doing, text })
        };
        on(Doing::Game, &self.games).or_else(|| on(Doing::Music, &self.music))
    }

    /// What is left to do for the signed-in user, if anything.
    fn step(&self) -> Option<Step> {
        self.step_to(self.told().filter(|_| !self.invisible))
    }

    /// What is left to do for the status to be `wanted`, if anything.
    fn step_to(&self, wanted: Option<Told>) -> Option<Step> {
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

    /// The game that runs on this computer now, for the user to ask others to.
    pub(crate) fn game_now(&self) -> BoxFuture<'static, Option<Game>> {
        let steam = self.state().steam.clone();
        steam.map_or_else(
            || -> BoxFuture<'static, Option<Game>> { Box::pin(std::future::ready(None)) },
            |steam| steam.now(),
        )
    }

    /// Offer the switch for `games`, and watch them if it is on. `spawn` runs what asks the
    /// homeserver.
    pub(crate) fn wire_games(
        self: &Arc<Self>,
        games: Arc<dyn GameWatch>,
        account: Arc<dyn StatusAccount>,
        spawn: CallSpawn,
        settings: Arc<SettingsService>,
    ) {
        self.state().steam = Some(Arc::clone(&games));
        let start: StartWatch = Arc::new(move |playing| {
            let playing = Arc::downgrade(playing);
            games.watch(Arc::new(move |game| {
                if let Some(playing) = playing.upgrade() {
                    playing.game(game);
                }
            }))
        });
        self.wire(Doing::Game, start, account, spawn, settings);
    }

    /// Offer the switch for `music`, and listen for it if it is on, as [`Self::wire_games`].
    pub(crate) fn wire_music(
        self: &Arc<Self>,
        music: Arc<dyn MusicWatch>,
        account: Arc<dyn StatusAccount>,
        spawn: CallSpawn,
        settings: Arc<SettingsService>,
    ) {
        let start: StartWatch = Arc::new(move |playing| {
            let playing = Arc::downgrade(playing);
            music.watch(Arc::new(move |track| {
                if let Some(playing) = playing.upgrade() {
                    playing.music(track);
                }
            }))
        });
        self.wire(Doing::Music, start, account, spawn, settings);
    }

    fn wire(
        self: &Arc<Self>,
        doing: Doing,
        start: StartWatch,
        account: Arc<dyn StatusAccount>,
        spawn: CallSpawn,
        settings: Arc<SettingsService>,
    ) {
        settings.keep::<PlayingPrefs>();
        {
            let mut state = self.state();
            state.source(doing).start = Some(start);
            state.wired = Some(Wired {
                account,
                spawn,
                settings,
            });
        }
        self.follow();
    }

    /// Apply `edit` to `row` of the page.
    pub(crate) fn edit(self: &Arc<Self>, row: &str, edit: &Edit) -> Result<(), SettingsEditError> {
        let wired = self.state().wired.clone();
        let wired = wired.ok_or_else(|| SettingsEditError::UnknownPage {
            page: PAGE.id.to_owned(),
        })?;
        let kept = match (row, edit) {
            (SHOW_GAME, Edit::Toggle(show)) => keep(&wired.settings, |prefs| prefs.show = *show),
            (SHOW_MUSIC, Edit::Toggle(show)) => {
                keep(&wired.settings, |prefs| prefs.show_music = *show)
            }
            _ => {
                return Err(SettingsEditError::UnknownRow {
                    page: PAGE.id.to_owned(),
                    row: row.to_owned(),
                });
            }
        };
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
                    tracing::warn!(%error, "the status stays until the next start");
                }
                Either::Right(_) => {
                    tracing::warn!(
                        "no answer in time; the status stays until the next start"
                    );
                }
            }
        }))
    }

    /// Show the page, and watch only for what is switched on.
    fn follow(self: &Arc<Self>) {
        let (wired, prefs, offered) = {
            let state = self.state();
            let offered = [state.games.start.is_some(), state.music.start.is_some()];
            (state.wired.clone(), state.prefs(), offered)
        };
        let Some(wired) = wired else {
            return;
        };
        wired.settings.show(page(&prefs, offered));
        for doing in Doing::ALL {
            self.watch(doing, prefs.shows(doing));
        }
        self.settle();
    }

    /// Watch for `doing` while it `shows`, and forget it otherwise.
    fn watch(self: &Arc<Self>, doing: Doing, shows: bool) {
        if !shows {
            let watch = self.state().forget(doing);
            // Outside the lock: the watch may be telling of a change right now.
            drop(watch);
            return;
        }
        let start = self.state().to_start(doing);
        if let Some(start) = start {
            let watch = start(self);
            self.state().source(doing).watch = Some(watch);
        }
    }

    fn game(self: &Arc<Self>, game: Option<String>) {
        // The name says what the person does, so it is not logged.
        tracing::debug!(playing = game.is_some(), "the game changed");
        self.now(Doing::Game, game.map(|name| game_text(&name)));
    }

    /// The music changed: told once it has stayed so for a while.
    fn music(self: &Arc<Self>, track: Option<Track>) {
        tracing::debug!(playing = track.is_some(), "the music changed");
        let (change, spawn) = {
            let mut state = self.state();
            state.music_changes = state.music_changes.wrapping_add(1);
            let Some(wired) = &state.wired else {
                return;
            };
            (state.music_changes, Arc::clone(&wired.spawn))
        };
        let playing = Arc::downgrade(self);
        spawn(Box::pin(async move {
            crate::runtime::sleep(TRACK_SETTLES).await;
            if let Some(playing) = playing.upgrade()
                && playing.state().music_changes == change
            {
                playing.now(Doing::Music, track.as_ref().map(music_text));
            }
        }));
    }

    /// `text` is the status for what is on now.
    fn now(self: &Arc<Self>, doing: Doing, text: Option<String>) {
        {
            let mut state = self.state();
            // The last word of a watch that has just been switched off.
            if !state.prefs().shows(doing) {
                return;
            }
            state.source(doing).now = text;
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
                    failures = failures.wrapping_add(1);
                    tracing::warn!(%error, failures, "could not change the status");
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
            Doing::ALL
                .iter()
                .any(|doing| shown.emoji.as_deref() == Some(doing.emoji()))
                && shown
                    .text
                    .as_ref()
                    .is_some_and(|text| self.sent.contains(text))
        });
        if shown.is_some() && !ours {
            self.keep_sent(Vec::new());
            return Ok(Taken::GaveWay);
        }
        if let Some(Told { text, .. }) = &self.wanted {
            // Kept first: after a crash or a lost answer it is still known whose status it is.
            let mut texts = self.sent.clone();
            if !texts.contains(text) {
                texts.push(text.clone());
            }
            self.keep_sent(texts);
        }
        let status = self.wanted.as_ref().map(|told| Status {
            emoji: Some(told.doing.emoji().to_owned()),
            text: Some(told.text.clone()),
        });
        if status != shown {
            self.account.write(&self.user, status).await?;
        }
        self.keep_sent(self.wanted.iter().map(|told| told.text.clone()).collect());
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
fn game_text(name: &str) -> String {
    cut(format!("Playing {}", name.trim()))
}

/// The status text for `track`.
fn music_text(track: &Track) -> String {
    let (title, artist) = (track.title.trim(), track.artist.trim());
    cut(format!("Listening to {title} by {artist}"))
}

/// `text` as far as a status holds it.
fn cut(mut text: String) -> String {
    text.truncate(text.floor_char_boundary(TEXT_MAX_BYTES));
    text
}

/// The page, with a switch for games and one for music where each is `offered`.
fn page(prefs: &PlayingPrefs, [games, music]: [bool; 2]) -> Page {
    let game = Row::toggle(SHOW_GAME, "Show the Steam game I am playing", prefs.show).hint(
        "Your status says so while it runs, to everyone who can see your profile. A status you \
         wrote yourself stays, and nothing shows while you are invisible.",
    );
    let track = Row::toggle(SHOW_MUSIC, "Show the music I am listening to", prefs.show_music).hint(
        "The title and artist, from music players only, to everyone who can see your profile. \
         What a browser or a video player plays is never shown.",
    );
    Page {
        info: PAGE,
        rows: [games.then_some(game), music.then_some(track)]
            .into_iter()
            .flatten()
            .collect(),
    }
}
