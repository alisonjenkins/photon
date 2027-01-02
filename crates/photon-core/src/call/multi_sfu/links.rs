//! The links to the other homeservers' SFUs: which are up, what each has to be told, and the
//! background task that keeps each one up.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use futures_util::future::{AbortHandle, Either, abortable, select};
use photon_matrixrtc::sfu_plan::{HomeSfu, Refusal, Route, SfuKey, SfuPlan};
use photon_platform::MaybeSend;
use photon_platform::call_media::WordsHeard;
use photon_platform::call_media::{
    CallMediaBackend, CameraView, ConnectError, FrameKey, MediaSession, MissingSfu,
    MissingSfuReason, ParticipantId, SfuAddress, TrackId,
};
use tracing::Instrument as _;

use super::RemoteSfus;
use crate::call::recovery::Recovery;
use crate::call::recovery::Step;
use crate::runtime::sleep;

/// The wait before a link is tried again; doubled after each failure in a row.
const FIRST_RETRY: Duration = Duration::from_secs(1);
/// The longest wait between two tries. A link up for longer than this starts over at
/// [`FIRST_RETRY`] when it is lost.
const LONGEST_RETRY: Duration = Duration::from_secs(30);
/// How long one try may take, so a server that accepts and says nothing is tried again.
const TRY_TIMEOUT: Duration = Duration::from_secs(30);
/// How often a link checks that it is still up. The transports expose no push signal.
const POLL: Duration = Duration::from_secs(1);
/// How many tries in a row must fail before a link that never was up is said to be missing. The
/// first few often fail as a call starts.
const TRIES_BEFORE_MISSING: u32 = 3;

/// What a link needs to reach its SFU.
#[derive(Clone)]
pub(super) struct Dialler {
    pub media: Arc<dyn CallMediaBackend>,
    pub remotes: Arc<dyn RemoteSfus>,
}

/// Why one try to bring a link up failed.
#[derive(Debug, thiserror::Error)]
enum DialError {
    #[error("no grant for the SFU")]
    Grant(#[from] photon_matrixrtc::sfu_grant::SfuGrantError),
    #[error("could not join the SFU")]
    Connect(#[from] ConnectError),
    #[error("the SFU did not answer in time")]
    TimedOut,
}

impl DialError {
    /// The SFU answered and has nobody on it: the people whose memberships name it have not
    /// come yet, or left without saying so.
    const fn is_empty_sfu(&self) -> bool {
        matches!(self, Self::Connect(ConnectError::NoRoom { .. }))
    }
}

impl Dialler {
    async fn dial(&self, sfu: &SfuAddress) -> Result<Box<dyn MediaSession>, DialError> {
        let joining = Box::pin(async {
            let grant = self.remotes.grant(sfu).await?;
            Ok(self.media.connect(grant).await?)
        });
        match select(joining, Box::pin(sleep(TRY_TIMEOUT))).await {
            Either::Left((joined, _)) => joined,
            Either::Right(((), _)) => Err(DialError::TimedOut),
        }
    }
}

/// One SFU, while its link is up.
#[derive(Clone)]
pub(super) struct Up {
    key: SfuKey,
    /// Which of the link's connections this is. A track is dead once a later one replaced it.
    connection: u64,
    pub session: Arc<dyn MediaSession>,
}

/// Where a participant's media is reached now.
pub(super) enum Place {
    Home,
    Link(Up),
    /// On an SFU we are not on now, or will not join.
    Away,
}

/// Stops a link's task when the link is dropped.
struct StopOnDrop(AbortHandle);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct Link {
    /// Tells this link from an earlier one to the same SFU, whose task may still be ending.
    id: u64,
    up: Option<Up>,
    /// Failed tries since it last worked.
    failures: u32,
    _task: StopOnDrop,
}

struct StoredKey {
    participant: ParticipantId,
    index: u8,
    key: FrameKey,
}

/// A remote track the call was handed, and the connection it came over.
struct HeldTrack {
    participant: ParticipantId,
    key: SfuKey,
    connection: u64,
}

struct State {
    home: HomeSfu,
    members: Vec<(ParticipantId, SfuAddress)>,
    plan: SfuPlan,
    links: BTreeMap<SfuKey, Link>,
    /// The next link id or connection number.
    next: u64,
    tracks: HashMap<TrackId, HeldTrack>,
    // What the call has set, for links that come up later.
    keys: Vec<StoredKey>,
    identities: Vec<(String, ParticipantId)>,
    volumes: HashMap<String, f32>,
    share_volumes: HashMap<String, f32>,
    deafened: bool,
    shares_heard: HashMap<String, bool>,
    camera_views: Vec<(ParticipantId, CameraView)>,
    words_heard: Option<WordsHeard>,
}

impl State {
    const fn number(&mut self) -> u64 {
        let number = self.next;
        self.next = self.next.wrapping_add(1);
        number
    }

    fn is_on(&self, participant: &ParticipantId, key: Option<&SfuKey>) -> bool {
        match (self.plan.route(participant), key) {
            (Route::Home, None) => true,
            (Route::Remote(theirs), Some(key)) => theirs == key,
            _ => false,
        }
    }

    fn sessions(&self) -> impl Iterator<Item = &Up> {
        self.links.values().filter_map(|link| link.up.as_ref())
    }

    /// Tells `up` who may be on it.
    fn give_identities(&self, up: &Up) {
        let own = self
            .identities
            .iter()
            .filter(|(_, participant)| self.is_on(participant, Some(&up.key)))
            .cloned()
            .collect();
        up.session.set_participant_identities(own);
    }

    /// Gives `up` the stored keys of its own people, except those `had` already covered.
    fn give_keys(&self, up: &Up, had: impl Fn(&ParticipantId) -> bool) {
        for stored in &self.keys {
            if self.is_on(&stored.participant, Some(&up.key)) && !had(&stored.participant) {
                install(up, &stored.participant, stored.index, &stored.key);
            }
        }
    }

    /// Gives a link that just came up everything the call has set.
    fn brief(&self, up: &Up) {
        self.give_identities(up);
        self.give_keys(up, |_| false);
        if let Some(heard) = &self.words_heard {
            up.session.hear_words(Arc::clone(heard));
        }
        for (user_id, gain) in &self.volumes {
            up.session.set_volume(user_id, *gain);
        }
        for (user_id, gain) in &self.share_volumes {
            up.session.set_share_volume(user_id, *gain);
        }
        if self.deafened {
            up.session.set_deafened(true);
        }
        for (user_id, heard) in &self.shares_heard {
            up.session.set_share_audio_heard(user_id, *heard);
        }
        if !self.camera_views.is_empty() {
            up.session.set_camera_views(self.camera_views.clone());
        }
    }
}

/// A refusal is logged, never with key bytes: that person stays unheard, the rest play on.
fn install(up: &Up, participant: &ParticipantId, index: u8, key: &FrameKey) {
    if let Err(error) = up
        .session
        .set_frame_key(participant.clone(), index, key.clone())
    {
        tracing::warn!(?participant, index, %error, "another server's session refused a frame key");
    }
}

/// Every link of one call session, and what they are told. Dropping it ends them all.
pub(super) struct Links {
    dialler: Dialler,
    state: Mutex<State>,
}

impl Links {
    pub(super) fn new(home: HomeSfu, dialler: Dialler) -> Arc<Self> {
        Arc::new(Self {
            dialler,
            state: Mutex::new(State {
                home,
                members: Vec::new(),
                plan: SfuPlan::default(),
                links: BTreeMap::new(),
                next: 0,
                tracks: HashMap::new(),
                keys: Vec::new(),
                identities: Vec::new(),
                volumes: HashMap::new(),
                share_volumes: HashMap::new(),
                deafened: false,
                shares_heard: HashMap::new(),
                camera_views: Vec::new(),
                words_heard: None,
            }),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Joins the SFUs `members` publish on and leaves those nobody is on any more.
    pub(super) fn follow(self: &Arc<Self>, members: &[(ParticipantId, SfuAddress)]) {
        let mut state = self.lock();
        let joined = state.links.keys().cloned().collect();
        let plan = SfuPlan::new(&state.home, members, &joined);
        if plan == state.plan {
            return;
        }
        state.members = members.to_vec();
        let before = std::mem::replace(&mut state.plan, plan);
        let has_newcomer = |plan: &SfuPlan, key: &SfuKey| {
            let here = Route::Remote(key.clone());
            members
                .iter()
                .any(|(who, _)| *plan.route(who) == here && *before.route(who) != here)
        };
        // A link waiting to try again starts over when someone joins its SFU: they are likely
        // what it was waiting for.
        let (kept, left): (BTreeMap<_, _>, BTreeMap<_, _>) = std::mem::take(&mut state.links)
            .into_iter()
            .partition(|(key, link)| {
                state.plan.remotes().contains_key(key)
                    && (link.up.is_some() || !has_newcomer(&state.plan, key))
            });
        state.links = kept;
        let wanted: Vec<(SfuKey, SfuAddress)> = state
            .plan
            .remotes()
            .iter()
            .filter(|(key, _)| !state.links.contains_key(key))
            .map(|(key, sfu)| (key.clone(), sfu.clone()))
            .collect();
        for (key, sfu) in wanted {
            let id = state.number();
            let task = self.start(key.clone(), id, sfu);
            let failures = left.get(&key).map_or(0, |link| link.failures);
            state.links.insert(
                key,
                Link {
                    id,
                    up: None,
                    failures,
                    _task: task,
                },
            );
        }
        for up in state.sessions() {
            state.give_identities(up);
            state.give_keys(up, |participant| {
                *before.route(participant) == Route::Remote(up.key.clone())
            });
        }
        drop(state);
        if !left.is_empty() {
            tracing::info!(servers = ?left.keys(), "leaving media servers, or starting over with them");
        }
        // Outside the lock: leaving an SFU is the transport's own work.
        drop(left);
    }

    /// Starts the task that keeps the link to `sfu` up.
    fn start(self: &Arc<Self>, key: SfuKey, id: u64, sfu: SfuAddress) -> StopOnDrop {
        let span = tracing::info_span!("call.remote_sfu", server = %sfu.server_name);
        let (task, stop) = abortable(keep_up(
            Arc::downgrade(self),
            self.dialler.clone(),
            key,
            id,
            sfu,
        ));
        spawn(
            async move {
                // The error only says that the link was dropped.
                let _aborted = task.await;
            }
            .instrument(span),
        );
        StopOnDrop(stop)
    }

    /// Makes `session` the link's connection. `false` when the link is gone.
    fn attach(&self, key: &SfuKey, id: u64, session: Box<dyn MediaSession>) -> bool {
        let session: Arc<dyn MediaSession> = Arc::from(session);
        let mut state = self.lock();
        let ours = state.links.get(key).is_some_and(|link| link.id == id);
        if ours {
            let up = Up {
                key: key.clone(),
                connection: state.number(),
                session: Arc::clone(&session),
            };
            state.brief(&up);
            if let Some(link) = state.links.get_mut(key) {
                link.up = Some(up);
                link.failures = 0;
            }
        }
        drop(state);
        ours
    }

    /// Whether the link's connection is still up, `lasted` after it came up; takes it away when
    /// it is not.
    fn check(&self, key: &SfuKey, id: u64, recovery: &mut Recovery, lasted: Duration) -> bool {
        let mut state = self.lock();
        let Some(link) = state.links.get_mut(key).filter(|link| link.id == id) else {
            return false;
        };
        let ended = |up: &mut Up| match recovery.look(lasted, &up.session.stats().call) {
            Step::Nothing => false,
            Step::Resume => {
                up.session.resume();
                false
            }
            Step::Rebuild => true,
        };
        let lost = link.up.take_if(ended);
        if lost.is_some() {
            // It worked a moment ago, so this is news at once.
            link.failures = TRIES_BEFORE_MISSING;
        }
        let up = link.up.is_some();
        drop(state);
        drop(lost);
        up
    }

    /// Counts a try that failed, or, when the SFU answered but is `empty`, that it works.
    fn tried(&self, key: &SfuKey, id: u64, empty: bool) {
        let mut state = self.lock();
        if let Some(link) = state.links.get_mut(key).filter(|link| link.id == id) {
            link.failures = if empty {
                0
            } else {
                link.failures.saturating_add(1)
            };
        }
    }

    /// The SFUs the call should be on and is not, with who is on each.
    pub(super) fn missing(&self) -> Vec<MissingSfu> {
        let state = self.lock();
        let mut found: BTreeMap<(&str, MissingSfuReason), Vec<ParticipantId>> = BTreeMap::new();
        for (participant, sfu) in &state.members {
            let reason = match state.plan.route(participant) {
                Route::Home => continue,
                Route::Refused(Refusal::Insecure) => MissingSfuReason::Insecure,
                Route::Refused(Refusal::TooMany) => MissingSfuReason::TooMany,
                Route::Remote(key) => {
                    let missing = state.links.get(key).is_some_and(|link| {
                        link.up.is_none() && link.failures >= TRIES_BEFORE_MISSING
                    });
                    if !missing {
                        continue;
                    }
                    MissingSfuReason::Unreachable
                }
            };
            found
                .entry((&sfu.server_name, reason))
                .or_default()
                .push(participant.clone());
        }
        let missing = found
            .into_iter()
            .map(|((server_name, reason), mut participants)| {
                participants
                    .sort_by(|a, b| (&a.user_id, &a.device_id).cmp(&(&b.user_id, &b.device_id)));
                MissingSfu {
                    server_name: server_name.to_owned(),
                    reason,
                    participants,
                }
            })
            .collect();
        drop(state);
        missing
    }

    pub(super) fn place(&self, participant: &ParticipantId) -> Place {
        let state = self.lock();
        match state.plan.route(participant) {
            Route::Home => Place::Home,
            Route::Refused(_) => Place::Away,
            Route::Remote(key) => state
                .links
                .get(key)
                .and_then(|link| link.up.clone())
                .map_or(Place::Away, Place::Link),
        }
    }

    /// Whether `participant` publishes on `key`, or on our own SFU for `None`.
    pub(super) fn is_on(&self, participant: &ParticipantId, key: Option<&SfuKey>) -> bool {
        self.lock().is_on(participant, key)
    }

    /// `found` without anyone who does not publish on `key`, see [`Self::is_on`].
    pub(super) fn keep_own(
        &self,
        key: Option<&SfuKey>,
        mut found: Vec<ParticipantId>,
    ) -> Vec<ParticipantId> {
        let state = self.lock();
        found.retain(|participant| state.is_on(participant, key));
        drop(state);
        found
    }

    /// Every other SFU we are on now.
    pub(super) fn sessions(&self) -> Vec<(SfuKey, Arc<dyn MediaSession>)> {
        self.lock()
            .sessions()
            .map(|up| (up.key.clone(), Arc::clone(&up.session)))
            .collect()
    }

    /// Notes a track that came over `link`, and forgets those `participant` had over an earlier
    /// connection.
    pub(super) fn hold_track(&self, link: &Up, participant: ParticipantId, track_id: TrackId) {
        let mut state = self.lock();
        state.tracks.retain(|_, held| {
            held.participant != participant || held.connection == link.connection
        });
        state.tracks.insert(
            track_id,
            HeldTrack {
                participant,
                key: link.key.clone(),
                connection: link.connection,
            },
        );
    }

    pub(super) fn forget_tracks(&self, participant: &ParticipantId) {
        self.lock()
            .tracks
            .retain(|_, held| held.participant != *participant);
    }

    /// Whether every track held for `participant` came over the connection `link` has now.
    pub(super) fn tracks_are_live(&self, link: &Up, participant: &ParticipantId) -> bool {
        self.lock()
            .tracks
            .values()
            .filter(|held| held.participant == *participant)
            .all(|held| held.connection == link.connection)
    }

    /// The session `track_id` came over: `None` when it is not from another SFU, and
    /// `Some(None)` when it is but that connection is gone.
    #[allow(
        clippy::option_option,
        reason = "a dead track must not be looked for at home"
    )]
    pub(super) fn session_of(&self, track_id: &TrackId) -> Option<Option<Arc<dyn MediaSession>>> {
        let state = self.lock();
        let held = state.tracks.get(track_id)?;
        let up = state
            .links
            .get(&held.key)
            .and_then(|link| link.up.as_ref())
            .filter(|up| up.connection == held.connection);
        let session = up.map(|up| Arc::clone(&up.session));
        drop(state);
        Some(session)
    }

    pub(super) fn set_frame_key(&self, participant: &ParticipantId, index: u8, key: &FrameKey) {
        let mut state = self.lock();
        state
            .keys
            .retain(|stored| stored.participant != *participant || stored.index != index);
        state.keys.push(StoredKey {
            participant: participant.clone(),
            index,
            key: key.clone(),
        });
        for up in state.sessions() {
            if state.is_on(participant, Some(&up.key)) {
                install(up, participant, index, key);
            }
        }
    }

    pub(super) fn forget_frame_keys(&self, participant: &ParticipantId) {
        let mut state = self.lock();
        state
            .keys
            .retain(|stored| stored.participant != *participant);
        for up in state.sessions() {
            up.session.forget_frame_keys(participant);
        }
    }

    pub(super) fn set_identities(&self, identities: Vec<(String, ParticipantId)>) {
        let mut state = self.lock();
        state.identities = identities;
        for up in state.sessions() {
            state.give_identities(up);
        }
    }

    pub(super) fn hear_words(&self, heard: WordsHeard) {
        let mut state = self.lock();
        for up in state.sessions() {
            up.session.hear_words(Arc::clone(&heard));
        }
        state.words_heard = Some(heard);
    }

    pub(super) fn set_volume(&self, user_id: &str, gain: f32) {
        let mut state = self.lock();
        state.volumes.insert(user_id.to_owned(), gain);
        for up in state.sessions() {
            up.session.set_volume(user_id, gain);
        }
    }

    pub(super) fn set_share_volume(&self, user_id: &str, gain: f32) {
        let mut state = self.lock();
        state.share_volumes.insert(user_id.to_owned(), gain);
        for up in state.sessions() {
            up.session.set_share_volume(user_id, gain);
        }
    }

    pub(super) fn set_deafened(&self, deafened: bool) {
        let mut state = self.lock();
        state.deafened = deafened;
        for up in state.sessions() {
            up.session.set_deafened(deafened);
        }
    }

    pub(super) fn set_share_audio_heard(&self, user_id: &str, heard: bool) {
        let mut state = self.lock();
        state.shares_heard.insert(user_id.to_owned(), heard);
        for up in state.sessions() {
            up.session.set_share_audio_heard(user_id, heard);
        }
    }

    pub(super) fn set_camera_views(&self, views: Vec<(ParticipantId, CameraView)>) {
        let mut state = self.lock();
        state.camera_views = views;
        for up in state.sessions() {
            up.session.set_camera_views(state.camera_views.clone());
        }
    }
}

/// Brings one link up and keeps it up, until it is dropped.
///
/// An SFU that nobody of its own homeserver has joined yet refuses us, as `LiveKit` makes the
/// room only for them, so a failed first try is ordinary.
async fn keep_up(links: Weak<Links>, dialler: Dialler, key: SfuKey, id: u64, sfu: SfuAddress) {
    let mut wait = FIRST_RETRY;
    loop {
        match dialler.dial(&sfu).await {
            Ok(session) => {
                if !links
                    .upgrade()
                    .is_some_and(|links| links.attach(&key, id, session))
                {
                    return;
                }
                tracing::info!("joined another homeserver's media server");
                let mut lasted = Duration::ZERO;
                let mut recovery = Recovery::default();
                loop {
                    sleep(POLL).await;
                    if !links
                        .upgrade()
                        .is_some_and(|links| links.check(&key, id, &mut recovery, lasted))
                    {
                        break;
                    }
                    lasted = lasted.saturating_add(POLL);
                }
                if lasted >= LONGEST_RETRY {
                    wait = FIRST_RETRY;
                }
                tracing::warn!("lost another homeserver's media server; joining it again");
            }
            Err(error) if error.is_empty_sfu() => {
                if let Some(links) = links.upgrade() {
                    links.tried(&key, id, true);
                }
                tracing::debug!("nobody is on another homeserver's media server yet");
            }
            Err(error) => {
                if let Some(links) = links.upgrade() {
                    links.tried(&key, id, false);
                }
                tracing::warn!(
                    error = %crate::call::controls::error_chain(&error),
                    retry_in_ms = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX),
                    "could not join another homeserver's media server"
                );
            }
        }
        sleep(wait).await;
        wait = wait.saturating_mul(2).min(LONGEST_RETRY);
    }
}

/// Runs a link's task beside the call: on its tokio runtime, or the page's event loop.
fn spawn(task: impl Future<Output = ()> + MaybeSend + 'static) {
    #[cfg(not(target_arch = "wasm32"))]
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => drop(runtime.spawn(task)),
        Err(error) => {
            tracing::error!(%error, "no runtime to join another homeserver's media server on");
        }
    }
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(task);
}
