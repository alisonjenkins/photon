//! [`ClientPort`](super::ClientPort) over the real `photon-client` API.
//!
//! The `SignedIn` account, the sync service and the room-list stream stay inside this type;
//! only plain data leaves it.

use std::collections::HashMap;
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

use futures_util::StreamExt;

use photon_client::fetch_media_watched;
use photon_client::{
    CertificateProblem, Connection, CreateRoomError, EncryptionStatus, IdentityWatch, IncomingRequests, InviteError, LeaveError, ListDiff, Media, MediaSize,
    MembersError, NewRoom, OAuthSignInError, OAuthSignInRequest, PasswordCredentials,
    PasswordSignInError, PermalinkError, ProxyChoice, ProxyScheme, RecoveryKey, RecoveryRestoreError, RecoverySetupError,
    RoomListUpdates, RoomSummary, SessionMeta, SessionRestoreError, SessionWatch, SignInRefusal, SignedIn,
    StartDmError, StateStream, StoreLocation, SyncHandle, SyncStatus, TimelineError,
    TimelineHandle, TimelineSender, TypingWatch, VerificationHandle, accept_identity, accept_invite,
    carry_over_room_keys, create_room, decline_invite, event_permalink, fetch_media, leave_room, recovery,
    retire_ended_session, room_members, sign_in_with_oauth_through, sign_in_with_password_through, sign_out,
    start_dm, verification,
};
use photon_platform::{BoxFuture, SecretStore, ui_wake};

use super::latest::LatestWins;
use super::{
    AccountInfo, ClientPortError, IdentitiesUpdate, OpenedAt, OpenedRoom, OutgoingText, PasswordSignIn, SsoSignIn,
    ThreadUpdate, TimelineUpdate, TypingUpdate, VerificationCommand, VerificationUpdate, cause,
};
use crate::authorities::AuthoritySettings;
use crate::own_certificate::OwnCertificateSettings;
use crate::places::Place;
use crate::places::Places;
use crate::proxy::ProxySettings;
use crate::session_meta::SessionMetaFile;
use photon_api::accounts::AccountId;
#[cfg(not(target_arch = "wasm32"))]
use crate::store_lock::StoreLock;
use crate::store_lock::StoreLockError;
mod calls;
mod devices;
mod direct_files;
mod drafts;
mod encryption;
mod identity_reset;
mod image_packs;
mod messages;
mod profiles;
mod receipts;
mod rooms;
mod reminders;
mod scheduled;
mod saved;
mod search;
mod server_page;
mod session;
mod threads;
mod typing;

/// How long to wait for the user to finish signing in in their browser.
const SSO_TIMEOUT: std::time::Duration = std::time::Duration::from_mins(5);

/// How long opening a room waits for the first sync to bring it; a slow homeserver's first
/// sync takes seconds, and a room that is still missing after this is not coming.
#[cfg(not(target_arch = "wasm32"))]
const ROOM_SYNC_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Events asked for per scroll to the top: about a screen and a half of short messages, so one
/// request usually fills the view without a long wait.
const HISTORY_PAGE: u16 = 30;

/// Shown to the user on the homeserver's consent page.
const CLIENT_URI: &str = "https://github.com/alisonjenkins/photon";

/// What [`RealPort`] needs from the platform.
pub struct RealPortConfig {
    /// Where session secrets live. Comes from `PlatformBackends::secrets`.
    pub secrets: Arc<dyn SecretStore>,
    /// Where the client keeps its store.
    pub store: StoreLocation,
    /// Which proxy the homeserver is reached through, read at each sign-in and restore.
    pub proxy: ProxySettings,
    /// The device name shown in the user's session list.
    pub device_name: String,
    /// Where the signed-in account's [`SessionMeta`] is kept between launches. `None` (a
    /// target without a file system) means nothing is saved or restored.
    pub session_file: Option<SessionMetaFile>,
}

/// The room whose timeline is open. Replacing it drops the old handle and stops its task.
struct OpenTimeline {
    room_id: String,
    /// The event it was opened around; `None` for the live timeline.
    around: Option<String>,
    handle: TimelineHandle,
    sender: TimelineSender,
    typing: TypingWatch,
    identities: IdentityWatch,
}

impl OpenTimeline {
    /// The next batch of changes, if one waits.
    fn next(&mut self) -> Option<TimelineUpdate> {
        let diffs = self.handle.updates.try_next()?;
        Some(TimelineUpdate {
            room_id: self.room_id.clone(),
            around: self.around.clone(),
            unread_from: self.handle.unread_from.take(),
            diffs,
        })
    }

    /// Who types now, if it changed.
    fn typing(&mut self) -> Option<TypingUpdate> {
        let names = self.typing.try_latest()?;
        Some(TypingUpdate {
            room_id: self.room_id.clone(),
            names,
        })
    }
}

struct OpenThread {
    room_id: String,
    root: String,
    handle: TimelineHandle,
    sender: TimelineSender,
}

struct Live {
    signed_in: SignedIn,
    /// Where the account is kept.
    place: Place,
    watch: SessionWatch,
    sync: Arc<SyncHandle>,
    sync_status: photon_client::SyncStatusReceiver,
    /// Recovery and key backup changes, as the SDK reports them.
    encryption: photon_client::StatusWatch,
    /// Sessions that signed in to the account since this one did.
    new_devices: photon_client::NewDevicesWatch,
    rooms: Option<RoomListUpdates>,
    timeline: Option<OpenTimeline>,
    /// The room that stays open whichever other one is.
    kept_room: Option<OpenTimeline>,
    thread: Option<OpenThread>,
    /// The thread that stays open whichever room is.
    kept_thread: Option<OpenThread>,
    verification: Option<ActiveVerification>,
    incoming: IncomingRequests,
    pending: VecDeque<VerificationUpdate>,
    /// Call keys from the first sync on, for calls joined later.
    call_keys: photon_client::CallKeyInbox,
    /// Calls started and declined in any room, from the first sync on.
    call_alerts: photon_client::CallAlerts,
    /// Hands and emoji in any room's call, from the first sync on.
    call_reactions: photon_client::CallReactionWatch,
    /// Reactions to this account's messages, from the first sync on.
    reacted: photon_client::ReactedWatch,
    unread_threads: photon_client::UnreadThreadsWatch,
    /// Says when a device or an identity changed, for who is verified in a call.
    trust: photon_client::TrustWatch,
    /// What others say of files they hand straight to this account, from the first sync on.
    direct_files: photon_client::DirectFileWatch,
    /// Being removed from a room by someone else, from the first sync on.
    removed: photon_client::RemovedWatch,
    /// The newest message each room notified about, from the first sync on.
    notified: photon_client::Notified,
    /// Deletes this device's copies of messages their room no longer keeps.
    expired: photon_client::ForgetExpired,
    /// An identity reset that waits for the user to prove who asks.
    identity_reset: Option<Arc<photon_client::identity_reset::PendingReset>>,
    /// Older messages are being read into the search index.
    #[cfg(not(target_arch = "wasm32"))]
    indexing: Option<search::StopsIndexing>,
    /// The runtime the session went live on, entered again when the session is dropped.
    #[cfg(not(target_arch = "wasm32"))]
    runtime: Option<tokio::runtime::Handle>,
}

impl Live {
    /// The rooms of the thread and of the room that stay open whichever other one is.
    fn kept_rooms(&self) -> Vec<String> {
        let thread = self.kept_thread.as_ref().map(|open| &open.room_id);
        let room = self.kept_room.as_ref().map(|open| &open.room_id);
        thread.into_iter().chain(room).cloned().collect()
    }

    /// The thread at `root` in `room_id` is being read: its mark goes, and this says what sends
    /// its receipt. `None` when the thread is closed.
    fn read_thread(&self, room_id: &str, root: &str) -> Option<TimelineSender> {
        self.unread_threads.opened(room_id, root);
        [&self.thread, &self.kept_thread]
            .into_iter()
            .flatten()
            .find(|open| open.room_id == room_id && open.root == root)
            .map(|open| open.sender.clone())
    }

    /// Whether a timeline of `room_id`, or of one of its threads, hears of what is new there.
    fn follows(&self, room_id: &str) -> bool {
        let mut threads = [&self.thread, &self.kept_thread].into_iter().flatten();
        self.timelines_of(room_id).next().is_some() || threads.any(|open| open.room_id == room_id)
    }

    /// The timelines of `room_id`: the open one first, then the kept one.
    fn timelines_of(&self, room_id: &str) -> impl Iterator<Item = &OpenTimeline> {
        [&self.timeline, &self.kept_room]
            .into_iter()
            .flatten()
            .filter(move |open| open.room_id == room_id)
    }
}

/// An account that is not in use, kept as it was. Its client stays: a second one on the same
/// store would harm its keys. Its watch still saves a token that a last request refreshed.
struct SetAside {
    /// Its sync, while the user wants to hear what is new for it.
    following: Option<Following>,
    signed_in: SignedIn,
    watch: SessionWatch,
    /// As [`Live::runtime`].
    #[cfg(not(target_arch = "wasm32"))]
    runtime: Option<tokio::runtime::Handle>,
}

/// The sync of an account that is not in use.
struct Following {
    sync: Arc<SyncHandle>,
    news: photon_client::AccountNewsWatch,
}

struct Inner {
    config: RealPortConfig,
    places: Places,
    live: Mutex<Option<Live>>,
    /// The accounts that were in use since the start and are not now.
    set_aside: Mutex<HashMap<AccountId, SetAside>>,
    /// Held while an account's client is opened or changes hands, so that no store ever gets a
    /// second one.
    opening: futures_util::lock::Mutex<()>,
    /// Which `open_room` call is the newest: rooms open at very different speeds, and only
    /// the newest may install its timeline.
    room_opens: LatestWins,
    /// The same for `open_thread`; closing the thread, or opening a room, cancels it.
    thread_opens: LatestWins,
    /// Whether a room is opened with the replies in its threads among its messages.
    replies_in_rooms: AtomicBool,
    /// Declared last, so it is dropped after the session it guards.
    #[cfg(not(target_arch = "wasm32"))]
    _store_lock: StoreLock,
}

/// The real client behind [`ClientPort`](super::ClientPort). Cheap to clone; clones share one session.
#[derive(Clone)]
pub struct RealPort {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for RealPort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RealPort").finish_non_exhaustive()
    }
}

impl RealPort {
    /// The real client over `config`, holding its store's lock for as long as it lives, so
    /// no second Photon opens the same store.
    ///
    /// # Errors
    /// [`StoreLockError::AlreadyRunning`] when another Photon holds the store;
    /// [`StoreLockError::Lock`] when the lock cannot be taken.
    #[cfg_attr(
        target_arch = "wasm32",
        allow(
            clippy::unnecessary_wraps,
            reason = "the browser's store has no lock, so only the native body can fail"
        )
    )]
    pub fn new(config: RealPortConfig) -> Result<Self, StoreLockError> {
        #[cfg(not(target_arch = "wasm32"))]
        let store_lock = StoreLock::acquire(&config.store)?;
        let places = Places::new(
            Arc::clone(&config.secrets),
            config.store.clone(),
            config.session_file.clone(),
        );
        Ok(Self {
            inner: Arc::new(Inner {
                config,
                places,
                live: Mutex::new(None),
                set_aside: Mutex::default(),
                opening: futures_util::lock::Mutex::default(),
                room_opens: LatestWins::default(),
                thread_opens: LatestWins::default(),
                replies_in_rooms: AtomicBool::new(false),
                #[cfg(not(target_arch = "wasm32"))]
                _store_lock: store_lock,
            }),
        })
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        let live = self
            .live
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let runtime = live.as_ref().and_then(|live| live.runtime.clone());
            drop_in_runtime(live, runtime.as_ref());
            let set_aside = self
                .set_aside
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner);
            for (_, account) in set_aside.drain() {
                let runtime = account.runtime.clone();
                drop_in_runtime(account, runtime.as_ref());
            }
        }
        #[cfg(target_arch = "wasm32")]
        drop(live);
    }
}

/// Why a live session stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// The user signed out: the device and everything on it go.
    SignOut,
    /// The homeserver ended the session: its room keys are kept for the next sign-in.
    EndedByServer,
}

/// Stop `live`'s sync and drop every other handle on its client but the watch on its tokens,
/// which a request that is still running may refresh.
async fn stop_live(live: Live) -> (SignedIn, SessionWatch, Place) {
    let Live {
        signed_in,
        place,
        watch,
        sync,
        sync_status,
        encryption,
        new_devices,
        rooms,
        timeline,
        kept_room,
        thread,
        kept_thread,
        verification,
        incoming,
        pending,
        call_keys: _,
        direct_files: _,
        call_alerts,
        call_reactions,
        reacted,
        unread_threads,
        trust,
        removed,
        notified: _,
        expired,
        identity_reset,
        #[cfg(not(target_arch = "wasm32"))]
        indexing,
        #[cfg(not(target_arch = "wasm32"))]
            runtime: _,
    } = live;
    drop((
        expired,
        identity_reset,
        sync_status,
        encryption,
        new_devices,
        rooms,
        timeline,
        kept_room,
        thread,
        kept_thread,
        verification,
        incoming,
        pending,
        call_alerts,
        call_reactions,
        (reacted, unread_threads),
        trust,
        removed,
    ));
    #[cfg(not(target_arch = "wasm32"))]
    drop(indexing);
    sync.stop().await;
    drop(sync);
    (signed_in, watch, place)
}

/// Stop `live`, sign out, and clear the saved session file. Every other handle on the client is
/// dropped first: `sign_out` wipes the store and needs the client gone.
async fn end_live(live: Live, ending: Ending) -> Result<(), ClientPortError> {
    let (signed_in, watch, place) = stop_live(live).await;
    drop(watch);
    let secrets = &*place.secrets;
    let store = &place.store;
    let signed_out = match ending {
        Ending::SignOut => sign_out(signed_in, secrets, store).await,
        Ending::EndedByServer => retire_ended_session(signed_in, secrets, store).await,
    }
    .map_err(|error| ClientPortError::Failed {
        operation: "Signing out",
        source: cause(&error),
    });
    let file_cleared = place.session_file.as_ref().map_or(Ok(()), |file| {
        file.clear().map_err(|error| ClientPortError::Failed {
            operation: "Clearing the saved session",
            source: cause(&error),
        })
    });
    match (signed_out, file_cleared) {
        (Err(error), file) => {
            if let Err(file_error) = file {
                tracing::warn!(error = %file_error, cause = ?std::error::Error::source(&file_error), "saved session file not cleared either");
            }
            Err(error)
        }
        (Ok(()), file) => file,
    }
}

/// Drop `value` inside `runtime`'s context. The store's connection pool hands each connection
/// to a tokio blocking thread when dropped, and panics outside a runtime; the last session
/// handle can be dropped on Bevy's main thread at exit, after the runtime has stopped. A
/// stopped runtime declines the hand-off without panicking.
#[cfg(not(target_arch = "wasm32"))]
fn drop_in_runtime<T>(value: T, runtime: Option<&tokio::runtime::Handle>) {
    let _context = runtime.map(tokio::runtime::Handle::enter);
    drop(value);
}

impl Inner {
    /// How the homeserver is reached, as chosen now.
    ///
    /// # Errors
    /// [`ClientPortError::Proxy`] when the choice cannot be used, so the caller sends nothing.
    async fn connection(&self) -> Result<Connection, ClientPortError> {
        let settings = &self.config.proxy;
        let proxy = settings
            .choice(&*self.config.secrets)
            .await
            .map_err(|error| ClientPortError::Proxy {
                reason: error.to_string(),
                source: cause(&error),
            })?;
        let authorities = AuthoritySettings::beside(settings.clone())
            .read()
            .map_err(|error| ClientPortError::Proxy {
                reason: error.to_string(),
                source: cause(&error),
            })?;
        let own_certificate = OwnCertificateSettings::beside(settings.clone())
            .certificate(&*self.config.secrets)
            .await
            .map_err(|error| ClientPortError::Proxy {
                reason: error.to_string(),
                source: cause(&error),
            })?;
        Ok(Connection {
            proxy,
            authorities,
            own_certificate,
        })
    }

    fn live(&self) -> std::sync::MutexGuard<'_, Option<Live>> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_aside(&self) -> std::sync::MutexGuard<'_, HashMap<AccountId, SetAside>> {
        self.set_aside
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn take_set_aside(&self, id: AccountId) -> Option<SetAside> {
        self.set_aside().remove(&id)
    }

    /// The syncs of the accounts that are not in use.
    fn other_syncs(&self) -> Vec<Arc<SyncHandle>> {
        self.set_aside()
            .values()
            .filter_map(|account| Some(Arc::clone(&account.following.as_ref()?.sync)))
            .collect()
    }

    /// Have the account at `place`, which is not in use, sync and say what is new. The caller
    /// holds [`Self::opening`].
    async fn follow(&self, place: Place) -> Result<(), ClientPortError> {
        let id = place.id;
        let open = self
            .set_aside()
            .get(&id)
            .map(|account| (account.signed_in.clone(), account.following.is_some()));
        let signed_in = match open {
            Some((_, true)) => return Ok(()),
            Some((signed_in, false)) => signed_in,
            None => self.open_aside(place).await?,
        };
        let news = photon_client::AccountNewsWatch::start(&signed_in.client).await;
        let sync = SyncHandle::new(signed_in.client.clone(), &signed_in.session_id)
            .await
            .map_err(|source| ClientPortError::Failed {
                operation: "Starting sync",
                source: cause(&source),
            })?;
        sync.start().await;
        let sync = Arc::new(sync);
        if let Some(account) = self.set_aside().get_mut(&id) {
            account.following = Some(Following { sync, news });
        }
        Ok(())
    }

    /// Open the client of the account at `place`, which was not in use since the start, and
    /// keep it set aside.
    async fn open_aside(&self, place: Place) -> Result<SignedIn, ClientPortError> {
        let meta = saved_meta(place.session_file.as_ref())?;
        let connection = self.connection().await?;
        let signed_in =
            SignedIn::restore_through(&connection, meta, &*place.secrets, &place.store)
                .await
                .map_err(|error| over(&connection, &error, map_restore(&error)))?;
        // As in `go_live`: before anything talks to the homeserver.
        let watch = SessionWatch::start(&signed_in, Arc::clone(&place.secrets));
        let account = SetAside {
            following: None,
            signed_in: signed_in.clone(),
            watch,
            #[cfg(not(target_arch = "wasm32"))]
            runtime: tokio::runtime::Handle::try_current().ok(),
        };
        self.set_aside().insert(place.id, account);
        Ok(signed_in)
    }

    /// Follow `handle`, a flow we started, as the running verification.
    fn track_verification(&self, handle: VerificationHandle, other_user_id: String, is_self: bool) {
        if let Some(live) = self.live().as_mut() {
            live.pending.push_back(VerificationUpdate::Began {
                other_user_id,
                we_started: true,
                is_self,
            });
            live.verification = Some(ActiveVerification {
                states: handle.states(),
                handle,
            });
        }
    }

    /// The signed-in account, cloned out so a future can use it without the lock.
    fn signed_in(&self) -> Result<SignedIn, ClientPortError> {
        self.live()
            .as_ref()
            .map(|live| live.signed_in.clone())
            .ok_or(ClientPortError::NotSignedIn)
    }

    /// Give a fresh sign-in the room keys of this account's session the homeserver ended, if
    /// one was kept. Before sync starts, so the first timelines already decrypt with them.
    async fn carry_over(&self, signed_in: &SignedIn, place: &Place) {
        carry_over_room_keys(signed_in, &*place.secrets, &place.store).await;
    }

    /// Start syncing for `signed_in`, kept at `place`, and keep it as the live session.
    async fn go_live(
        self: &Arc<Self>,
        signed_in: SignedIn,
        place: Place,
    ) -> Result<AccountInfo, ClientPortError> {
        if let Some(file) = &place.session_file
            && let Err(error) = file.save(&signed_in.session.meta)
        {
            // Signed in, but the next launch will ask for the password again.
            tracing::warn!(%error, cause = ?std::error::Error::source(&error), "session not saved");
        }
        // Beside the first account's file, for the sign-in form to suggest.
        if let Some(file) = &self.config.session_file
            && let Err(error) = file.remember_homeserver(&signed_in.session.meta.homeserver)
        {
            tracing::warn!(%error, cause = ?std::error::Error::source(&error), "homeserver not remembered");
        }
        // Before anything talks to the homeserver. A restored access token has often expired,
        // so the first request refreshes it, and the homeserver rotates the refresh token with
        // it. A refresh nobody is subscribed to yet is never saved, and the next launch then
        // presents the old refresh token, which ends the session (`invalid_grant`).
        let watch = SessionWatch::start(&signed_in, Arc::clone(&place.secrets));
        self.sync(signed_in, watch, place).await
    }

    /// Start syncing for `signed_in`, whose tokens `watch` keeps.
    async fn sync(
        self: &Arc<Self>,
        signed_in: SignedIn,
        watch: SessionWatch,
        place: Place,
    ) -> Result<AccountInfo, ClientPortError> {
        if let Err(error) = self.places.remember(&place) {
            // The next start uses the account that was used before.
            tracing::warn!(%error, "the account in use not remembered");
        }
        let info = AccountInfo {
            user_id: signed_in.session.meta.user_id.clone(),
            session_id: signed_in.session_id.clone(),
        };
        // Before the first sync: a peer can send its key in that sync, before any call is open.
        let call_keys = photon_client::CallKeyInbox::start(&signed_in.client);
        let call_alerts = photon_client::CallAlerts::start(&signed_in.client);
        let call_reactions = photon_client::CallReactionWatch::start(&signed_in.client);
        let reacted = photon_client::ReactedWatch::start(&signed_in.client, &signed_in.push_rules);
        let unread_threads = photon_client::UnreadThreadsWatch::start(&signed_in.client);
        let trust = photon_client::TrustWatch::start(&signed_in.client);
        let direct_files = photon_client::DirectFileWatch::start(&signed_in.client);
        let removed = photon_client::RemovedWatch::start(&signed_in.client);
        let notified = photon_client::Notified::start(&signed_in.client).await;
        let sync = SyncHandle::new(signed_in.client.clone(), &signed_in.session_id)
            .await
            .map_err(|source| ClientPortError::Failed {
                operation: "Starting sync",
                source: cause(&source),
            })?;
        sync.start().await;
        let mut sync_status = sync.status_receiver();
        // The first poll reports where sync stands now, not only later changes.
        sync_status.mark_changed();
        let incoming = verification::incoming_requests(&signed_in.client, &signed_in.session_id);
        let encryption =
            photon_client::StatusWatch::start(&signed_in.client, &signed_in.session_id);
        let new_devices =
            photon_client::NewDevicesWatch::start(&signed_in.client, &signed_in.session_id);
        let inner = Arc::downgrade(self);
        let expired = photon_client::ForgetExpired::start(signed_in.clone(), move |room| {
            let inner = inner.upgrade();
            let live = inner.as_ref().map(|inner| inner.live());
            live.is_some_and(|live| live.as_ref().is_some_and(|live| live.follows(room.as_str())))
        });
        // An open still running for an earlier session must not install into this one.
        self.room_opens.cancel();
        self.thread_opens.cancel();
        *self.live() = Some(Live {
            signed_in,
            place,
            watch,
            sync: Arc::new(sync),
            sync_status,
            identity_reset: None,
            encryption,
            new_devices,
            rooms: None,
            verification: None,
            incoming,
            pending: VecDeque::new(),
            timeline: None,
            kept_room: None,
            thread: None,
            kept_thread: None,
            call_keys,
            direct_files,
            call_alerts,
            call_reactions,
            reacted,
            unread_threads,
            trust,
            removed,
            notified,
            expired,
            #[cfg(not(target_arch = "wasm32"))]
            indexing: None,
            #[cfg(not(target_arch = "wasm32"))]
            runtime: tokio::runtime::Handle::try_current().ok(),
        });
        Ok(info)
    }
}

/// The saved session, or why there is none.
fn saved_meta(file: Option<&SessionMetaFile>) -> Result<SessionMeta, ClientPortError> {
    let file = file.ok_or(ClientPortError::NoSavedSession)?;
    file.load()
        .map_err(|error| ClientPortError::Failed {
            operation: "Reading the saved session",
            source: cause(&error),
        })?
        .ok_or(ClientPortError::NoSavedSession)
}

/// Say more of a failure to reach the homeserver, `shown`, which `error` caused.
///
/// A certificate that is not trusted is named. So is the proxy: with one chosen, it is as likely
/// the cause, and it alone knows whether the homeserver answers.
fn over(
    connection: &Connection,
    error: &(dyn std::error::Error + 'static),
    shown: ClientPortError,
) -> ClientPortError {
    let proxy = &connection.proxy;
    // An `https://` proxy has a certificate of its own, and the error does not say whose it was.
    let whose_is_known = !matches!(
        proxy,
        ProxyChoice::Through(address) if address.scheme() == ProxyScheme::Https
    );
    let problem = CertificateProblem::behind(error).filter(|_| whose_is_known);
    if problem.is_none() && !matches!(proxy, ProxyChoice::Through(_)) {
        return shown;
    }
    let (homeserver, source) = match shown {
        ClientPortError::Homeserver { homeserver, source }
        | ClientPortError::SignInRefused {
            homeserver,
            refusal: SignInRefusal::NoConnection,
            source,
        } => (homeserver, source),
        // The homeserver answered.
        shown => return shown,
    };
    match problem {
        Some(problem) => ClientPortError::HomeserverCertificate {
            homeserver,
            problem,
            source,
        },
        None => ClientPortError::HomeserverThroughProxy {
            homeserver,
            proxy: proxy.to_string(),
            source,
        },
    }
}

fn map_sso(error: &OAuthSignInError) -> ClientPortError {
    match error {
        OAuthSignInError::Unsupported => ClientPortError::SsoUnavailable,
        OAuthSignInError::OpenBrowser { .. } | OAuthSignInError::PopupBlocked => {
            ClientPortError::BrowserNotOpened
        }
        OAuthSignInError::WindowClosed => ClientPortError::SsoCancelled,
        OAuthSignInError::Timeout { .. } => ClientPortError::SsoTimedOut,
        OAuthSignInError::Client { homeserver, .. }
        | OAuthSignInError::Authorize { homeserver, .. }
        | OAuthSignInError::Finish { homeserver, .. } => {
            not_signed_in(homeserver, error.refusal(), error)
        }
        OAuthSignInError::Save { .. } => ClientPortError::SecretStore {
            source: cause(error),
        },
        _ => ClientPortError::Failed {
            operation: "Signing in with single sign-on",
            source: cause(error),
        },
    }
}

fn map_sign_in(error: &PasswordSignInError) -> ClientPortError {
    match error {
        PasswordSignInError::Rejected { .. } => ClientPortError::BadCredentials,
        PasswordSignInError::Client { homeserver, .. }
        | PasswordSignInError::Login { homeserver, .. }
        | PasswordSignInError::NotOffered { homeserver, .. }
        | PasswordSignInError::Slow { homeserver, .. } => {
            not_signed_in(homeserver, error.refusal(), error)
        }
        PasswordSignInError::Save { .. } => ClientPortError::SecretStore {
            source: cause(error),
        },
        PasswordSignInError::Passphrase { .. } => ClientPortError::Failed {
            operation: "Signing in",
            source: cause(error),
        },
    }
}

/// `homeserver` did not sign the user in, because of `refusal` when that much is known.
fn not_signed_in(
    homeserver: &str,
    refusal: Option<SignInRefusal>,
    error: &(dyn std::error::Error + 'static),
) -> ClientPortError {
    let homeserver = homeserver.to_owned();
    let source = cause(error);
    match refusal {
        Some(refusal) => ClientPortError::SignInRefused {
            homeserver,
            refusal,
            source,
        },
        None => ClientPortError::Homeserver { homeserver, source },
    }
}

fn map_restore(error: &SessionRestoreError) -> ClientPortError {
    match error {
        SessionRestoreError::SecretMissing { .. } => ClientPortError::NoSavedSession,
        SessionRestoreError::Store { .. } => ClientPortError::SecretStore {
            source: cause(error),
        },
        _ => ClientPortError::Failed {
            operation: "Restoring the session",
            source: cause(error),
        },
    }
}

/// The senders of everything open in `room_id`: the room itself first, then its threads.
fn senders_in(live: Option<&Live>, room_id: &str) -> Result<Vec<TimelineSender>, ClientPortError> {
    let live = live.ok_or(ClientPortError::NotSignedIn)?;
    let rooms = live.timelines_of(room_id).map(|open| open.sender.clone());
    let threads = [&live.thread, &live.kept_thread]
        .into_iter()
        .flatten()
        .filter(|open| open.room_id == room_id)
        .map(|open| open.sender.clone());
    let senders: Vec<_> = rooms.chain(threads).collect();
    if senders.is_empty() {
        return Err(ClientPortError::UnknownRoom {
            room_id: room_id.to_owned(),
        });
    }
    Ok(senders)
}

/// The sender of `room_id`'s own timeline, the live one where the room is open twice.
fn room_sender(live: Option<&Live>, room_id: &str) -> Result<TimelineSender, ClientPortError> {
    let live = live.ok_or(ClientPortError::NotSignedIn)?;
    let newest = live.timelines_of(room_id).find(|open| open.around.is_none());
    newest
        .or_else(|| live.timelines_of(room_id).next())
        .map(|open| open.sender.clone())
        .ok_or_else(|| ClientPortError::UnknownRoom {
            room_id: room_id.to_owned(),
        })
}

/// A sender of `room_id`, for what the room's queue does, which they share.
fn any_sender(live: Option<&Live>, room_id: &str) -> Result<TimelineSender, ClientPortError> {
    let first = senders_in(live, room_id)?.into_iter().next();
    first.ok_or(ClientPortError::NotSignedIn)
}

/// The sender whose timeline has the message `event_id`, as the SDK changes only what is in
/// the timeline it is asked through, and a room's own leaves out the replies in threads. The
/// first one when none has it.
async fn sender_with(
    senders: Vec<TimelineSender>,
    event_id: &str,
) -> Result<TimelineSender, ClientPortError> {
    for sender in &senders {
        if sender.has(event_id).await {
            return Ok(sender.clone());
        }
    }
    senders.into_iter().next().ok_or(ClientPortError::NotSignedIn)
}

/// The sender for a message to `room_id`, or to its thread at `thread_root`, which must be the
/// open one or the kept one: a thread timeline's sender is what puts a message in the thread.
fn live_sender(
    live: Option<&Live>,
    room_id: &str,
    thread_root: Option<&str>,
) -> Result<TimelineSender, ClientPortError> {
    let live = live.ok_or(ClientPortError::NotSignedIn)?;
    thread_root.map_or_else(
        || room_sender(Some(live), room_id),
        |root| {
            [&live.thread, &live.kept_thread]
                .into_iter()
                .flatten()
                .find(|open| open.room_id == room_id && open.root == root)
                .map(|open| open.sender.clone())
                .ok_or(ClientPortError::Failed {
                    operation: "Replying in the thread",
                    source: Box::new(super::Cause("that thread is not open".to_owned())),
                })
        },
    )
}

/// The verification in progress and the stream of its states.
struct ActiveVerification {
    handle: VerificationHandle,
    states: StateStream,
}

fn map_timeline(operation: &'static str, room_id: &str, error: &TimelineError) -> ClientPortError {
    match error {
        TimelineError::InvalidRoomId { .. } | TimelineError::UnknownRoom { .. } => {
            ClientPortError::UnknownRoom {
                room_id: room_id.to_owned(),
            }
        }
        TimelineError::EditsLeft { .. } => ClientPortError::EditsLeft,
        _ => ClientPortError::Failed {
            operation,
            source: cause(error),
        },
    }
}

fn map_invite(operation: &'static str, error: InviteError) -> ClientPortError {
    match error {
        InviteError::InvalidRoomId { room_id, .. } | InviteError::UnknownRoom { room_id } => {
            ClientPortError::UnknownRoom { room_id }
        }
        InviteError::Request { .. } => ClientPortError::Failed {
            operation,
            source: cause(&error),
        },
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use futures_util::FutureExt as _;
    use crate::client_port::SessionPort as _;
    use super::*;
    use photon_client::AuthKind;

    fn meta() -> SessionMeta {
        SessionMeta {
            user_id: "@a:example.org".to_owned(),
            device_id: "D".to_owned(),
            homeserver: "https://example.org".to_owned(),
            auth_kind: AuthKind::Password,
            oauth_client_id: None,
        }
    }

    fn port_over(store: &std::path::Path) -> Result<RealPort, StoreLockError> {
        RealPort::new(RealPortConfig {
            secrets: Arc::new(photon_platform::fake::FakeSecretStore::default()),
            store: store.to_path_buf(),
            proxy: ProxySettings::system(),
            device_name: "Photon".to_owned(),
            session_file: None,
        })
    }

    #[test]
    fn a_second_port_over_the_same_store_is_refused_until_the_first_is_gone() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = dir.path().join("store");
        let first = port_over(&store).expect("the first port");

        let second = port_over(&store);
        assert!(
            matches!(second, Err(StoreLockError::AlreadyRunning { .. })),
            "a second port opened the same store: {second:?}"
        );

        drop(first);
        assert!(port_over(&store).is_ok(), "the store stayed locked");
    }

    #[test]
    fn a_restore_waits_while_another_account_is_opened() {
        let dir = tempfile::tempdir().expect("temp dir");
        let port = port_over(&dir.path().join("store")).expect("the port");
        let opening = port.inner.opening.try_lock().expect("nothing is opened");
        let mut restoring = port.restore_session();

        assert!(
            (&mut restoring).now_or_never().is_none(),
            "it could open a store that is being opened"
        );

        drop(opening);
        let restored = restoring.now_or_never().expect("there is nothing to restore");
        assert!(matches!(restored, Err(ClientPortError::NoSavedSession)));
    }

    /// Hands work to a blocking thread when dropped, as the store's connection pool does.
    struct HandsOffOnDrop;

    impl Drop for HandsOffOnDrop {
        fn drop(&mut self) {
            drop(tokio::task::spawn_blocking(|| {}));
        }
    }

    #[test]
    fn a_session_dropped_after_its_runtime_stopped_does_not_panic() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .build()
            .expect("runtime");
        let handle = runtime.handle().clone();
        runtime.shutdown_background();

        drop_in_runtime(HandsOffOnDrop, Some(&handle));
    }

    #[test]
    fn no_file_or_an_empty_file_means_no_saved_session() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = SessionMetaFile::new(dir.path().join("session.json"));
        assert!(matches!(
            saved_meta(None),
            Err(ClientPortError::NoSavedSession)
        ));
        assert!(matches!(
            saved_meta(Some(&file)),
            Err(ClientPortError::NoSavedSession)
        ));
    }

    #[test]
    fn a_saved_session_is_the_one_restored() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = SessionMetaFile::new(dir.path().join("session.json"));
        file.save(&meta()).expect("save");
        assert_eq!(saved_meta(Some(&file)).expect("saved"), meta());
    }

    #[test]
    fn a_damaged_file_is_reported_not_treated_as_signed_out() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = SessionMetaFile::new(dir.path().join("session.json"));
        std::fs::write(file.path(), "garbage").expect("write");
        assert!(matches!(
            saved_meta(Some(&file)),
            Err(ClientPortError::Failed { .. })
        ));
    }

    #[test]
    fn a_server_not_reached_through_a_proxy_puts_the_proxy_in_question() {
        let address = photon_client::ProxyAddress::parse("socks5h://127.0.0.1:9050");
        let proxy = Connection::from(ProxyChoice::Through(address.expect("an address")));
        let direct = Connection::default();
        let refused_there = std::io::Error::other("refused");
        let refused = |refusal| {
            not_signed_in(
                "example.org",
                Some(refusal),
                &std::io::Error::other("refused"),
            )
        };
        assert!(matches!(
            over(&proxy, &refused_there, refused(SignInRefusal::NoConnection)),
            ClientPortError::HomeserverThroughProxy { .. }
        ));
        assert!(matches!(
            over(&direct, &refused_there, refused(SignInRefusal::NoConnection)),
            ClientPortError::SignInRefused { .. }
        ));
        assert!(
            matches!(
                over(&proxy, &refused_there, refused(SignInRefusal::AccountLocked)),
                ClientPortError::SignInRefused { .. }
            ),
            "the server answered, so the proxy works"
        );
    }

    #[test]
    fn a_blocked_sign_in_pop_up_says_the_browser_did_not_open_it() {
        assert!(matches!(
            map_sso(&OAuthSignInError::PopupBlocked),
            ClientPortError::BrowserNotOpened
        ));
    }

    #[test]
    fn closing_the_sign_in_pop_up_cancels_the_sign_in() {
        assert!(matches!(
            map_sso(&OAuthSignInError::WindowClosed),
            ClientPortError::SsoCancelled
        ));
    }

    #[test]
    fn single_sign_on_with_no_page_window_is_a_typed_not_available() {
        assert!(matches!(
            map_sso(&OAuthSignInError::Unsupported),
            ClientPortError::SsoUnavailable
        ));
        assert!(
            ClientPortError::SsoUnavailable
                .to_string()
                .contains("not available in this build")
        );
    }
}
