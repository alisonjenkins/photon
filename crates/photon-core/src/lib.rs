#![recursion_limit = "256"]
//! The headless Photon core (spec 016): implements the `photon-api` contracts.
//!
//! GUIs never depend on this crate; each GUI's binary is the one place that names [`Core`]
//! and hands it to the GUI generically. This is the skeleton: one struct that is a
//! `PhotonCore`, which each migration step fills in.

mod account_notify;
mod accounts;
mod addresses;
mod api;
pub mod app_lock;
pub mod authorities;
pub mod avatars;
mod away;
pub mod call;
mod call_hold;
mod call_log;
mod call_overlay;
mod call_story;
mod calls;
pub mod camera_backgrounds;
pub mod camera_effect;
pub mod camera_upstream;
mod captions;
pub mod chat_log;
pub mod client_port;
mod clip_file;
mod clip_in_hand;
mod colour_filter;
mod commands;
pub mod device_check;
mod direct_files;
pub mod download_name;
mod downloads;
mod drafts;
mod edits;
pub mod emoji;
mod emoticon;
mod encryption;
mod events;
mod explore;
mod export;
pub mod export_file;
mod fetched_models;
pub mod file_uri;
mod find_server;
mod flac;
pub mod formatted;
mod forum;
mod forward;
mod friends;
mod groups;
mod hidden_emoji;
mod hidden_words;
mod ignore;
mod image_packs;
mod space_rooms;
mod invite_block;
mod join;
mod keep_awake;
mod kept_drafts;
mod identity_reset;
mod key_check;
pub mod keymap;
mod keys;
mod leave;
mod left_places;
mod link_device;
mod link_disguise;
mod link_names;
mod link_previews;
mod low_light;
mod soft_focus;
pub mod links;
mod listed_room;
pub mod local_time;
pub mod media;
mod mark_all_read;
mod members;
mod mentions;
mod message_place;
mod model_parts;
mod moderation;
mod moving;
mod mp3;
mod mp4;
mod navigation;
mod new_sessions;
pub mod network;
mod newly_said;
pub mod notifications;
#[cfg(not(target_arch = "wasm32"))]
pub mod obs;
mod ogg_opus;
mod ogg_vorbis;
pub mod outside_keys;
mod online_waits;
mod own_reactions;
mod pack_editor;
pub mod passphrase;
pub mod paths;
mod people;
mod phone_sign_in;
pub mod photo_details;
mod pins;
mod playing;
pub mod picture;
pub mod places;
mod picture_edit;
pub mod planned_calls;
pub mod polls;
mod presence;
mod presence_asks;
mod poster;
pub mod present;
mod private_file;
mod reacted;
mod reactors;
mod read_aloud;
mod readers;
pub mod profile;
pub mod profile_book;
mod profiles;
pub mod own_certificate;
pub mod proxy;
mod qr;
pub mod quiet_hours;
pub mod rail;
pub mod recent_emoji;
pub mod replies;
mod report;
mod room_alerts;
mod room_filter;
mod room_files;
mod room_habits;
mod room_info;
mod room_rules;
pub mod room_label;
mod room_menu;
mod room_order;
pub mod room_panel;
mod room_search;
pub mod room_step;
pub mod room_switcher;
pub mod background;
mod bot_commands;
mod call_reactions;
mod call_trust;
mod recording;
mod breakout;
mod stage;
mod removed;
mod ring_in;
pub mod ringing;
mod rooms;
pub mod runtime;
pub mod save_to;
pub mod saved_file;
mod reminders;
mod scheduled;
mod saved;
mod search;
mod sections;
mod sent_details;
mod session;
mod sessions;
pub mod session_meta;
pub mod settings;
pub mod shortcodes;
pub mod share_clip;
mod show_media;
pub mod sign_out;
pub mod notice_leave;
mod notice_words;
mod snooze;
mod smaller;
#[cfg_attr(target_arch = "wasm32", path = "smaller_video/in_browser.rs")]
mod smaller_video;
pub mod sounds;
mod source;
mod space_folders;
pub mod speakers;
mod speech_model;
mod spelling;
mod spoken;
pub mod store_lock;
mod status_end;
mod streamer;
pub mod strings;
pub mod sync;
mod text_file;
mod text_shortcuts;
pub mod thread;
mod thread_list;
pub mod timeline;
mod timeouts;
mod translations;
mod tray;
mod typing;
mod unread;
pub mod unreadable;
mod vault;
pub mod verify_user;
mod video_recording;
mod videos;
mod visits;
pub mod voice;
mod voice_recording;
mod voice_texts;
pub mod watch_calm;
mod wav;
mod watch_together;
mod webm;

use std::sync::Arc;
use std::sync::OnceLock;

pub use calls::{CallShared, CallSpawn, next_share_audio, vm_of};
use drafts::DraftStore;
use encryption::EncryptionShared;
use events::Events;
use hidden_emoji::HiddenEmoji;
use hidden_words::HiddenWords;
use mentions::MentionsShared;
use photon_api::Observable;
use photon_api::sealed::Sealed;
use photon_api::session::Session;
use photon_api::session::SignedOut;
use photon_api::settings::Appearance;
use rooms::RoomsShared;
#[cfg(feature = "fake")]
pub use rooms::row_of;
use session::SessionShared;
use settings::SettingsService;
use settings::sections::account::AccountPage;
use settings::sections::appearance as appearance_page;
use settings::sections::calls::CallsPage;
use settings::sections::telemetry as telemetry_page;
use sounds::own::OwnSounds;
use vault::VaultShared;

/// The pages whose values the core itself reads: whether notices and sounds go out.
fn register_core_pages(settings: &SettingsService) {
    settings.register::<settings::sections::appearance::AppearancePrefs>();
    settings.register::<settings::sections::notifications::NotificationPrefs>();
    settings.register::<settings::sections::privacy::PrivacyPrefs>();
    settings.register::<settings::sections::sounds::SoundPrefs>();
    settings.register::<settings::sections::streamer::StreamerPrefs>();
    settings.register::<settings::sections::time::TimePrefs>();
    settings.keep::<settings::sections::search::KeepHistory>();
    settings.show(telemetry_page::page(None));
    settings.keep::<room_habits::RoomHabits>();
    settings.keep::<HiddenEmoji>();
    settings.keep::<HiddenWords>();
}

/// Ask the UI for a frame. The `fn()` every `Observable` of the core is built with:
/// `photon-api` cannot name `photon_platform::ui_wake` itself.
pub fn request_ui_wake() {
    photon_platform::ui_wake::request();
}

/// The core over a back-end `P` (the client port, in later steps).
#[derive(Debug)]
pub struct Core<P> {
    port: P,
    appearance: Observable<Appearance>,
    background: Arc<background::BackgroundShared>,
    settings: Arc<SettingsService>,
    speakers: Arc<speakers::Speakers>,
    backup: Arc<settings::sections::backup::BackupPage>,
    spelling: spelling::Spelling,
    translations: Arc<translations::Translations>,
    /// What was fetched for those and for captions.
    fetched_models: fetched_models::FetchedModels,
    notice_leave: notice_leave::LeaveRow,
    notice_words: notice_words::NoticeWords,
    startup: settings::sections::startup::StartupPage,
    tray: Arc<tray::TrayShared>,
    session: Arc<SessionShared>,
    link_device: Arc<link_device::LinkShared>,
    sessions: Arc<sessions::SessionsShared>,
    new_sessions: Arc<new_sessions::NewSessionsShared>,
    calls: Arc<CallShared>,
    device_check: Arc<device_check::DeviceCheck>,
    direct_files: Arc<direct_files::DirectFilesShared>,
    watch: watch_calm::WatchShared,
    encryption: Arc<EncryptionShared>,
    vault: Arc<VaultShared>,
    left_places: left_places::LeftPlaces,
    timeline: Arc<timeline::TimelineShared>,
    /// The room that stays open whichever other one is.
    kept_room: Arc<timeline::TimelineShared>,
    thread: Arc<thread::ThreadShared>,
    /// The thread that stays open whichever room is.
    kept_thread: Arc<thread::ThreadShared>,
    thread_list: Arc<thread_list::ThreadListShared>,
    media: media::MediaShared,
    call_reactions: Arc<call_reactions::CallReactionsShared>,
    reacted: reacted::ReactedShared,
    outgoing: Arc<call::outgoing::OutgoingCall>,
    call_trust: Arc<call_trust::CallTrustShared>,
    /// Set where no desktop asks which screen or window to share.
    source_chooser: OnceLock<photon_platform::SourceChooser>,
    removed: removed::RemovedShared,
    ring_in: Arc<ring_in::RingInShared>,
    call_log: Arc<call_log::CallLog>,
    ringing: Arc<ringing::RingingShared>,
    cut_off: Arc<call::cut_off::CutOffCall>,
    rooms: Arc<RoomsShared>,
    sync: Arc<sync::SyncShared>,
    drafts: Arc<DraftStore>,
    emoji: emoji::EmojiShared,
    replies: Arc<replies::ReplyStore>,
    typing: typing::TypingNotice,
    mentions: Arc<MentionsShared>,
    image_packs: Arc<image_packs::ImagePacksShared>,
    people: Arc<people::PeopleShared>,
    phone_sign_in: Arc<phone_sign_in::PhoneShared>,
    pack_editor: Arc<pack_editor::PackEditorShared>,
    pins: Arc<pins::PinsShared>,
    saved: Arc<saved::SavedShared>,
    playing: Arc<playing::Playing>,
    profiles: Arc<profiles::ProfilesShared>,
    members: Arc<members::MembersShared>,
    room_files: Arc<room_files::RoomFilesShared>,
    room_info: Arc<room_info::RoomInfoShared>,
    mark_all_read: Arc<mark_all_read::MarkAllReadShared>,
    room_menu: Arc<room_menu::RoomMenuShared>,
    looking: presence_asks::Looking,
    presence: Arc<presence::PresenceShared>,
    reminders: Arc<reminders::RemindersShared>,
    timeouts: Arc<timeouts::TimeoutsShared>,
    scheduled: Arc<scheduled::ScheduledShared>,
    search: Arc<search::SearchShared>,
    events: Arc<Events>,
    account: Arc<AccountPage>,
    account_notify: Arc<account_notify::AccountNotifyShared>,
    accounts: Arc<accounts::AccountsShared>,
    calls_page: Arc<CallsPage>,
    away_camera: away::AwayCamera,
    camera_page: Arc<settings::sections::camera::CameraPage>,
    sign_out: Arc<sign_out::SignOutShared>,
    edits: Arc<edits::EditsShared>,
    newly_said: newly_said::NewlySaid,
    read_aloud: Arc<read_aloud::ReadAloudShared>,
    source: Arc<source::SourceShared>,
    text_file: Arc<text_file::TextFileShared>,
    space_folders: space_folders::SpaceFoldersShared,
    explore: Arc<explore::ExploreShared>,
    export: Arc<export::ExportShared>,
    find_server: Arc<find_server::FindServerShared>,
    forum: Arc<forum::ForumShared>,
    forward: Arc<forward::ForwardShared>,
    identity_reset: Arc<identity_reset::IdentityResetShared>,
    friends: Arc<friends::FriendsShared>,
    groups: Arc<groups::GroupsShared>,
    ignore: Arc<ignore::IgnoreShared>,
    space_rooms: Arc<space_rooms::SpaceRoomsShared>,
    invite_block: Arc<invite_block::InviteBlockShared>,
    join: Arc<join::JoinShared>,
    kept_drafts: Arc<kept_drafts::KeptDraftsShared>,
    key_check: Arc<key_check::KeyCheckShared>,
    keymap: Arc<keymap::KeymapShared>,
    keys: Arc<keys::KeysShared>,
    leave: Arc<leave::LeaveShared>,
    link_previews: Arc<link_previews::LinkPreviewsShared>,
    report: Arc<report::ReportShared>,
    own_sounds: Arc<OwnSounds>,
    status_end: Arc<status_end::StatusEndShared>,
    show_media: Arc<show_media::ShowMediaShared>,
    moderation: Arc<moderation::ModerationShared>,
    voice_page: Arc<settings::sections::voice::VoicePage>,
    #[cfg(not(target_arch = "wasm32"))]
    network_page: Arc<settings::sections::network::NetworkPage>,
    #[cfg(not(target_arch = "wasm32"))]
    obs_page: Arc<settings::sections::obs::ObsPage>,
}

/// What tries out and picks the devices a call uses.
fn call_devices(
    page: &Arc<CallsPage>,
    calls: &Arc<CallShared>,
) -> (Arc<speakers::Speakers>, Arc<device_check::DeviceCheck>) {
    (
        Arc::new(speakers::Speakers::new(Arc::clone(page), Arc::clone(calls))),
        Arc::new(device_check::DeviceCheck::new(Arc::clone(page), Arc::clone(calls))),
    )
}

/// The call service, following the settings pages that shape a call.
fn call_service(
    events: &Arc<Events>,
    calls: &Arc<CallsPage>,
    voice: &settings::sections::voice::VoicePage,
    camera: &settings::sections::camera::CameraPage,
) -> Arc<CallShared> {
    Arc::new(CallShared::with_events(
        Arc::clone(events),
        Some(Arc::clone(calls)),
        Arc::clone(voice.control()),
        Arc::clone(camera.control()),
    ))
}

impl<P> Core<P> {
    /// The core, and the one signed-out session a GUI starts from.
    #[must_use]
    #[allow(clippy::too_many_lines, reason = "one line for each service")]
    pub fn new(port: P) -> (Self, Session<SignedOut>) {
        let settings = Arc::new(SettingsService::in_memory(request_ui_wake));
        register_core_pages(&settings);
        let events = Arc::new(Events::new(Arc::clone(&settings)));
        let account = Arc::new(AccountPage::new(Arc::clone(&settings)));
        let account_notify =
            Arc::new(account_notify::AccountNotifyShared::new(Arc::clone(&settings)));
        let background = Arc::new(background::BackgroundShared::new(Arc::clone(&settings)));
        let calls_page = Arc::new(CallsPage::new(Arc::clone(&settings)));
        let camera_page = Arc::new(settings::sections::camera::CameraPage::new(Arc::clone(&settings)));
        let status_end = Arc::new(status_end::StatusEndShared::new(Arc::clone(&settings)));
        let voice_page = Arc::new(settings::sections::voice::VoicePage::new(Arc::clone(&settings)));
        voice_page.follow_upstream();
        let sign_out = Arc::new(sign_out::SignOutShared::new());
        let key_check = Arc::new(key_check::KeyCheckShared::new(Arc::clone(&settings)));
        let keymap = Arc::new(keymap::KeymapShared::new(
            keymap::platform_style(),
            Arc::clone(&settings),
        ));
        #[cfg(not(target_arch = "wasm32"))]
        let network_page =
            Arc::new(settings::sections::network::NetworkPage::new(Arc::clone(&settings)));
        #[cfg(not(target_arch = "wasm32"))]
        let obs_page = Arc::new(settings::sections::obs::ObsPage::new(Arc::clone(&settings)));
        let call_log = Arc::new(call_log::CallLog::new(
            Arc::clone(&calls_page),
            runtime::unix_now_ms,
        ));
        let calls = call_service(&events, &calls_page, &voice_page, &camera_page);
        let own_sounds = Arc::new(OwnSounds::new(Arc::clone(&settings), Arc::clone(&calls)));
        #[cfg(not(target_arch = "wasm32"))]
        obs_page.use_calls(Arc::clone(&calls));
        let tray = Arc::new(tray::TrayShared::new(Arc::clone(&events)));
        let rooms = Arc::new(RoomsShared::new(Arc::clone(&tray)));
        let playing = Arc::new(playing::Playing::default());
        let (speakers, device_check) = call_devices(&calls_page, &calls);
        let core = Self {
            port,
            appearance: Observable::new(Appearance::default(), request_ui_wake),
            background,
            settings,
            speakers,
            backup: Arc::default(),
            spelling: spelling::Spelling::default(),
            translations: Arc::default(),
            fetched_models: fetched_models::FetchedModels::default(),
            source_chooser: OnceLock::new(),
            notice_leave: notice_leave::LeaveRow::default(),
            startup: settings::sections::startup::StartupPage::new(Arc::clone(&tray)),
            tray,
            session: Arc::new(SessionShared::new(
                Arc::clone(&events),
                Arc::clone(&account),
                Arc::clone(&playing),
                Arc::clone(&sign_out),
            )),
            link_device: Arc::new(link_device::LinkShared::new()),
            sessions: Arc::new(sessions::SessionsShared::new()),
            new_sessions: Arc::new(new_sessions::NewSessionsShared::new()),
            calls,
            device_check,
            direct_files: Arc::new(direct_files::DirectFilesShared::new()),
            cut_off: Arc::new(call::cut_off::CutOffCall::new(Arc::clone(&calls_page))),
            encryption: Arc::new(EncryptionShared::new(
                Arc::clone(&account),
                Arc::clone(&sign_out),
            )),
            watch: watch_calm::WatchShared::default(),
            sign_out,
            edits: Arc::new(edits::EditsShared::new()),
            newly_said: newly_said::NewlySaid::default(),
            read_aloud: Arc::new(read_aloud::ReadAloudShared::new()),
            source: Arc::new(source::SourceShared::new()),
            text_file: Arc::new(text_file::TextFileShared::new()),
            space_folders: space_folders::SpaceFoldersShared::new(),
            vault: Arc::new(VaultShared::new()),
            left_places: left_places::LeftPlaces::default(),
            timeline: Arc::new(timeline::TimelineShared::new()),
            kept_room: Arc::new(timeline::TimelineShared::new()),
            thread: Arc::new(thread::ThreadShared::new()),
            kept_thread: Arc::new(thread::ThreadShared::new()),
            thread_list: Arc::new(thread_list::ThreadListShared::new()),
            media: media::MediaShared::default(),
            call_reactions: Arc::default(),
            notice_words: notice_words::NoticeWords::default(),
            reacted: reacted::ReactedShared::default(),
            outgoing: Arc::new(call::outgoing::OutgoingCall::new(Arc::clone(&events))),
            call_trust: Arc::default(),
            removed: removed::RemovedShared::new(),
            ring_in: Arc::default(),
            ringing: Arc::new(ringing::RingingShared::new(
                Arc::clone(&events),
                Arc::clone(&rooms),
                Arc::clone(&call_log),
            )),
            call_log,
            rooms,
            sync: Arc::new(sync::SyncShared::new()),
            drafts: Arc::default(),
            emoji: emoji::EmojiShared::default(),
            replies: Arc::default(),
            typing: typing::TypingNotice::default(),
            mentions: Arc::new(MentionsShared::new()),
            image_packs: Arc::default(),
            people: Arc::new(people::PeopleShared::new()),
            phone_sign_in: Arc::new(phone_sign_in::PhoneShared::new()),
            playing,
            pack_editor: Arc::new(pack_editor::PackEditorShared::new()),
            pins: Arc::new(pins::PinsShared::new()),
            saved: Arc::new(saved::SavedShared::new()),
            profiles: Arc::new(profiles::ProfilesShared::new()),
            members: Arc::new(members::MembersShared::new()),
            room_files: Arc::new(room_files::RoomFilesShared::new()),
            room_info: Arc::new(room_info::RoomInfoShared::new()),
            mark_all_read: Arc::new(mark_all_read::MarkAllReadShared::new()),
            room_menu: Arc::new(room_menu::RoomMenuShared::new()),
            reminders: Arc::new(reminders::RemindersShared::new()),
            timeouts: Arc::new(timeouts::TimeoutsShared::new()),
            scheduled: Arc::new(scheduled::ScheduledShared::new()),
            search: Arc::new(search::SearchShared::new()),
            looking: presence_asks::Looking::default(),
            presence: Arc::new(presence::PresenceShared::new()),
            events,
            account,
            account_notify,
            accounts: Arc::new(accounts::AccountsShared::new()),
            calls_page,
            away_camera: away::AwayCamera::default(),
            camera_page,
            explore: Arc::new(explore::ExploreShared::new()),
            export: Arc::new(export::ExportShared::new()),
            find_server: Arc::new(find_server::FindServerShared::new()),
            forum: Arc::new(forum::ForumShared::new()),
            forward: Arc::new(forward::ForwardShared::new()),
            identity_reset: Arc::new(identity_reset::IdentityResetShared::new()),
            friends: Arc::new(friends::FriendsShared::new()),
            groups: Arc::new(groups::GroupsShared::new()),
            ignore: Arc::new(ignore::IgnoreShared::new()),
            space_rooms: Arc::new(space_rooms::SpaceRoomsShared::new()),
            invite_block: Arc::default(),
            join: Arc::new(join::JoinShared::new()),
            kept_drafts: Arc::new(kept_drafts::KeptDraftsShared::new()),
            key_check,
            keymap,
            keys: Arc::new(keys::KeysShared::new()),
            leave: Arc::new(leave::LeaveShared::new()),
            link_previews: Arc::new(link_previews::LinkPreviewsShared::new()),
            report: Arc::new(report::ReportShared::new()),
            own_sounds,
            status_end,
            show_media: Arc::new(show_media::ShowMediaShared::new()),
            moderation: Arc::new(moderation::ModerationShared::new()),
            voice_page,
            #[cfg(not(target_arch = "wasm32"))]
            network_page,
            #[cfg(not(target_arch = "wasm32"))]
            obs_page,
        };
        core.hide_details_while_streaming();
        core.go_quiet_while_locked();
        (core, Session::signed_out())
    }

    /// Streamer mode hides the user's own details on the pages that show them.
    fn hide_details_while_streaming(&self) {
        let (account, sessions) = (Arc::clone(&self.account), Arc::clone(&self.sessions));
        let accounts = Arc::clone(&self.accounts);
        self.events.streamer().tell(Box::new(move |hidden| {
            account.hide(hidden);
            accounts.hide(hidden);
            sessions.hide(hidden);
        }));
    }

    /// What goes on outside the windows the lock covers stops with it: a message read aloud,
    /// the voice message or video that plays, what is being recorded for a chat, the list of the
    /// people in the call, and somebody else's use of the mouse and keyboard.
    fn go_quiet_while_locked(&self) {
        let read_aloud = Arc::clone(&self.read_aloud);
        let page = Arc::clone(&self.calls_page);
        let calls = Arc::clone(&self.calls);
        let rest = self.media.rest();
        self.events.lock().tell(Box::new(move |locked| {
            page.locked(locked);
            if locked {
                // The card that takes it back is behind the lock.
                calls.take_back_control();
                read_aloud.stop();
                rest(calls.together().keeps());
            }
        }));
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
        self.rooms.arrange(room_filter::kept_in(&settings));
        self.space_folders.use_settings(&settings);
        self.appearance.publish(appearance_page::chosen(&settings));
        self.timeline.hide(appearance_page::hidden(&settings));
        self.kept_room.hide(appearance_page::hidden(&settings));
        self.hide_words(&settings.value().unwrap_or_default());
        self.events.use_settings(Arc::clone(&settings));
        self.account.use_settings(Arc::clone(&settings));
        self.account_notify.use_settings(Arc::clone(&settings));
        self.background.use_settings(Arc::clone(&settings));
        self.calls_page.use_settings(Arc::clone(&settings));
        self.speakers.apply_kept();
        self.camera_page.use_settings(Arc::clone(&settings));
        self.key_check.use_settings(Arc::clone(&settings));
        self.keymap.use_settings(Arc::clone(&settings));
        self.own_sounds.use_settings(Arc::clone(&settings));
        self.status_end.use_settings(Arc::clone(&settings));
        self.voice_page.use_settings(Arc::clone(&settings));
        #[cfg(not(target_arch = "wasm32"))]
        self.network_page.use_settings(Arc::clone(&settings));
        #[cfg(not(target_arch = "wasm32"))]
        self.obs_page.use_settings(Arc::clone(&settings));
        let core = Self { settings, ..self };
        core.show_time_as_chosen();
        core.cover_emoji_as_chosen();
        core
    }

    /// Tell times as the date and time page says from now on, in what is shown already too.
    pub(crate) fn show_time_as_chosen(&self) {
        let prefs = self
            .settings
            .value::<settings::sections::time::TimePrefs>()
            .unwrap_or_default();
        self.timeline.use_time(&prefs);
        self.thread.use_time(&prefs);
        self.kept_thread.use_time(&prefs);
        self.kept_room.use_time(&prefs);
        self.reminders.use_time(&prefs);
        self.scheduled.use_time(&prefs);
        self.thread_list.use_time(&prefs);
        self.forum.use_time(&prefs);
        self.search.use_time(&prefs);
        self.profiles.use_time(&prefs);
    }

    /// The core with the passphrase gate of the browser's secret store in front of session
    /// restore. Without it [`photon_api::vault::VaultApi::probe`] answers open at once.
    #[must_use]
    pub fn with_vault(self, port: Arc<dyn passphrase::VaultPort>) -> Self {
        self.vault.use_port(port);
        self
    }

    /// The core with its shortcuts written and matched for `style`: the platform's "Ctrl".
    /// What each action is bound to is kept.
    #[must_use]
    pub fn with_modifier_style(self, style: keymap::ModifierStyle) -> Self {
        self.keymap.use_style(style);
        self
    }

    /// The core timing the sounds' repeat gap, ringing calls, the wait for someone who left a
    /// direct call and the waits between restarts of a failed sync by `clock`, in place of the platform's.
    #[must_use]
    pub fn with_clock(self, clock: Arc<dyn runtime::KeyClock + Send + Sync>) -> Self {
        self.calls.use_clock(Arc::clone(&clock));
        self.sync.use_clock(Arc::clone(&clock));
        self.ring_in.use_clock(Arc::clone(&clock));
        self.ringing.use_clock(Arc::clone(&clock));
        self.call_reactions.use_clock(Arc::clone(&clock));
        self.events.use_clock(clock);
        self
    }

    /// Let the user choose a picture through `files` to show behind the panels, and show the one
    /// they chose.
    pub fn use_background_files(&self, files: &Arc<dyn background::BackgroundFiles>) {
        self.background.use_files(files);
    }

    /// Say on the notifications page whether they may show, as `leave` tells, and let the user
    /// be asked.
    pub fn use_notice_leave(&self, leave: Arc<dyn notice_leave::NoticeLeave>) {
        self.notice_leave.follow(leave, &self.settings);
    }

    /// Let the user choose sound files of their own through `files`, and play those they chose.
    pub fn use_sound_files(&self, files: Arc<dyn sounds::own::SoundFiles>) {
        self.own_sounds.use_files(files);
    }

    /// The one place this core's call lives. A frontend wires it to run call tasks, and
    /// drives a call it starts itself through it, so the view model has one writer.
    #[must_use]
    pub const fn calls(&self) -> &Arc<CallShared> {
        &self.calls
    }

    /// Have the last run end during `user`'s call in `room`, as a restart in a call would.
    #[cfg(feature = "fake")]
    pub fn cut_off_from(
        &self,
        user: &photon_api::UserId,
        room: &photon_api::RoomId,
        kind: photon_api::ringing::CallKind,
    ) {
        self.cut_off.joined(user, room, kind);
    }

    /// The device check before a call. A frontend hands it the devices, or none is offered.
    #[must_use]
    pub const fn device_checks(&self) -> &Arc<device_check::DeviceCheck> {
        &self.device_check
    }

    /// Offer to save the settings to a file and to take them from one, through `files`.
    pub fn use_settings_files(
        &self,
        files: Arc<dyn settings::sections::backup::SettingsFiles>,
    ) {
        self.backup.use_files(files, &self.settings);
    }

    /// Offer the switch that starts Photon at login, which `desktop` keeps.
    pub fn use_start_at_login(
        &self,
        desktop: Arc<dyn photon_platform::start_at_login::StartAtLogin>,
    ) {
        self.startup.use_desktop(desktop, &self.settings);
    }

    /// The speaker choice. A frontend hands it the platform's output, or none is offered.
    #[must_use]
    pub const fn speakers(&self) -> &Arc<speakers::Speakers> {
        &self.speakers
    }

    /// The platform hears all that the computer plays while a call's
    /// [`voice::PlayedReference`] wants it: offer to cancel the echo of other apps too.
    pub fn offer_all_sound_echo(&self) {
        self.voice_page.offer_all_sound();
    }

    /// Offer to save the last moments of the own screen share, to `folder`.
    pub fn offer_clips(&self, folder: std::path::PathBuf) {
        self.calls_page.offer_clips(folder);
    }

    /// Record calls with `recorder`, and offer to.
    pub fn use_recorder(&self, recorder: Arc<dyn photon_platform::recording::CallRecorder>) {
        self.calls.recording().use_recorder(recorder);
    }

    /// Hand files straight to people over `links`, and offer to.
    pub fn use_direct_links(&self, links: Arc<dyn photon_platform::direct_link::DirectLinks>) {
        self.direct_files.use_links(links);
    }

    /// Have `system` leave a call alone while the app is not in front.
    pub fn use_call_hold(&self, system: Arc<dyn photon_platform::call_hold::HoldCall>) {
        self.calls_page.use_call_hold(system);
    }

    /// Photon is in front of the user again, or no longer, on a phone. A call's camera is off
    /// while it is not.
    pub fn set_in_front(&self, in_front: bool) {
        self.away_camera.set_in_front(&self.calls, in_front);
    }

    /// Keep the screen on through calls with `desktop`, and offer the switch for it.
    pub fn use_stay_awake(&self, desktop: Arc<dyn photon_platform::awake::StayAwake>) {
        self.calls_page.use_stay_awake(desktop);
    }

    /// Record videos of the screen with `screen`, and offer to.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn use_screen_recording(&self, screen: Arc<dyn photon_platform::ScreenCaptureBackend>) {
        self.media.films.use_screen(screen);
    }

    /// Show the questions `chooser` is asked, for a screen capture with no picker of its own.
    pub fn use_source_chooser(&self, chooser: photon_platform::SourceChooser) {
        if self.source_chooser.set(chooser).is_err() {
            tracing::warn!("a source chooser is already in use, so the new one is not shown");
        }
    }

    /// Turn down what `apps` play while people in a call speak, and offer to.
    pub fn use_other_apps(&self, apps: Arc<dyn photon_platform::other_apps::OtherApps>) {
        self.calls_page.use_other_apps(apps);
    }

    /// Give other apps their own volume back for good, as Photon is about to quit. Returns
    /// once they have it.
    pub fn let_other_apps_be(&self) {
        self.calls_page.let_other_apps_be();
    }

    /// List the people in a call over other windows with `desktop`, and offer to.
    pub fn use_overlay(&self, desktop: Arc<dyn photon_platform::overlay::Overlay>) {
        self.calls_page.use_overlay(desktop);
    }

    /// Offer to lock Photon with a PIN kept in `secrets`, and lock now if one is set. Only for a
    /// frontend that covers every window while [`photon_api::app_lock::AppLockVm::locked`].
    pub fn use_lock_store(&self, secrets: app_lock::LockStore) {
        self.events.lock().use_store(secrets);
    }

    /// Lock Photon when `desktop` says that nobody is at the computer.
    pub fn use_idle_watch(&self, desktop: Arc<dyn photon_platform::IdleWatch>) {
        self.events.lock().use_idle_watch(desktop);
    }

    /// Offer the switch that opens `matrix:` links in Photon, which `desktop` keeps.
    pub fn use_matrix_links(
        &self,
        desktop: Arc<dyn photon_platform::matrix_links::MatrixLinks>,
    ) {
        self.startup.use_matrix_links(desktop, &self.settings);
    }

    /// The name for a window or a browser's tab: what is unread over every room, then Photon's.
    #[must_use]
    pub fn window_title(&self) -> String {
        self.tray.window_title()
    }

    /// Offer an icon in `tray`, and show it if the user switched it on before.
    pub fn use_tray(&self, tray: Arc<dyn photon_platform::tray::Tray>) {
        self.tray.use_tray(tray);
        self.startup.show_tray(&self.settings);
    }

    /// Have the calls page turn `audio`, the switch the platform's call audio follows, and
    /// offer it to the user.
    pub fn use_even_loudness(&self, audio: photon_platform::loudness::EvenLoudness) {
        self.calls_page.use_even_loudness(audio);
    }

    /// Have the calls page turn `audio`, the places the platform's call audio plays people
    /// from, on and off, and offer it to the user.
    pub fn use_voice_places(&self, audio: photon_platform::voice_places::VoicePlaces) {
        self.calls_page.use_voice_places(audio);
    }

    /// Ask `desktop` whether Do Not Disturb is on before a mention or a call makes a sound.
    pub fn use_do_not_disturb(
        &self,
        desktop: Arc<dyn photon_platform::do_not_disturb::DoNotDisturb>,
    ) {
        self.events.use_desktop(desktop);
    }

    /// The network page. A frontend that offers the choice shows it with
    /// [`settings::sections::network::NetworkPage::start`].
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub const fn network_page(&self) -> &Arc<settings::sections::network::NetworkPage> {
        &self.network_page
    }

    /// The OBS page, which keeps what the call's OBS share reads. A frontend hands it the
    /// secret store and a runtime with [`settings::sections::obs::ObsPage::start`].
    #[cfg(not(target_arch = "wasm32"))]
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

/// The in-memory back-end for tests: it has no network, no disk and no devices.
#[cfg(feature = "fake")]
pub use client_port::{
    FAKE_CAMERAS, FAKE_MICROPHONES, FAKE_SHARE_AUDIO, FakeCallBuilder, FakeCallCommand, FakePort,
    OpenGate,
};

/// The real core over fakes. There is no second implementation of the contracts (FR-024).
#[cfg(feature = "fake")]
pub type FakeCore = Core<FakePort>;
