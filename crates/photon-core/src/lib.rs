#![recursion_limit = "256"]
//! The headless Photon core (spec 016): implements the `photon-api` contracts.
//!
//! GUIs never depend on this crate; each GUI's binary is the one place that names [`Core`]
//! and hands it to the GUI generically. This is the skeleton: one struct that is a
//! `PhotonCore`, which each migration step fills in.

pub mod avatars;
pub mod call;
mod calls;
pub mod client_port;
pub mod download_name;
mod drafts;
pub mod emoji;
mod encryption;
mod events;
pub mod file_uri;
pub mod keymap;
pub mod links;
pub mod media;
mod mentions;
mod navigation;
pub mod network;
pub mod notifications;
#[cfg(target_os = "linux")]
pub mod obs;
pub mod passphrase;
pub mod paths;
pub mod picture;
mod presence;
pub mod present;
pub mod profile;
pub mod profile_book;
mod profiles;
mod members;
pub mod rail;
pub mod recent_emoji;
pub mod replies;
pub mod room_label;
pub mod room_panel;
pub mod room_step;
pub mod room_switcher;
mod rooms;
pub mod runtime;
pub mod saved_file;
mod session;
pub mod session_meta;
pub mod settings;
pub mod sign_out;
pub mod sounds;
pub mod store_lock;
pub mod strings;
pub mod sync;
pub mod thread;
pub mod timeline;
mod typing;
mod unread;
mod vault;
pub mod verify_user;
pub mod watch_calm;

use std::sync::Arc;
use std::time::Duration;

use crate::call::controls::CallControlRequest;
pub use calls::{CallShared, CallSpawn, next_share_audio, vm_of};
use drafts::DraftStore;
use encryption::EncryptionShared;
use events::Events;
use futures_util::future::{AbortHandle, Abortable};
use mentions::{Caret, MentionsShared};
use photon_api::calls::{
    Call, CallApi, CallFailure, CallPrefs, CallVm, DeviceKind, Idle, JoinFailed, Joined,
};
use photon_api::drafts::{
    DraftAttachment, DraftEdit, DraftError, DraftVm, DraftsApi, MentionPick, MentionSpan,
    MentionTarget, MentionsVm, OutgoingDraft, ReplyVm,
};
use photon_api::events::{Event, EventSink, EventsApi};
use photon_api::emoji::{EmojiApi, EmojiVm};
use photon_api::keymap::KeymapApi;
use photon_api::links::{LinkGo, LinksApi, PermalinkFailed};
use photon_api::members::{MembersApi, MembersVm};
use photon_api::profiles::{
    MyPresenceVm, PresenceChoice, ProfileCardVm, ProfileEdit, ProfileSaveFailure, ProfilesApi,
};
use photon_api::rooms::Membership;
use photon_api::sealed::Sealed;
use photon_api::session::{
    BoxFuture, PasswordSignIn, Session, SessionApi, SessionPoll, SessionSlot, SessionState,
    SessionVm, SignInFailed, SignOutStep, SignOutVm, SignedIn, SignedOut, SignedOutAgain,
    SsoSignIn,
};
use photon_api::settings::{Edit, SettingsApi, SettingsEditError, SettingsVm};
use photon_api::share::ShareApi;
use photon_api::sounds::SoundsApi;
use photon_api::strings::{MessageId, StringsApi};
use photon_api::{DraftId, EventId, Millis, Observable, RoomId, UserId, Volume};
use rooms::RoomsShared;
#[cfg(feature = "fake")]
pub use rooms::row_of;
use session::SessionShared;
use settings::SettingsService;
use settings::sections::account as account_page;
use settings::sections::account::AccountPage;
use settings::sections::calls as calls_page;
use settings::sections::calls::CallsPage;
use settings::sections::sounds as sounds_page;
use settings::sections::telemetry as telemetry_page;
use tracing::Instrument;
use vault::VaultShared;

use crate::client_port::{CallsPort, ClientPortError, ProfilesPort, RoomsPort, SessionPort};

/// The pages whose values the core itself reads: whether notices and sounds go out.
fn register_core_pages(settings: &SettingsService) {
    settings.register::<settings::sections::notifications::NotificationPrefs>();
    settings.register::<settings::sections::sounds::SoundPrefs>();
    settings.show(telemetry_page::page(None));
}

/// Ask the UI for a frame. The `fn()` every `Observable` of the core is built with:
/// `photon-api` cannot name `elementium_platform::ui_wake` itself.
pub fn request_ui_wake() {
    elementium_platform::ui_wake::request();
}

/// The core over a back-end `P` (the client port, in later steps).
#[derive(Debug)]
pub struct Core<P> {
    port: P,
    settings: Arc<SettingsService>,
    session: Arc<SessionShared>,
    calls: Arc<CallShared>,
    watch: watch_calm::WatchShared,
    encryption: Arc<EncryptionShared>,
    vault: Arc<VaultShared>,
    timeline: Arc<timeline::TimelineShared>,
    thread: Arc<thread::ThreadShared>,
    media: media::MediaShared,
    rooms: Arc<RoomsShared>,
    sync: Arc<sync::SyncShared>,
    drafts: DraftStore,
    emoji: emoji::EmojiShared,
    replies: replies::ReplyStore,
    typing: typing::TypingNotice,
    mentions: Arc<MentionsShared>,
    profiles: Arc<profiles::ProfilesShared>,
    members: Arc<members::MembersShared>,
    presence: Arc<presence::PresenceShared>,
    events: Arc<Events>,
    account: Arc<AccountPage>,
    calls_page: Arc<CallsPage>,
    sign_out: Arc<sign_out::SignOutShared>,
    keymap: Arc<keymap::KeymapShared>,
    #[cfg(target_os = "linux")]
    obs_page: Arc<settings::sections::obs::ObsPage>,
}

impl<P> Core<P> {
    /// The core, and the one signed-out session a GUI starts from.
    #[must_use]
    pub fn new(port: P) -> (Self, Session<SignedOut>) {
        let settings = Arc::new(SettingsService::in_memory(request_ui_wake));
        register_core_pages(&settings);
        let events = Arc::new(Events::new(Arc::clone(&settings)));
        let account = Arc::new(AccountPage::new(Arc::clone(&settings)));
        let calls_page = Arc::new(CallsPage::new(Arc::clone(&settings)));
        let sign_out = Arc::new(sign_out::SignOutShared::new());
        let keymap = Arc::new(keymap::KeymapShared::new(
            keymap::platform_style(),
            Arc::clone(&settings),
        ));
        #[cfg(target_os = "linux")]
        let obs_page = Arc::new(settings::sections::obs::ObsPage::new(Arc::clone(&settings)));
        let calls = Arc::new(CallShared::with_events(
            Arc::clone(&events),
            Some(Arc::clone(&calls_page)),
        ));
        #[cfg(target_os = "linux")]
        obs_page.use_calls(Arc::clone(&calls));
        let core = Self {
            port,
            settings,
            session: Arc::new(SessionShared::new(
                Arc::clone(&events),
                Arc::clone(&account),
                Arc::clone(&sign_out),
            )),
            calls,
            encryption: Arc::new(EncryptionShared::new(
                Arc::clone(&account),
                Arc::clone(&sign_out),
            )),
            watch: watch_calm::WatchShared::default(),
            sign_out,
            vault: Arc::new(VaultShared::new()),
            timeline: Arc::new(timeline::TimelineShared::new()),
            thread: Arc::new(thread::ThreadShared::new()),
            media: media::MediaShared::default(),
            rooms: Arc::new(RoomsShared::new()),
            sync: Arc::new(sync::SyncShared::new()),
            drafts: DraftStore::default(),
            emoji: emoji::EmojiShared::default(),
            replies: replies::ReplyStore::default(),
            typing: typing::TypingNotice::default(),
            mentions: Arc::new(MentionsShared::new()),
            profiles: Arc::new(profiles::ProfilesShared::new()),
            members: Arc::new(members::MembersShared::new()),
            presence: Arc::new(presence::PresenceShared::new()),
            events,
            account,
            calls_page,
            keymap,
            #[cfg(target_os = "linux")]
            obs_page,
        };
        (core, Session::signed_out())
    }

    /// The core with its recent emoji kept in `file` between launches, read from it now,
    /// instead of only in memory.
    #[must_use]
    pub fn with_recent_emoji_file(self, file: std::path::PathBuf) -> Self {
        Self {
            emoji: emoji::EmojiShared::in_file(file),
            ..self
        }
    }

    /// The core with `settings` as its settings service, instead of an in-memory one. The
    /// core's own pages are added to it, read from where it keeps its files.
    #[must_use]
    pub fn with_settings(self, settings: SettingsService) -> Self {
        register_core_pages(&settings);
        let settings = Arc::new(settings);
        self.events.use_settings(Arc::clone(&settings));
        self.account.use_settings(Arc::clone(&settings));
        self.calls_page.use_settings(Arc::clone(&settings));
        self.keymap.use_settings(Arc::clone(&settings));
        #[cfg(target_os = "linux")]
        self.obs_page.use_settings(Arc::clone(&settings));
        Self { settings, ..self }
    }

    /// The core with the passphrase gate of the browser's secret store in front of session
    /// restore. Without it [`photon_api::vault::VaultApi::probe`] answers open at once.
    #[must_use]
    pub fn with_vault(self, port: Arc<dyn passphrase::VaultPort>) -> Self {
        self.vault.use_port(port);
        self
    }

    /// Shows on the telemetry page that this run sends telemetry to `endpoint`, or, for
    /// `None`, how to turn sending on. The frontend reads it where logging starts.
    pub fn show_telemetry(&self, endpoint: Option<&str>) {
        self.settings.show(telemetry_page::page(endpoint));
    }

    /// The core with its shortcuts written and matched for `style`: the platform's "Ctrl".
    /// What each action is bound to is kept.
    #[must_use]
    pub fn with_modifier_style(self, style: keymap::ModifierStyle) -> Self {
        self.keymap.use_style(style);
        self
    }

    /// The core timing the sounds' repeat gap and the waits between restarts of a failed sync
    /// by `clock`, in place of the platform's.
    #[must_use]
    pub fn with_clock(self, clock: Arc<dyn runtime::KeyClock + Send + Sync>) -> Self {
        self.sync.use_clock(Arc::clone(&clock));
        self.events.use_clock(clock);
        self
    }

    /// The one place this core's call lives. A frontend wires it to run call tasks, and
    /// drives a call it starts itself through it, so the view model has one writer.
    #[must_use]
    pub const fn calls(&self) -> &Arc<CallShared> {
        &self.calls
    }

    /// The OBS page, which keeps what the call's OBS share reads. A frontend hands it the
    /// secret store and a runtime with [`settings::sections::obs::ObsPage::start`].
    #[cfg(target_os = "linux")]
    #[must_use]
    pub const fn obs(&self) -> &Arc<settings::sections::obs::ObsPage> {
        &self.obs_page
    }

    #[must_use]
    pub const fn port(&self) -> &P {
        &self.port
    }

    /// The timeline service, for what has not moved behind the view-model yet: the open
    /// room's raw items.
    #[must_use]
    pub fn timeline_service(&self) -> &timeline::TimelineShared {
        &self.timeline
    }

    /// The thread service, for a GUI that still draws from the open thread's raw items.
    #[must_use]
    pub fn thread_service(&self) -> &thread::ThreadShared {
        &self.thread
    }
}

impl<P> Sealed for Core<P> {}
impl<P: SessionPort> SessionApi for Core<P> {
    fn session(&self) -> &Observable<SessionVm> {
        self.session.vm()
    }

    fn restore(&self, session: Session<SignedOut>) -> BoxFuture<SessionSlot> {
        let shared = Arc::clone(&self.session);
        let signing = session.begin();
        shared.show(SessionState::SigningIn, None);
        let attempt = self.port.restore_session();
        Box::pin(
            async move { shared.restored(signing, attempt.await) }
                .instrument(tracing::info_span!("session.restore")),
        )
    }

    fn sign_in_password(
        &self,
        session: Session<SignedOut>,
        request: PasswordSignIn,
    ) -> BoxFuture<Result<Session<SignedIn>, SignInFailed>> {
        let shared = Arc::clone(&self.session);
        let signing = session.begin();
        shared.show(SessionState::SigningIn, None);
        let attempt = self.port.sign_in_password(request);
        Box::pin(
            async move { shared.sign_in_finished(signing, attempt.await, "Signing in") }
                .instrument(tracing::info_span!("session.sign_in_password")),
        )
    }

    fn sign_in_sso(
        &self,
        session: Session<SignedOut>,
        request: SsoSignIn,
    ) -> BoxFuture<Result<Session<SignedIn>, SignInFailed>> {
        let shared = Arc::clone(&self.session);
        let signing = session.begin();
        shared.show(SessionState::SigningIn, None);
        let (handle, registration) = AbortHandle::new_pair();
        let id = shared.register_sso(handle);
        let attempt = Abortable::new(self.port.sign_in_sso(request), registration);
        Box::pin(
            async move {
                let result = attempt.await;
                shared.finish_sso(id);
                match result {
                    Ok(result) => {
                        shared.sign_in_finished(signing, result, "Signing in with single sign-on")
                    }
                    Err(_) => Err(shared.cancelled(signing)),
                }
            }
            .instrument(tracing::info_span!("session.sign_in_sso")),
        )
    }

    fn cancel_sign_in(&self) {
        self.session.cancel_sso();
    }

    fn replace_sign_in(&self) {
        self.session.replace_sso();
    }

    fn sign_out(&self, session: Session<SignedIn>) -> BoxFuture<SignedOutAgain> {
        let shared = Arc::clone(&self.session);
        let rooms = Arc::clone(&self.rooms);
        self.forget_presence();
        // Signing out ends sync: the banner goes now, and a planned restart does nothing.
        self.sync.reset();
        shared.show(SessionState::SigningOut, None);
        // No room is open once signed out, so no room's call is watched.
        self.calls.follow_room(None);
        let attempt = self.port.sign_out();
        Box::pin(
            async move {
                let result = attempt.await;
                rooms.clear();
                shared.signed_out(session, result)
            }
            .instrument(tracing::info_span!("session.sign_out")),
        )
    }

    fn poll_session_ended(&self, session: Session<SignedIn>) -> SessionPoll {
        match self.port.poll_session_ended() {
            None => SessionPoll::Active(session),
            Some(cleanup) => {
                tracing::warn!("session ended by the homeserver; signed out");
                self.session.ended();
                self.rooms.clear();
                self.calls.follow_room(None);
                self.forget_presence();
                self.sync.reset();
                SessionPoll::Ended(Box::pin(
                    async move {
                        cleanup.await;
                        session.left()
                    }
                    .instrument(tracing::info_span!("session.end")),
                ))
            }
        }
    }

    fn sign_out_card(&self) -> &Observable<Option<SignOutVm>> {
        self.sign_out.vm()
    }

    fn ask_sign_out(&self) {
        self.sign_out.open();
    }

    fn keep_session(&self) {
        self.sign_out.keep();
    }

    fn confirm_sign_out(&self, now: Duration) -> SignOutStep {
        self.sign_out.confirm(now, &self.calls.vm().snapshot())
    }

    fn poll_sign_out(&self, now: Duration) -> SignOutStep {
        self.sign_out.poll(now, &self.calls.vm().snapshot())
    }
}
impl<P: RoomsPort> DraftsApi for Core<P> {
    fn composer_draft_id(&self, room: &str, thread_root: Option<&str>) -> DraftId {
        let room = RoomId::new(room);
        match thread_root {
            Some(event) => DraftId::Thread {
                room,
                root: EventId::new(event),
            },
            None => DraftId::Composer(room),
        }
    }

    fn draft(&self, id: &DraftId) -> DraftVm {
        self.drafts.get(id)
    }

    #[tracing::instrument(name = "drafts.edit", skip_all)]
    fn edit_draft(&self, id: &DraftId, edit: DraftEdit) -> Result<DraftVm, DraftError> {
        let draft = self.drafts.edit(id, edit)?;
        if draft.text.is_empty() {
            self.mentions.forget_picks(id);
        }
        Ok(draft)
    }

    #[tracing::instrument(name = "drafts.clear", skip_all)]
    fn clear_draft(&self, id: &DraftId) {
        self.drafts.clear(id);
        self.mentions.forget(id);
    }

    #[tracing::instrument(name = "drafts.attach", skip_all, fields(bytes = attachment.bytes.len()))]
    fn attach(&self, id: &DraftId, attachment: DraftAttachment) -> DraftVm {
        self.drafts.set_attachment(id, Some(attachment))
    }

    #[tracing::instrument(name = "drafts.discard_attachment", skip_all)]
    fn discard_attachment(&self, id: &DraftId) -> DraftVm {
        self.drafts.set_attachment(id, None)
    }

    fn mentions(&self) -> &Observable<MentionsVm> {
        self.mentions.vm()
    }

    #[tracing::instrument(name = "mentions.caret", skip_all)]
    fn mention_caret(
        &self,
        s: &Session<SignedIn>,
        id: &DraftId,
        caret: usize,
    ) -> Option<photon_api::session::BoxFuture<()>> {
        let text = self.drafts.get(id).text;
        let notify_room =
            mentions::room_of(id).is_some_and(|room| self.rooms.notify_room_in(room.as_str()));
        let Caret::ReadMembers(room) = self.mentions.caret(id, text, caret, notify_room) else {
            return None;
        };
        let read = self.port.room_members(room.as_str().to_owned());
        let shared = Arc::clone(&self.mentions);
        let own = s.user().user_id.clone();
        Some(Box::pin(
            async move {
                let result = read.await;
                shared.members_read(&room, &own, result);
            }
            .instrument(tracing::info_span!("mentions.members")),
        ))
    }

    #[tracing::instrument(name = "mentions.pick", skip_all)]
    fn pick_mention(&self, id: &DraftId, target: &MentionTarget) -> Option<MentionPick> {
        let (query, candidate) = self.mentions.offered(id, target)?;
        let typed = format!("@{}", query.text);
        if self.drafts.get(id).text.get(query.start..query.end) != Some(typed.as_str()) {
            tracing::warn!("the draft changed under the mention list; pick dropped");
            return None;
        }
        let text = format!("{} ", candidate.name);
        let replaced = self
            .drafts
            .edit(
                id,
                DraftEdit::DeleteRange {
                    start: query.start,
                    end: query.end,
                },
            )
            .and_then(|_| {
                self.drafts.edit(
                    id,
                    DraftEdit::Insert {
                        at: query.start,
                        text: text.clone(),
                    },
                )
            });
        let draft = match replaced {
            Ok(draft) => draft,
            Err(error) => {
                tracing::warn!(%error, "mention not put into the draft");
                return None;
            }
        };
        let caret = query.start.saturating_add(text.len());
        self.mentions.picked(id, candidate, draft.text, caret);
        tracing::info!(query_len = query.text.len(), "mention picked");
        Some(MentionPick {
            start: query.start,
            end: query.end,
            text,
        })
    }

    fn outgoing_mentions(&self, id: &DraftId) -> Vec<MentionSpan> {
        self.mentions.outgoing(id, &self.drafts.get(id).text)
    }

    fn outgoing(&self, id: &DraftId) -> Option<OutgoingDraft> {
        let draft = self.drafts.get(id);
        let message = drafts::outgoing(id, &draft.text, self.mentions.outgoing(id, &draft.text))
            .map(|mut message| {
                message.in_reply_to = self.replies.get(id).map(|reply| reply.event);
                message
            });
        let file = draft
            .attachment
            .as_ref()
            .map(|attachment| drafts::outgoing_file(id, attachment));
        (file.is_some() || message.is_some()).then_some(OutgoingDraft { file, message })
    }

    #[tracing::instrument(name = "drafts.reply_to", skip_all)]
    fn reply_to(&self, id: &DraftId, event: &EventId) -> Option<ReplyVm> {
        let Some(reply) = replies::reply_in(&self.timeline.vm().snapshot(), id, event) else {
            tracing::warn!(%event, "reply asked for a message not shown");
            return None;
        };
        self.replies.set(id, reply.clone());
        Some(reply)
    }

    fn reply(&self, id: &DraftId) -> Option<ReplyVm> {
        self.replies.get(id)
    }

    #[tracing::instrument(name = "drafts.cancel_reply", skip_all)]
    fn cancel_reply(&self, id: &DraftId) {
        self.replies.cancel(id);
    }

    fn reply_sent(&self, id: &DraftId, answered: &EventId) {
        self.replies.sent(id, answered);
    }
}
impl<P: RoomsPort> LinksApi for Core<P> {
    #[tracing::instrument(name = "links.classify", skip_all)]
    fn classify_link(&self, href: &str) -> Option<LinkGo> {
        let Some(target) = links::classify(href) else {
            tracing::warn!("unsafe link not opened");
            return None;
        };
        let rooms = self.rooms.list().snapshot();
        let go = links::go(target, href, |room| {
            rooms
                .iter()
                .any(|row| row.id.as_str() == room && row.membership == Membership::Joined)
        });
        tracing::info!(in_photon = matches!(go, LinkGo::Room { .. }), "link classified");
        Some(go)
    }

    #[tracing::instrument(name = "links.permalink", skip_all)]
    fn copy_permalink(
        &self,
        room: &RoomId,
        event: &EventId,
    ) -> photon_api::session::BoxFuture<Result<Arc<str>, PermalinkFailed>> {
        let link = self
            .port
            .event_permalink(room.as_str().to_owned(), event.as_str().to_owned());
        Box::pin(
            async move {
                link.await.map(Arc::from).map_err(|error| {
                    tracing::warn!(%error, "permalink not made");
                    PermalinkFailed::Unreachable
                })
            }
            .in_current_span(),
        )
    }
}

impl<P> EmojiApi for Core<P> {
    fn emoji(&self, query: &str) -> EmojiVm {
        self.emoji.listed(query)
    }

    #[tracing::instrument(name = "emoji.used", skip_all)]
    fn emoji_used(&self, glyph: &str) {
        self.emoji.used(glyph);
    }
}

impl<P: CallsPort> CallApi for Core<P> {
    fn call(&self) -> &Observable<CallVm> {
        self.calls.vm()
    }

    fn watch(&self) -> &Observable<photon_api::calls::WatchVm> {
        self.watch.vm()
    }

    fn watch_activity(&self, watching: bool, input: bool, now: Millis) -> Option<Millis> {
        self.watch.activity(watching, input, now)
    }

    fn idle_call(&self) -> Call<Idle> {
        Call::idle()
    }

    fn join(
        &self,
        _session: &Session<SignedIn>,
        call: Call<Idle>,
        room: RoomId,
    ) -> BoxFuture<Result<Call<Joined>, JoinFailed>> {
        let span = tracing::info_span!("call.join", %room);
        if !self.calls.can_start() {
            tracing::warn!(parent: &span, "join refused: a call is already running");
            return Box::pin(async move {
                Err(JoinFailed {
                    call,
                    failure: CallFailure::Busy,
                })
            });
        }
        let shared = Arc::clone(&self.calls);
        Box::pin(
            async move {
                let joining = call.begin();
                match shared.join(room.as_str().to_owned()).await {
                    Ok(()) => Ok(joining.connected(room)),
                    Err(failure) => {
                        tracing::warn!(%failure, "call join failed");
                        Err(JoinFailed {
                            call: joining.failed(),
                            failure,
                        })
                    }
                }
            }
            .instrument(span),
        )
    }

    fn leave(&self, call: Call<Joined>) -> BoxFuture<Call<Idle>> {
        let left = self.calls.leave();
        Box::pin(
            async move {
                left.await;
                call.left()
            }
            .instrument(tracing::info_span!("call.leave")),
        )
    }

    #[tracing::instrument(name = "call.set_microphone_muted", skip_all, fields(muted = muted))]
    fn set_microphone_muted(&self, _call: &Call<Joined>, muted: bool) {
        self.calls.send(CallControlRequest::SetMuted(muted));
    }

    #[tracing::instrument(name = "call.set_camera_on", skip_all, fields(on = on))]
    fn set_camera_on(&self, _call: &Call<Joined>, on: bool) {
        self.calls.send(CallControlRequest::SetCameraOn(on));
    }

    #[tracing::instrument(name = "call.list_devices", skip_all)]
    fn list_devices(&self, _call: &Call<Joined>) {
        self.calls.send(CallControlRequest::ListDevices);
    }

    #[tracing::instrument(name = "call.choose_device", skip_all, fields(?kind))]
    fn choose_device(&self, _call: &Call<Joined>, kind: DeviceKind, device: Option<Arc<str>>) {
        let device = device.map(|id| id.to_string());
        self.calls.send(match kind {
            DeviceKind::Microphone => CallControlRequest::ChangeMicrophone(device),
            DeviceKind::Camera => CallControlRequest::ChangeCamera(device),
        });
    }

    #[tracing::instrument(name = "call.set_participant_volume", skip_all, fields(%user, percent = volume.percent()))]
    fn set_participant_volume(&self, _call: &Call<Joined>, user: &UserId, volume: Volume) {
        self.calls.send(CallControlRequest::SetVolume {
            user_id: user.as_str().to_owned(),
            percent: u16::from(volume.percent()),
        });
    }
}
impl<P> ShareApi for Core<P> {
    #[tracing::instrument(name = "share.start_screen", skip_all)]
    fn start_screen_share(&self, _call: &Call<Joined>) {
        self.calls.send(CallControlRequest::StartScreenShare);
    }

    #[tracing::instrument(name = "share.start_stream", skip_all)]
    fn start_stream_share(&self, _call: &Call<Joined>) {
        self.calls.send(CallControlRequest::StartStreamShare);
    }

    #[tracing::instrument(name = "share.stop", skip_all)]
    fn stop_share(&self, _call: &Call<Joined>) {
        self.calls.send(CallControlRequest::StopScreenShare);
    }

    #[tracing::instrument(name = "share.next_audio", skip_all)]
    fn next_share_audio(&self, _call: &Call<Joined>) {
        let (_, detail) = self.calls.detail();
        let scope = calls::next_share_audio(&detail.controls);
        tracing::debug!(choice = scope_kind(&scope), "share audio chosen");
        self.calls.send(CallControlRequest::SetShareAudio(scope));
    }

    #[tracing::instrument(name = "share.follow_active_tab", skip_all, fields(on = on))]
    fn set_follow_active_tab(&self, _call: &Call<Joined>, on: bool) {
        self.calls.send(CallControlRequest::SetFollowActiveTab(on));
    }

    #[tracing::instrument(name = "share.watch", skip_all, fields(%user, watched = watched))]
    fn watch_share(&self, _call: &Call<Joined>, user: &UserId, watched: bool) {
        self.calls.send(CallControlRequest::WatchShare {
            user_id: user.as_str().to_owned(),
            watched,
        });
    }
}

/// The kind of audio scope, for the log: an application's name stays out of it.
const fn scope_kind(scope: &elementium_platform::AudioScope) -> &'static str {
    match scope {
        elementium_platform::AudioScope::Application { .. } => "application",
        elementium_platform::AudioScope::SystemMix => "system_mix",
        elementium_platform::AudioScope::NoAudio => "none",
    }
}
impl<P> SettingsApi for Core<P> {
    fn settings(&self) -> &Observable<SettingsVm> {
        self.settings.vm()
    }

    #[tracing::instrument(name = "settings.edit", skip(self, edit))]
    fn edit_setting(&self, page: &str, row: &str, edit: Edit) -> Result<(), SettingsEditError> {
        if page == sounds_page::PAGE.id
            && row == sounds_page::TEST_ROW
            && edit == Edit::Action(sounds_page::TEST_ACTION)
        {
            self.events.play(sounds_page::TEST_SOUND);
            return Ok(());
        }
        if page == telemetry_page::PAGE.id
            && row == telemetry_page::DIAGNOSTICS_ROW
            && edit == Edit::Action(telemetry_page::SAVE_ACTION)
        {
            self.events.push(Event::SaveDiagnostics);
            return Ok(());
        }
        if page == account_page::PAGE.id
            && let Edit::Action(action) = edit
            && let Some(surface) = account_page::surface_of(action)
        {
            self.events.push(Event::Open(surface));
            return Ok(());
        }
        if page == calls_page::PAGE.id {
            if let Some(surface) = self.calls_page.edit(row, &edit)? {
                self.events.push(Event::Open(surface));
            }
            return Ok(());
        }
        #[cfg(target_os = "linux")]
        if page == settings::sections::obs::PAGE.id {
            if let Some(text) = self.obs_page.edit(row, &edit)? {
                self.events.push(Event::Copy(text));
            }
            return Ok(());
        }
        self.settings.edit(page, row, &edit)
    }

    fn call_prefs(&self) -> &Observable<CallPrefs> {
        self.calls_page.prefs()
    }
}
impl<P> SoundsApi for Core<P> {}
impl<P: RoomsPort> MembersApi for Core<P> {
    fn members(&self) -> &Observable<Option<MembersVm>> {
        self.members.vm()
    }

    #[tracing::instrument(name = "members.open", skip_all)]
    fn open_members(
        &self,
        session: &Session<SignedIn>,
        room: RoomId,
    ) -> Option<BoxFuture<()>> {
        let read = self.port.room_members(room.as_str().to_owned());
        let generation = self.members.open(room);
        let own = session.user().user_id.clone();
        let shared = Arc::clone(&self.members);
        Some(Box::pin(
            async move {
                let answer = read.await;
                shared.arrived(generation, answer, &own);
            }
            .instrument(tracing::info_span!("members.read")),
        ))
    }

    #[tracing::instrument(name = "members.close", skip_all)]
    fn close_members(&self) {
        self.members.close();
    }
}

impl<P: ProfilesPort> ProfilesApi for Core<P> {
    fn profile_card(&self) -> &Observable<Option<ProfileCardVm>> {
        self.profiles.vm()
    }

    #[tracing::instrument(name = "profile.open", skip_all)]
    fn open_profile(
        &self,
        session: &Session<SignedIn>,
        user: UserId,
        room: Option<RoomId>,
    ) -> Option<BoxFuture<()>> {
        let now = web_time::Instant::now();
        let fetch = self
            .profiles
            .open(user.clone(), room, &session.user().user_id, now);
        let profile = fetch
            .profile
            .then(|| self.port.fetch_profile(user.as_str().to_owned()));
        let mutual = self.port.mutual_rooms(user.as_str().to_owned());
        let presence = self.port.fetch_presence(user.as_str().to_owned());
        let shared = Arc::clone(&self.profiles);
        let rooms = Arc::clone(&self.rooms);
        Some(Box::pin(
            async move {
                if let Some(profile) = profile {
                    let answer = profile.await;
                    shared.profile_arrived(
                        fetch.generation,
                        &user,
                        answer,
                        web_time::Instant::now(),
                    );
                }
                let answer = mutual.await;
                shared.mutual_arrived(fetch.generation, answer, &rooms.list().snapshot());
                shared.presence_arrived(fetch.generation, presence.await);
            }
            .instrument(tracing::info_span!("profile.fetch")),
        ))
    }

    #[tracing::instrument(name = "profile.close", skip_all)]
    fn close_profile(&self) {
        self.profiles.close();
    }

    #[tracing::instrument(name = "profile.save", skip_all)]
    fn save_profile(
        &self,
        session: &Session<SignedIn>,
        edit: ProfileEdit,
    ) -> BoxFuture<Result<(), ProfileSaveFailure>> {
        let (key, value) = match profile::field_for(edit) {
            Ok(field) => field,
            Err(failure) => return Box::pin(async move { Err(failure) }),
        };
        let own = session.user().user_id.clone();
        let save = self.port.save_profile_field(key, value);
        // Lazy: it asks the server only if awaited, once the save is through.
        let reload = self.port.fetch_profile(own.as_str().to_owned());
        let shared = Arc::clone(&self.profiles);
        Box::pin(
            async move {
                save.await.map_err(|error| match error {
                    ClientPortError::Unsupported { .. } => ProfileSaveFailure::Unsupported,
                    ClientPortError::NotSignedIn | ClientPortError::SessionEnded => {
                        ProfileSaveFailure::NotSignedIn
                    }
                    other => ProfileSaveFailure::Failed {
                        reason: other.to_string(),
                    },
                })?;
                tracing::info!(key, "profile field saved");
                if let Some(generation) = shared.own_changed(&own) {
                    let answer = reload.await;
                    shared.profile_arrived(generation, &own, answer, web_time::Instant::now());
                }
                Ok(())
            }
            .instrument(tracing::info_span!("profile.save.send")),
        )
    }

    fn presence_refresh(&self) -> Option<BoxFuture<()>> {
        let (user, generation) = self.profiles.start_refresh()?;
        let every = self.profiles.refresh_every();
        // Lazy: it asks the server only once awaited, after the wait.
        let ask = self.port.fetch_presence(user.as_str().to_owned());
        let shared = Arc::clone(&self.profiles);
        // Ends the refresh however the future goes, run to the end or dropped before it.
        let ended = profiles::RefreshEnds::new(Arc::clone(&shared), generation);
        Some(Box::pin(
            async move {
                let _ended = ended;
                runtime::sleep(every).await;
                if shared.is_open(generation) {
                    shared.presence_arrived(generation, ask.await);
                }
            }
            .instrument(tracing::info_span!("profile.presence_refresh")),
        ))
    }

    fn my_presence(&self) -> &Observable<MyPresenceVm> {
        self.presence.vm()
    }

    #[tracing::instrument(name = "presence.choose", skip_all, fields(?choice))]
    fn set_presence(&self, _session: &Session<SignedIn>, choice: PresenceChoice) -> BoxFuture<()> {
        self.events
            .set_quiet(choice == PresenceChoice::DoNotDisturb);
        let send = self.presence.choose(choice);
        self.send_presence(send)
            .unwrap_or_else(|| Box::pin(async {}))
    }

    fn notice_idle(&self, _session: &Session<SignedIn>, idle: bool) -> Option<BoxFuture<()>> {
        let send = self.presence.idle(idle);
        self.send_presence(send)
    }
}

impl<P: ProfilesPort> Core<P> {
    /// The future that sends `send` and records the answer; `None` when there is nothing to send.
    fn send_presence(&self, send: Option<presence::Send>) -> Option<BoxFuture<()>> {
        let send = send?;
        let request = self.port.set_presence(send.presence);
        let shared = Arc::clone(&self.presence);
        Some(Box::pin(
            async move {
                let answer = request.await.map_err(|error| error.to_string());
                if let Err(reason) = &answer {
                    tracing::warn!(%reason, "presence not set");
                }
                shared.answered(send.generation, answer);
            }
            .instrument(tracing::info_span!("presence.send")),
        ))
    }
}

impl<P> Core<P> {
    /// Wait `every`, not a minute, before each presence refresh of an open card.
    pub fn set_presence_refresh(&self, every: std::time::Duration) {
        self.profiles.set_refresh_every(every);
    }

    /// Signed out: presence back to online and Photon no longer silenced.
    fn forget_presence(&self) {
        self.presence.reset();
        self.events.set_quiet(false);
    }
}
impl<P> StringsApi for Core<P> {
    fn text(id: MessageId) -> &'static str {
        strings::text(id)
    }
}
impl<P> KeymapApi for Core<P> {
    fn keymap(&self) -> &Observable<keymap::KeymapVm> {
        self.keymap.vm()
    }

    #[tracing::instrument(name = "keymap.rebind", skip(self))]
    fn rebind(
        &self,
        action: keymap::Action,
        chord: Option<keymap::KeyChord>,
    ) -> Result<(), keymap::Conflict> {
        self.keymap.rebind(action, chord)
    }
}
impl<P> EventsApi for Core<P> {
    #[tracing::instrument(name = "events.attach", skip_all)]
    fn attach_events(&self, sink: Arc<dyn EventSink>) {
        self.events.attach(sink);
    }

    #[tracing::instrument(name = "events.detach", skip_all)]
    fn detach_events(&self) {
        self.events.detach();
    }
}

/// The in-memory back-end for tests: it has no network, no disk and no devices.
#[cfg(feature = "fake")]
pub use client_port::{
    FAKE_CAMERAS, FAKE_MICROPHONES, FAKE_SHARE_AUDIO, FakeCallBuilder, FakeCallCommand, FakePort,
    OpenGate,
};

/// The real core over fakes. There is no second implementation of the contracts (FR-024).
#[cfg(feature = "fake")]
pub type FakeCore = Core<FakePort>;

#[cfg(test)]
mod tests {
    use super::scope_kind;
    use elementium_platform::AudioScope;

    #[test]
    fn the_log_names_each_audio_scope_kind_and_never_the_application() {
        let app = AudioScope::Application {
            name: "example-app".to_owned(),
            stream: None,
        };
        assert_eq!(scope_kind(&app), "application");
        assert_eq!(scope_kind(&AudioScope::SystemMix), "system_mix");
        assert_eq!(scope_kind(&AudioScope::NoAudio), "none");
    }
}
