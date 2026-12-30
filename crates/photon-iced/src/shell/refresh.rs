//! Copying the core's view-models into the GUI.
//!
//! [`Shell::refresh`] calls one `show_*` method per area, in alphabetical order, and each
//! remembers in [`Shown`] the version it last copied. A new area adds a field to `Shown`, a
//! line to `refresh` and its own method, each at its sorted place, so lanes that add areas
//! touch different lines.

use std::collections::HashSet;
use std::sync::Arc;

use iced::Task;
use iced::time::Instant;
use photon_api::Frontend;
use photon_api::PhotonCore;
use photon_api::RoomId;
use photon_api::encryption::direct_person;
use photon_api::frontend::CallView;
use photon_api::frontend::CameraEffectsView;
use photon_api::frontend::DeviceCheckView;
use photon_api::video_recording::FilmSource;
use photon_api::frontend::EncryptionView;
use photon_api::frontend::KeymapView;
use photon_api::frontend::MembersView;
use photon_api::frontend::ProfileView;
use photon_api::frontend::CallReactionsView;
use photon_api::frontend::RingingView;
use photon_api::frontend::RoomListView;
use photon_api::frontend::ScreenShareView;
use photon_api::frontend::SettingsView;
use photon_api::frontend::SignInView;
use photon_api::frontend::TimelineView;
use photon_api::frontend::VoiceView;
use photon_api::rooms::RoomOpenState;
use photon_api::session::SessionState;
use photon_api::settings::Appearance;

use super::Held;
use super::Message;
use super::Shell;
use crate::send_files::At;
use crate::thread_window::OwnWindow;
use crate::playing::Clock;
use crate::timeline::Covers;

/// The view-model versions the GUI last showed, one per area; `None` before the first copy.
// Fields stay in alphabetical order, like the `show_*` calls in `refresh`.
#[derive(Debug, Default)]
#[deny(clippy::arbitrary_source_item_ordering)]
pub(super) struct Shown {
    accounts: Seen,
    app_lock: Seen,
    /// How large everything is drawn, to tell what a change makes of the window.
    appearance: Seen<Appearance>,
    background: Seen,
    call: Seen,
    call_groups: Seen,
    call_prefs: Seen,
    call_reactions: Seen,
    call_stage: Seen,
    call_trust: Seen,
    camera_effects: Seen,
    captions: Seen,
    connection: Seen,
    /// The choice of pictures, the room list, the timeline and the files page.
    covers: Seen<[u64; 6]>,
    device_check: Seen,
    direct_files: Seen,
    drafted_rooms: Seen,
    edits: Seen,
    encryption: Seen,
    explore: Seen,
    export: Seen,
    find_server: Seen,
    forum: Seen,
    forward: Seen,
    friends: Seen,
    groups: Seen,
    identity_reset: Seen,
    ignored: Seen,
    join: Seen,
    key_check: Seen,
    /// The keymap the shortcuts match key presses against.
    keymap: Seen,
    keys: Seen,
    leave: Seen,
    link_device: Seen,
    link_previews: Seen,
    mark_all_read: Seen,
    me: Seen,
    members: Seen,
    mentions: Seen,
    moderation: Seen,
    muted: Seen,
    my_presence: Seen,
    nav: Seen,
    new_sessions: Seen,
    outgoing: Seen,
    /// Whether own messages stand out, and the session's version.
    own_messages: Seen<(bool, u64)>,
    pack_editor: Seen,
    people: Seen,
    phone_sign_in: Seen,
    pins: Seen,
    profile: Seen,
    read_aloud: Seen,
    recording: Seen,
    reminders: Seen,
    removed: Seen,
    report: Seen,
    ringing: Seen,
    room_files: Seen,
    room_info: Seen,
    room_menu: Seen,
    /// How many rows the room list last had, so a change of count is logged once.
    room_rows: Seen<usize>,
    room_window: Seen,
    /// The room list's and the rooms view-model's versions.
    rooms: Seen<(u64, u64)>,
    saved: Seen,
    scheduled: Seen,
    search: Seen,
    session: Seen,
    sessions: Seen,
    settings: Seen,
    share_clip: Seen,
    sign_out: Seen,
    source: Seen,
    space_folders: Seen,
    space_rooms: Seen,
    status_end: Seen,
    sync: Seen,
    text_file: Seen,
    thread_list: Seen,
    thread_window: Seen,
    /// The timeline's and the open thread's versions.
    timeline: Seen<(u64, u64)>,
    together: Seen,
    translations: Seen,
    vault: Seen,
    video_recording: Seen,
    videos: Seen,
    voice: Seen,
    voice_messages: Seen,
    voice_recording: Seen,
    voice_texts: Seen,
    /// The timeline's version, for the watch party's message cards.
    watch: Seen,
}

impl Shown {
    /// Copy the mention list again at the next refresh: the picker now follows another draft.
    pub(super) fn reshow_mentions(&mut self) {
        self.mentions = Seen::default();
    }
}

/// The version of one view-model the GUI last showed.
#[derive(Debug)]
struct Seen<V = u64>(Option<V>);

impl<V> Default for Seen<V> {
    fn default() -> Self {
        Self(None)
    }
}

impl<V: PartialEq> Seen<V> {
    /// Whether `version` is new to the GUI; remembers it as shown.
    fn moved(&mut self, version: V) -> bool {
        if self.0.as_ref() == Some(&version) {
            return false;
        }
        self.0 = Some(version);
        true
    }
}

impl<C: PhotonCore> Shell<C> {
    /// Copy each view-model the core changed into the GUI.
    #[tracing::instrument(name = "iced.refresh", level = "trace", skip_all)]
    pub(super) fn refresh(&mut self) {
        self.show_app_lock();
        self.show_appearance();
        self.show_own_messages();
        self.show_background();
        self.show_call();
        self.show_call_frames();
        self.show_call_prefs();
        self.show_camera_effects();
        self.show_connection();
        self.show_device_check();
        self.show_direct_files();
        self.show_drafted_rooms();
        self.show_encryption();
        self.show_explore();
        self.show_export();
        self.show_find_server();
        self.show_forum();
        self.show_forward();
        self.show_identity_reset();
        self.show_friends();
        self.show_groups();
        self.show_room_packs();
        self.show_ignored();
        self.show_muted();
        self.show_join();
        self.show_keymap();
        self.show_key_check();
        self.show_keys();
        self.show_leave();
        self.show_link_previews();
        self.show_link_device();
        self.show_report();
        self.show_mark_all_read();
        self.show_members();
        self.show_mentions();
        self.show_moderation();
        self.show_my_presence();
        self.show_nav();
        self.show_new_sessions();
        self.show_people();
        self.show_phone_sign_in();
        self.show_pins();
        self.show_profile();
        self.show_reminders();
        self.show_removed();
        self.show_call_reactions();
        self.show_call_stage();
        self.show_call_trust();
        self.show_read_aloud();
        self.show_translations();
        self.show_captions();
        self.show_recording();
        self.show_share_clip();
        self.show_share_picker();
        self.show_ring_in();
        self.show_ringing();
        self.show_room_files();
        self.show_room_info();
        self.show_space_rooms();
        self.show_room_menu();
        self.show_rooms();
        self.show_scheduled();
        self.show_saved();
        self.show_search();
        self.show_session();
        self.show_accounts();
        self.show_sessions();
        self.show_settings();
        self.show_shrinking();
        self.show_sign_out();
        self.show_edits();
        self.show_source();
        self.show_text_file();
        self.show_space_folders();
        self.show_streamer();
        self.show_switcher();
        self.show_sync();
        self.show_tile_sights();
        self.show_thread_list();
        self.show_room_window();
        self.show_thread_window();
        self.show_timeline();
        // Once the list and the open room are shown.
        self.show_unread_threads();
        self.show_together();
        self.show_covers();
        self.show_vault();
        self.show_video_recording();
        self.show_videos();
        self.show_voice();
        self.show_voice_messages();
        self.show_voice_recording();
        self.show_voice_places();
        self.show_watch();
        self.gui.pictures().settle();
    }

    /// Light or dark windows were chosen for the whole computer.
    pub(super) fn system_theme(&mut self, mode: iced::theme::Mode) -> Task<super::Message> {
        self.light_computer = mode == iced::theme::Mode::Light;
        self.colour();
        Task::none()
    }

    /// Draw in the look and the accent that are chosen.
    fn colour(&mut self) {
        let chosen = *self.core.appearance().snapshot();
        let look = chosen.look.on(self.light_computer);
        self.theme = crate::look::theme_with(look, chosen.accent);
    }

    fn show_app_lock(&mut self) {
        let lock = self.core.app_lock();
        let version = lock.version();
        if !self.shown.app_lock.moved(version) {
            return;
        }
        let was = self.gui.app_lock.is_locked();
        self.gui.app_lock.show(lock.snapshot());
        if self.gui.app_lock.is_locked() != was {
            // Nobody reads a room behind the lock: its messages notify, and stay unread.
            self.tell_focus();
        }
        tracing::debug!(version, "showed the lock");
    }

    /// Larger text leaves room for less in the same window: the panels are placed again.
    fn show_appearance(&mut self) {
        let appearance = *self.core.appearance().snapshot();
        let before = self.shown.appearance.0;
        if !self.shown.appearance.moved(appearance) {
            return;
        }
        self.colour();
        let messages = self.gui.timeline_area();
        messages.show_compact(appearance.compact);
        messages.show_message_size(appearance.message_size);
        for which in [OwnWindow::Room, OwnWindow::Thread] {
            let window = self.gui.own_window(which);
            window.timeline.show_compact(appearance.compact);
            window.composer.enter_sends(appearance.enter_sends);
        }
        self.gui
            .timeline_area()
            .show_name_colours(appearance.name_colours);
        let clock = if appearance.moving_emoji { Clock::Shared } else { Clock::Still };
        self.gui.timeline_area().emoji_clock = clock.awake(self.focused);
        self.gui.composer_area().enter_sends(appearance.enter_sends);
        if let Some(before) = before {
            let room = before.scale() / appearance.scale();
            self.gui.panels.rescaled(room);
        }
    }

    /// How many threads of the open room have replies not read yet, by the room's row.
    fn show_unread_threads(&mut self) {
        let row = self
            .gui
            .timeline
            .room()
            .and_then(|room| self.gui.room_list.row(room));
        let unread = row.map_or(0, |row| row.unread_threads);
        self.gui.timeline.unread_threads = unread;
    }

    /// Whose messages stand out: the account's that is signed in, if it is to.
    fn show_own_messages(&mut self) {
        let wanted = self.core.appearance().snapshot().own_messages;
        let session = self.core.session();
        if self.shown.own_messages.moved((wanted, session.version())) {
            let session = session.snapshot();
            let user = session.user.as_ref().filter(|_| wanted);
            self.gui.timeline_area().show_own(user.map(|user| user.user_id.clone()));
        }
    }

    /// Read the connection of whoever's card is open on the stage, and show it there.
    fn show_connection(&mut self) {
        self.core.watch_connection(self.gui.call().open_card());
        let connection = self.core.connection();
        if self.shown.connection.moved(connection.version()) {
            self.gui
                .call()
                .show_connection(connection.snapshot().as_ref().as_ref());
        }
    }

    fn show_background(&mut self) {
        let background = self.core.background();
        let version = background.version();
        if self.shown.background.moved(version) {
            let shown = background.snapshot();
            let picture = shown.as_ref().as_ref();
            self.background = picture
                .map(|shown| crate::media::handle_from(shown.width, shown.height, &shown.rgba));
        }
    }

    /// Leave the user's own details out while streamer mode hides them.
    fn show_streamer(&mut self) {
        let hidden = *self.core.details_hidden().snapshot();
        self.gui.encryption.hidden = hidden;
        self.gui.profile.hidden = hidden;
    }

    fn show_call(&mut self) {
        let call = self.core.call();
        let version = call.version();
        if self.shown.call.moved(version) {
            let shown = call.snapshot();
            self.gui.call().show_call(&shown);
            self.gui.call().show_missing_servers(&shown.missing_servers);
            // The share area draws the user's own share from what the core shows it.
            self.gui
                .screen_share
                .show_share(shown.local_share.as_ref());
            self.gui
                .screen_share
                .show_share_prompt(shown.share_prompt.as_ref());
            tracing::debug!(version, "showed call");
        }
    }

    /// Hand the call's newest video frames to the call area. Not gated on a version: a new
    /// frame wakes the UI without moving any view-model.
    pub(super) fn show_call_frames(&mut self) {
        self.gui.call_area().settle_frames();
        self.core.show_frames(self.gui.call().frames());
    }

    /// Copy the call settings into the call area when they changed.
    fn show_call_prefs(&mut self) {
        let prefs = self.core.call_prefs();
        if self.shown.call_prefs.moved(prefs.version()) {
            self.gui.call().show_prefs(&prefs.snapshot());
        }
    }

    fn show_camera_effects(&mut self) {
        let effects = self.core.camera_effects();
        if self.shown.camera_effects.moved(effects.version()) {
            self.gui
                .camera_effects()
                .show_camera_effects(&effects.snapshot());
        }
    }

    fn show_device_check(&mut self) {
        let check = self.core.device_check();
        if self.shown.device_check.moved(check.version()) {
            self.gui
                .device_check()
                .show_device_check(check.snapshot().as_ref().as_ref());
        }
    }

    fn show_drafted_rooms(&mut self) {
        let drafted = self.core.drafted_rooms();
        if self.shown.drafted_rooms.moved(drafted.version()) {
            self.gui.room_list.show_drafted(drafted.snapshot());
        }
    }

    fn show_encryption(&mut self) {
        let encryption = self.core.encryption();
        let version = encryption.version();
        if self.shown.encryption.moved(version) {
            self.gui
                .encryption()
                .show_encryption(&encryption.snapshot());
            tracing::debug!(version, "showed encryption");
        }
    }

    fn show_export(&mut self) {
        let card = self.core.exporting();
        if self.shown.export.moved(card.version()) {
            self.gui.export.show(card.snapshot().as_ref().as_ref());
        }
    }

    fn show_explore(&mut self) {
        let list = self.core.exploring();
        let version = list.version();
        if self.shown.explore.moved(version) {
            self.gui.explore.show(list.snapshot().as_ref().as_ref());
            tracing::debug!(version, "showed the explore card");
        }
    }

    fn show_find_server(&mut self) {
        let found = self.core.server_found();
        let version = found.version();
        if self.shown.find_server.moved(version) {
            self.gui.sign_in_area().show_server(&found.snapshot());
            tracing::debug!(version, "showed where finding the server stands");
        }
    }

    fn show_forum(&mut self) {
        let forum = self.core.forum();
        if self.shown.forum.moved(forum.version()) {
            self.gui.forum.show(forum.snapshot().as_ref().as_ref());
        }
    }

    fn show_forward(&mut self) {
        let card = self.core.forwarding();
        let version = card.version();
        if self.shown.forward.moved(version) {
            self.gui.forward.show(card.snapshot().as_ref().as_ref());
            tracing::debug!(version, "showed the forward card");
        }
    }

    fn show_edits(&mut self) {
        let card = self.core.edits();
        let version = card.version();
        if self.shown.edits.moved(version) {
            self.gui.edits.show(card.snapshot().as_ref().as_ref());
            tracing::debug!(version, "showed a message's edits");
        }
    }

    fn show_identity_reset(&mut self) {
        let card = self.core.identity_reset();
        let version = card.version();
        if self.shown.identity_reset.moved(version) {
            self.gui.identity_reset.show(card.snapshot().as_ref().as_ref());
            tracing::debug!(version, "showed the identity reset");
        }
    }

    fn show_source(&mut self) {
        let card = self.core.source();
        let version = card.version();
        if self.shown.source.moved(version) {
            self.gui.source.show(card.snapshot().as_ref().as_ref());
            tracing::debug!(version, "showed a message's source");
        }
    }

    fn show_text_file(&mut self) {
        let card = self.core.text_file();
        let version = card.version();
        if self.shown.text_file.moved(version) {
            self.gui.text_file.show(card.snapshot().as_ref().as_ref());
            tracing::debug!(version, "showed a text file");
        }
    }

    fn show_join(&mut self) {
        let card = self.core.joining();
        let version = card.version();
        if self.shown.join.moved(version) {
            self.gui.join.show(card.snapshot().as_ref().as_ref());
            tracing::debug!(version, "showed the join card");
        }
    }

    fn show_keymap(&mut self) {
        let keymap = self.core.keymap();
        let version = keymap.version();
        if self.shown.keymap.moved(version) {
            let keymap = keymap.snapshot();
            self.gui.keymap().show_keymap(&keymap);
            self.gui.room_list.show_keys(&keymap);
            self.gui.timeline_area().show_keys(&keymap);
            tracing::debug!(version, "showed keymap");
        }
    }

    fn show_report(&mut self) {
        let card = self.core.reporting();
        let version = card.version();
        if self.shown.report.moved(version) {
            self.gui.report.show(card.snapshot().as_ref().as_ref());
            tracing::debug!(version, "showed the report card");
        }
    }

    fn show_friends(&mut self) {
        let friends = self.core.friends();
        let version = friends.version();
        if self.shown.friends.moved(version) {
            let area = &mut self.gui.profile_area_mut().friends;
            area.show(&friends.snapshot());
            tracing::debug!(version, "showed the friends");
        }
    }

    fn show_ignored(&mut self) {
        let ignored = self.core.ignored();
        let version = ignored.version();
        if self.shown.ignored.moved(version) {
            let area = &mut self.gui.profile_area_mut().ignore;
            area.show(&ignored.snapshot());
            tracing::debug!(version, "showed who is ignored");
        }
    }

    fn show_key_check(&mut self) {
        let check = self.core.key_check();
        let version = check.version();
        if self.shown.key_check.moved(version) {
            self.gui.key_check.show(*check.snapshot());
            tracing::debug!(version, "showed the check of the recovery key");
        }
    }

    fn show_muted(&mut self) {
        let muted = self.core.muted_people();
        let version = muted.version();
        if self.shown.muted.moved(version) {
            let area = &mut self.gui.profile_area_mut().muted;
            area.show(&muted.snapshot());
            tracing::debug!(version, "showed who is muted");
        }
    }

    fn show_keys(&mut self) {
        let keys = self.core.keys();
        let version = keys.version();
        if self.shown.keys.moved(version) {
            self.gui.keys.show(&keys.snapshot());
            tracing::debug!(version, "showed the keys");
        }
    }

    fn show_leave(&mut self) {
        let card = self.core.leaving();
        let version = card.version();
        if self.shown.leave.moved(version) {
            self.gui.leave.show(card.snapshot().as_ref().as_ref());
            tracing::debug!(version, "showed the leave card");
        }
    }

    fn show_link_device(&mut self) {
        let card = self.core.link_device();
        let version = card.version();
        if self.shown.link_device.moved(version) {
            self.gui.link_device.show(card.snapshot().as_ref().as_ref());
            tracing::debug!(version, "showed the card that links a device");
        }
    }

    fn show_members(&mut self) {
        let members = self.core.members();
        let version = members.version();
        if self.shown.members.moved(version) {
            self.gui
                .members()
                .show_members(members.snapshot().as_ref().as_ref());
            tracing::debug!(version, "showed member list");
        }
    }

    fn show_mentions(&mut self) {
        let mentions = self.core.mentions();
        let version = mentions.version();
        if self.shown.mentions.moved(version) {
            let shown = mentions.snapshot();
            self.gui.mentions_area().show(&shown);
            self.gui.room_window.mentions.show(&shown);
            self.gui.thread_window.mentions.show(&shown);
            tracing::debug!(version, "showed mention list");
        }
    }

    /// The rail, and the slice of the room list its entry picks.
    fn show_nav(&mut self) {
        let nav = self.core.navigation();
        if self.shown.nav.moved(nav.version()) {
            self.gui.show_nav(&nav.snapshot());
            self.show_room_spaces();
        }
    }

    /// The folders of spaces, for the rail and the card that changes them.
    fn show_space_folders(&mut self) {
        let folders = self.core.space_folders();
        if self.shown.space_folders.moved(folders.version()) {
            self.gui.rail.show_folders(folders.snapshot());
        }
    }

    /// One's own presence, for one's own card's picker.
    fn show_my_presence(&mut self) {
        let mine = self.core.my_presence();
        if self.shown.my_presence.moved(mine.version()) {
            self.gui.profile.show_my_presence(&mine.snapshot());
            self.gui.own.show_presence(mine.snapshot());
        }
        let me = self.core.me();
        if self.shown.me.moved(me.version()) {
            self.gui.own.show_me(me.snapshot());
        }
        let end = self.core.status_end();
        if self.shown.status_end.moved(end.version()) {
            self.gui.profile.show_status_end(&end.snapshot());
        }
    }

    fn show_scheduled(&mut self) {
        let scheduled = self.core.scheduled();
        if self.shown.scheduled.moved(scheduled.version()) {
            let scheduled = scheduled.snapshot();
            self.gui.composer_area().show_waiting(scheduled.summary());
            self.gui.send_later.show(scheduled);
            self.look_for_due();
        }
    }

    fn show_share_picker(&mut self) {
        self.gui.share_picker.show(self.core.share_question());
    }

    fn show_reminders(&mut self) {
        let reminders = self.core.reminders();
        if self.shown.reminders.moved(reminders.version()) {
            self.gui.timeline_area().saved.show_reminders(reminders.snapshot());
            self.look_for_reminders();
        }
    }

    fn show_saved(&mut self) {
        let saved = self.core.saved();
        if self.shown.saved.moved(saved.version()) {
            self.gui.timeline_area().saved.show(&saved.snapshot());
        }
    }

    fn show_search(&mut self) {
        let search = self.core.search();
        if self.shown.search.moved(search.version()) {
            self.gui.search.show(search.snapshot().as_ref().as_ref());
        }
    }

    fn show_people(&mut self) {
        let people = self.core.people();
        if self.shown.people.moved(people.version()) {
            let people = people.snapshot();
            self.gui.dialogs.show_people(&people);
            self.gui.room_info.show_people(&people);
        }
    }

    fn show_link_previews(&mut self) {
        let previews = self.core.link_previews();
        if self.shown.link_previews.moved(previews.version()) {
            self.gui.timeline_area().previews = previews.snapshot().as_ref().clone();
        }
    }

    fn show_phone_sign_in(&mut self) {
        let step = self.core.phone_sign_in();
        let version = step.version();
        if self.shown.phone_sign_in.moved(version) {
            let area = &mut self.gui.sign_in_area().phone;
            area.show(step.snapshot().as_ref().as_ref());
            tracing::debug!(version, "showed the sign-in with a phone");
        }
    }

    fn show_pins(&mut self) {
        let pinned = self.core.pinned();
        if self.shown.pins.moved(pinned.version()) {
            let pinned = pinned.snapshot();
            self.gui.timeline_area().pins.show(pinned.as_ref().as_ref());
        }
    }

    fn show_groups(&mut self) {
        let person = self.core.groups();
        if self.shown.groups.moved(person.version()) {
            let area = &mut self.gui.profile_area_mut().groups;
            area.show(person.snapshot().as_ref().as_ref());
        }
    }

    fn show_room_packs(&mut self) {
        let packs = self.core.room_packs();
        if self.shown.pack_editor.moved(packs.version()) {
            let packs = packs.snapshot();
            self.gui.pack_editor.show(packs.as_ref().as_ref());
        }
    }

    fn show_moderation(&mut self) {
        let person = self.core.moderation();
        let version = person.version();
        if self.shown.moderation.moved(version) {
            let area = &mut self.gui.profile_area_mut().moderation;
            area.show(person.snapshot().as_ref().as_ref());
            tracing::debug!(version, "showed someone's place in the room");
        }
    }

    fn show_profile(&mut self) {
        let card = self.core.profile_card();
        let version = card.version();
        if self.shown.profile.moved(version) {
            self.gui
                .profile()
                .show_profile(card.snapshot().as_ref().as_ref());
            tracing::debug!(version, "showed profile card");
        }
    }

    fn show_call_stage(&mut self) {
        let stage = self.core.stage();
        if self.shown.call_stage.moved(stage.version()) {
            self.gui.call_area().show_call_stage(&stage.snapshot());
        }
        let groups = self.core.breakout();
        if self.shown.call_groups.moved(groups.version()) {
            self.gui.call_area().show_breakout(&groups.snapshot());
        }
    }

    fn show_call_reactions(&mut self) {
        let reactions = self.core.call_reactions();
        let version = reactions.version();
        if self.shown.call_reactions.moved(version) {
            self.gui
                .call_reactions()
                .show_call_reactions(&reactions.snapshot());
            tracing::debug!(version, "showed the call's hands and emoji");
        }
    }

    fn show_translations(&mut self) {
        let vm = self.core.translations();
        if self.shown.translations.moved(vm.version()) {
            let vm = vm.snapshot();
            self.gui.timeline_area().translations.show(vm.as_ref().clone());
        }
    }

    fn show_read_aloud(&mut self) {
        let vm = self.core.read_aloud();
        if self.shown.read_aloud.moved(vm.version()) {
            let vm = vm.snapshot();
            self.gui.timeline_area().aloud.show(vm.as_ref().clone());
        }
    }

    fn show_call_trust(&mut self) {
        let trust = self.core.call_trust();
        if self.shown.call_trust.moved(trust.version()) {
            self.gui.call().show_call_trust(&trust.snapshot());
        }
        // After a new call cleared the stage, too.
        let may = self.core.may_take_out();
        self.gui.call_area().show_may_take_out(may);
        let may_lock = self.core.may_lock_call();
        self.gui.call_area().show_may_lock(may_lock);
    }

    fn show_share_clip(&mut self) {
        let clip = self.core.share_clip();
        if self.shown.share_clip.moved(clip.version()) {
            self.gui.call_area().show_clip(&clip.snapshot());
        }
    }

    fn show_captions(&mut self) {
        let captions = self.core.captions();
        let version = captions.version();
        if self.shown.captions.moved(version) {
            self.gui.call_area().show_captions(&captions.snapshot());
        }
    }

    fn show_recording(&mut self) {
        let recording = self.core.recording();
        let version = recording.version();
        if self.shown.recording.moved(version) {
            self.gui.call_area().show_recording(&recording.snapshot());
            tracing::debug!(version, "showed the call's recording");
        }
    }

    fn show_ringing(&mut self) {
        let ringing = self.core.ringing();
        let version = ringing.version();
        if self.shown.ringing.moved(version) {
            self.gui.ringing().show_ringing(&ringing.snapshot());
            tracing::debug!(version, "showed ringing calls");
        }
        let outgoing = self.core.outgoing_call();
        let version = outgoing.version();
        if self.shown.outgoing.moved(version) {
            let call = outgoing.snapshot();
            self.gui.ringing().show_outgoing(call.as_ref().as_ref());
            tracing::debug!(version, "showed the call this user started");
        }
    }

    fn show_together(&mut self) {
        let shown = self.core.watching_together();
        if self.shown.together.moved(shown.version()) {
            self.gui.show_together(shown.snapshot().as_ref().as_ref());
        }
        // A video can be shown to a call of its own room alone.
        let here = self.joined.is_some()
            && self.core.timeline().snapshot().room == self.core.call().snapshot().room;
        self.gui.timeline_area().videos.to_call = here;
    }

    fn show_room_files(&mut self) {
        let page = self.core.room_files();
        let version = page.version();
        if self.shown.room_files.moved(version) {
            let shown = page.snapshot();
            self.gui.room_files.show(shown.as_ref().as_ref());
            tracing::debug!(version, "showed the files page");
        }
    }

    fn show_room_info(&mut self) {
        let panel = self.core.room_info();
        let version = panel.version();
        if self.shown.room_info.moved(version) {
            self.gui.room_info.show(panel.snapshot().as_ref().as_ref());
            self.show_room_spaces();
            tracing::debug!(version, "showed the room panel");
        }
    }

    fn show_space_rooms(&mut self) {
        let list = self.core.space_rooms();
        let version = list.version();
        if self.shown.space_rooms.moved(version) {
            self.gui.space_rooms.show(list.snapshot().as_ref().as_ref());
            self.find_rooms_to_add();
            tracing::debug!(version, "showed the space's rooms");
        }
    }

    fn show_mark_all_read(&mut self) {
        let marking = self.core.mark_all_read();
        if self.shown.mark_all_read.moved(marking.version()) {
            self.gui
                .room_list
                .show_marking(marking.snapshot().as_ref().clone());
        }
    }

    fn show_direct_files(&mut self) {
        let files = self.core.direct_files();
        if self.shown.direct_files.moved(files.version()) {
            let files = files.snapshot();
            self.gui.room_list.show_direct_files(files.as_ref().clone());
        }
    }

    /// The rooms the user was removed from. The core closed one that was open.
    fn show_removed(&mut self) {
        let removed = self.core.removed();
        if !self.shown.removed.moved(removed.version()) {
            return;
        }
        let notices = removed.snapshot();
        let gone = |open: &RoomId| notices.iter().any(|notice| notice.room == *open);
        if self.gui.open_room.as_ref().is_some_and(gone) {
            self.gui.open_room = None;
            self.gui.composer.close();
        }
        self.gui.room_list.show_removed(notices.as_ref().clone());
    }

    fn show_room_menu(&mut self) {
        let menu = self.core.room_menu();
        let version = menu.version();
        if self.shown.room_menu.moved(version) {
            self.gui.room_list.show_menu(menu.snapshot().as_ref().clone());
            tracing::debug!(version, "showed the room menu");
        }
    }

    /// The room list, and the person a direct chat open on screen is with, whom the
    /// encryption panel verifies.
    fn show_rooms(&mut self) {
        let (list, rooms) = (self.core.room_list(), self.core.rooms());
        if !self.shown.rooms.moved((list.version(), rooms.version())) {
            return;
        }
        let rows = list.snapshot();
        let shown = rooms.snapshot();
        self.gui.room_list().show_rooms(&rows, &shown);
        self.show_room_spaces();
        let open = match &shown.open {
            RoomOpenState::Open { room } => Some(room.as_str()),
            _ => None,
        };
        self.gui
            .encryption_area()
            .show_person(direct_person(open, &rows));
        if self.shown.room_rows.moved(rows.len()) {
            tracing::info!(rows = rows.len(), "room list rows changed");
        }
    }

    fn show_session(&mut self) {
        let session = self.core.session();
        let version = session.version();
        if self.shown.session.moved(version) {
            let session = session.snapshot();
            self.gui.sign_in().show_session(&session);
            let form = matches!(
                session.state,
                SessionState::SignedOut | SessionState::Failed(_)
            );
            if form && let Some(server) = self.core.last_server() {
                self.gui.sign_in_area().offer_server(&server);
            }
            // Between a sign-out and the next sign-in there is nothing to read yet.
            if !matches!(session.state, SessionState::SigningIn | SessionState::SigningOut) {
                self.core.read_accounts();
            }
            tracing::debug!(version, "showed session");
        }
    }

    /// Whether the homeserver is reached.
    fn show_sync(&mut self) {
        let sync = self.core.sync();
        let version = sync.version();
        if self.shown.sync.moved(version) {
            self.gui.banner_area().show(sync.snapshot().banner());
            tracing::debug!(version, "showed the state of sync");
        }
    }

    fn show_accounts(&mut self) {
        let accounts = self.core.accounts();
        if self.shown.accounts.moved(accounts.version()) {
            self.gui.accounts.show(&accounts.snapshot());
        }
    }

    fn show_new_sessions(&mut self) {
        let sessions = self.core.new_sessions();
        let version = sessions.version();
        if self.shown.new_sessions.moved(version) {
            self.gui.new_sessions = std::sync::Arc::clone(&sessions.snapshot());
            tracing::debug!(version, "showed the new sessions");
        }
    }

    fn show_sessions(&mut self) {
        let list = self.core.sessions();
        let version = list.version();
        if self.shown.sessions.moved(version) {
            self.gui.sessions.show(list.snapshot().as_ref().as_ref());
            tracing::debug!(version, "showed the list of sessions");
        }
    }

    fn show_settings(&mut self) {
        let settings = self.core.settings();
        let version = settings.version();
        if self.shown.settings.moved(version) {
            self.gui.settings().show_settings(&settings.snapshot());
            // The skin tone may have changed.
            self.offer_quick_reactions();
            tracing::debug!(version, "showed settings");
        }
    }

    /// The sign-out card, and the account it names.
    fn show_sign_out(&mut self) {
        let card = self.core.sign_out_card();
        let version = card.version();
        if self.shown.sign_out.moved(version) {
            let user = self
                .core
                .session()
                .snapshot()
                .user
                .as_ref()
                .map(|user| user.user_id.to_string());
            self.gui.sign_out.show(*card.snapshot());
            self.gui.sign_out.show_user(user.as_deref());
            tracing::debug!(version, "showed the sign-out card");
        }
    }

    /// Which pictures of the open room are covered. After the timeline, which names the room.
    fn show_covers(&mut self) {
        let (media, list) = (self.core.show_media(), self.core.room_list());
        let (timeline, files) = (self.core.timeline(), self.core.room_files());
        let versions = [
            media.version(),
            list.version(),
            timeline.version(),
            files.version(),
            self.core.kept_thread().version(),
            self.core.kept_room().version(),
        ];
        if !self.shown.covers.moved(versions) {
            return;
        }
        let shown = timeline.snapshot();
        let rows = list.snapshot();
        let covers_in = |room: Option<&RoomId>| Covers {
            media: media.snapshot(),
            // A room that is not listed may be anyone's.
            public_room: rows
                .iter()
                .find(|row| Some(&row.id) == room)
                .is_none_or(|row| row.public),
        };
        let covers = covers_in(shown.room.as_ref());
        for which in [OwnWindow::Room, OwnWindow::Thread] {
            let window = &mut self.gui.own_window(which).timeline;
            let in_window = covers_in(window.room());
            window.show_covers(in_window);
        }
        self.gui.room_files.show_covers(covers.clone());
        let area = self.gui.timeline_area();
        area.show_covers(covers.clone());
        let covered: HashSet<Arc<str>> = shown
            .rows
            .iter()
            .filter(|row| area.covered(row))
            .map(|row| Arc::clone(&row.id))
            .collect();
        self.gui
            .viewer_area()
            .show_timeline(&shown, |row| covered.contains(&row.id));
        self.gui
            .viewer_area()
            .show_files(files.snapshot().as_ref().as_ref(), |file| {
                covers.covers_file(file)
            });
    }

    /// A picture was hidden or shown: fetch those that show now, and let go of the others.
    pub(super) fn picture_covered(&mut self) -> Task<Message> {
        self.shown.covers = Seen::default();
        self.refresh();
        self.load_pictures()
    }

    fn show_thread_list(&mut self) {
        let list = self.core.thread_list();
        if self.shown.thread_list.moved(list.version()) {
            self.gui.thread_list.show(list.snapshot().as_ref().as_ref());
        }
    }

    /// The room with a window of its own, and its field pointed at its draft.
    fn show_room_window(&mut self) {
        let kept = self.core.kept_room();
        let can_play = self.core.plays_videos();
        let window = &mut self.gui.room_window;
        window.timeline.videos.can_play = can_play;
        if !self.shown.room_window.moved(kept.version()) {
            return;
        }
        let kept = kept.snapshot();
        let rows = self.core.room_list().snapshot();
        window.show_room(&kept, rows.iter().find(|row| Some(&row.id) == kept.room.as_ref()));
        if let Some(room) = &kept.room {
            let id = self.core.composer_draft_id(room.as_str(), None);
            window.composer.point_at(&id, &self.core.draft(&id));
            window.composer.show_reply(self.core.reply(&id));
            window.mentions.bind(Some(id));
        }
        self.end_edit_of_deleted(At::Window(OwnWindow::Room), &kept.rows);
    }

    /// The thread with a window of its own, and its field pointed at its draft.
    fn show_thread_window(&mut self) {
        let thread = self.core.kept_thread();
        let can_play = self.core.plays_videos();
        let window = &mut self.gui.thread_window;
        window.timeline.videos.can_play = can_play;
        if !self.shown.thread_window.moved(thread.version()) {
            return;
        }
        let thread = thread.snapshot();
        let rows = self.core.room_list().snapshot();
        let row = rows.iter().find(|row| Some(&row.id) == thread.room.as_ref());
        window.show(&thread, row.map_or_default(|row| row.name.to_string()));
        if let (Some(room), Some(root)) = (&thread.room, &thread.root) {
            let id = self.core.composer_draft_id(room.as_str(), Some(root.as_str()));
            window.composer.point_at(&id, &self.core.draft(&id));
            window.mentions.bind(Some(id));
        }
        self.end_edit_of_deleted(At::Window(OwnWindow::Thread), &thread.rows);
    }

    /// The timeline and the open thread, and the composer pointed at the draft they show.
    fn show_timeline(&mut self) {
        let (timeline, thread) = (self.core.timeline(), self.core.thread());
        let versions = (timeline.version(), thread.version());
        if !self.shown.timeline.moved(versions) {
            return;
        }
        let shown = timeline.snapshot();
        self.gui.timeline().show_timeline(&shown);
        let thread = thread.snapshot();
        self.gui.timeline_area().show_thread(&thread);
        let rows = shown.rows.iter().chain(thread.rows.iter());
        self.gui.timeline_area().videos.keep_shown(rows);
        self.point_composer(shown.room.as_ref());
        self.end_edit_of_deleted(At::Main, &shown.rows);
        self.end_edit_of_deleted(At::Main, &thread.rows);
        tracing::debug!(?versions, "showed timeline");
    }

    fn show_vault(&mut self) {
        let vault = self.core.vault();
        let version = vault.version();
        if self.shown.vault.moved(version) {
            self.gate.show_vault(&vault.snapshot());
            tracing::debug!(version, "showed the passphrase gate");
        }
    }

    fn show_voice(&mut self) {
        let voice = self.core.voice();
        if self.shown.voice.moved(voice.version()) {
            self.gui.voice().show_voice(&voice.snapshot());
        }
    }

    fn show_video_recording(&mut self) {
        let recording = self.core.video_recording();
        let area = &mut self.gui.video_recording;
        let sources = [FilmSource::Camera, FilmSource::Screen].into_iter();
        area.sources = sources.filter(|from| self.core.records_video(*from)).collect();
        if self.shown.video_recording.moved(recording.version()) {
            area.show(recording.snapshot().as_ref().as_ref());
        }
        // The camera never records for a chat that is not on screen.
        if area.films_for_another(self.gui.composer.draft()) {
            tracing::info!("another chat is on screen; the camera stops");
            self.core.stop_video();
        }
    }

    fn show_shrinking(&mut self) {
        let can = self.core.shrinks_videos();
        let done = *self.core.shrinking().snapshot();
        for files in [&mut self.gui.send_files, &mut self.gui.thread_window.files] {
            files.shrinks_videos = can;
            if files.shrinking.is_some() && done.is_some() {
                files.shrinking = done;
            }
        }
    }

    fn show_videos(&mut self) {
        let playing = self.core.video_playing();
        let area = &mut self.gui.timeline_area().videos;
        area.can_play = self.core.plays_videos();
        if self.shown.videos.moved(playing.version()) {
            area.show(playing.snapshot().as_ref().as_ref());
        }
        self.show_video_picture();
    }

    fn show_voice_messages(&mut self) {
        let playing = self.core.voice_playing();
        let area = &mut self.gui.timeline_area().voice;
        area.can_play = self.core.plays_voice_messages();
        let texts = self.core.voice_texts();
        if self.shown.voice_texts.moved(texts.version()) {
            area.show_texts(&texts.snapshot());
        }
        area.speed = *self.core.voice_speed().snapshot();
        if self.shown.voice_messages.moved(playing.version()) {
            area.show(playing.snapshot().as_ref().as_ref());
        }
    }

    fn show_voice_recording(&mut self) {
        let recording = self.core.voice_recording();
        let area = &mut self.gui.voice_recording;
        area.can_record = self.core.records_voice();
        if self.shown.voice_recording.moved(recording.version()) {
            area.show(recording.snapshot().as_ref().as_ref());
        }
        // The microphone never hears for a chat that is not on screen.
        if area.hears_for_another(self.gui.composer.draft()) {
            tracing::info!("another chat is on screen; the recording stops");
            self.core.stop_voice();
        }
    }

    /// Whether a screen fills the stage, which follows the call and its pictures, and the new
    /// messages it shows as cards while the chat is folded.
    fn show_watch(&mut self) {
        self.sync_watching();
        let timeline = self.core.timeline();
        if self.shown.watch.moved(timeline.version()) {
            let me = match &self.session {
                Held::SignedIn(session) => Some(&session.user().user_id),
                Held::SignedOut(_) | Held::Lent => None,
            };
            self.gui
                .watch
                .arrived(&timeline.snapshot(), me, Instant::now());
        }
    }
}
