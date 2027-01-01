//! The iced GUI as a `photon_api::Frontend`.
//!
//! Every area is drawn; an action the GUI does not offer yet is declined in `way_in`.

// One item per `use` line, not brace groups: rustfmt re-wraps a whole group when one name
// is added, so two lanes adding imports here used to collide. Add a line in sorted order.
use std::sync::Arc;

use iced::Element;
use iced::Widget as _;
use iced::widget::Space;
use iced::widget::column;
use iced::widget::tooltip::Position;
use photon_api::EventId;
use photon_api::Frontend;
use photon_api::RoomId;
use photon_api::actions::ControlId;
use photon_api::actions::UserAction;
use photon_api::actions::WayIn;
use photon_api::frontend::CallView;
use photon_api::frontend::CameraEffectsView;
use photon_api::frontend::ComposerView;
use photon_api::frontend::DeviceCheckView;
use photon_api::frontend::EncryptionView;
use photon_api::frontend::KeymapView;
use photon_api::frontend::MembersView;
use photon_api::frontend::NotificationView;
use photon_api::frontend::ProfileView;
use photon_api::frontend::CallReactionsView;
use photon_api::frontend::RingingView;
use photon_api::frontend::RoomListView;
use photon_api::frontend::ScreenShareView;
use photon_api::frontend::SettingsView;
use photon_api::frontend::SignInView;
use photon_api::frontend::TimelineView;
use photon_api::frontend::VoiceView;
use photon_api::keymap::Action as KeyAction;
use photon_api::keymap::KeymapVm;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_api::navigation::NavVm;
use photon_api::strings::StringsApi;
use photon_api::watch_together::TogetherVm;
use photon_text::tr;

use crate::alerts::NoticesArea;
use crate::app_lock::AppLockArea;
use crate::banner::BannerArea;
use crate::call::CallArea;
use crate::call_bar;
use crate::cards;
use crate::composer::ComposerArea;
use crate::composer_hint;
use crate::device_check::DeviceCheckArea;
use crate::device_picker::DevicePickerArea;
use crate::dialogs::DialogsArea;
use crate::drag::Dragged;
use crate::emoji_picker::EmojiPickerArea;
use crate::commands::CommandArea;
use crate::emoji_suggestions::EmojiSuggester;
use crate::emoticon;
use crate::encryption::EncryptionArea;
use crate::encryption::Words;
use crate::explore::ExploreArea;
use crate::export::ExportArea;
use crate::image_viewer::ViewerArea;
use crate::forum::ForumArea;
use crate::forum::START_A_POST;
use crate::forward::ForwardArea;
use crate::identity_reset::IdentityResetArea;
use crate::join::JoinArea;
use crate::layout;
use crate::layout::Areas;
use crate::jump_date::JumpDateArea;
use crate::key_check::KeyCheckArea;
use crate::keys::KeysArea;
use crate::leave::LeaveArea;
use crate::accounts::AccountsArea;
use crate::link_device::LinkDeviceArea;
use crate::link_warning::LinkWarning;
use crate::past_calls::PastCallsArea;
use crate::report::ReportArea;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::members::MembersArea;
use crate::mentions::MentionPicker;
use crate::menu::Menu;
use crate::own_menu::OwnArea;
use crate::pack_editor::PackEditorArea;
use crate::panels::PanelsArea;
use crate::picture_edit::PictureEditArea;
use crate::planned_calls::PlannedCallsArea;
use crate::polls::PollsArea;
use crate::profile::ProfileArea;
use crate::rail::RailArea;
use crate::ring_ask::RingAskArea;
use crate::ringing::RingingArea;
use crate::room_files::RoomFilesArea;
use crate::room_bar;
use crate::room_heading;
use crate::room_info::RoomInfoArea;
use crate::space_rooms::SpaceRoomsArea;
use crate::room_list::RoomListArea;
use crate::search::SearchArea;
use crate::send_files::SendFilesArea;
use crate::remind::RemindArea;
use crate::send_later::SendLaterArea;
use crate::sessions::SessionsArea;
use crate::settings::SettingsArea;
use crate::share::ShareArea;
use crate::share_part::SharePartArea;
use crate::share_picker::SharePickerArea;
use crate::shell::Message;
use crate::shortcuts::ShortcutsArea;
use crate::side::Side;
use crate::sign_in::SignInArea;
use crate::sign_out::SignOutArea;
use crate::edits::EditsArea;
use crate::source::SourceArea;
use crate::space_folders::SpaceFoldersArea;
use crate::spelling::SpellingMenu;
use crate::switcher::SwitcherArea;
use crate::text_file::TextFileArea;
use crate::tile_chrome::Faces;
use crate::thread_list::ThreadListArea;
use crate::thread_window::OwnWindow;
use crate::thread_window::ThreadWindowArea;
use crate::timeline::TimelineArea;
use crate::tool;
use crate::voice::CameraEffectsArea;
use crate::voice::VoiceArea;
use crate::video_recording::FilmingArea;
use crate::voice_recording::RecordingArea;
use crate::watch::WatchArea;

/// The iced GUI: the latest view-model of every area it draws, for `view()` to render.
///
/// Fields stay in alphabetical order (clippy checks it), as do their lines in `new`. They are
/// `pub(crate)` so a new area's shell code reaches its field directly: add no accessor.
#[derive(Debug)]
#[deny(clippy::arbitrary_source_item_ordering)]
pub struct IcedFrontend {
    pub(crate) accounts: AccountsArea,
    pub(crate) app_lock: AppLockArea,
    pub(crate) banner: BannerArea,
    pub(crate) call: CallArea,
    pub(crate) camera_effects: CameraEffectsArea,
    /// The list a typed `/` opens; part of the composer, as `mentions` is.
    pub(crate) commands: CommandArea,
    pub(crate) composer: ComposerArea,
    pub(crate) device_check: DeviceCheckArea,
    pub(crate) devices: DevicePickerArea,
    pub(crate) dialogs: DialogsArea,
    pub(crate) edits: EditsArea,
    /// The emoji picker card, to react to a message with any emoji.
    pub(crate) emoji: EmojiPickerArea,
    /// The list a typed `:name` opens; part of the composer, as `mentions` is.
    pub(crate) emoji_suggestions: EmojiSuggester,
    pub(crate) encryption: EncryptionArea,
    pub(crate) explore: ExploreArea,
    pub(crate) export: ExportArea,
    pub(crate) forum: ForumArea,
    pub(crate) forward: ForwardArea,
    pub(crate) identity_reset: IdentityResetArea,
    pub(crate) join: JoinArea,
    pub(crate) jump_date: JumpDateArea,
    pub(crate) key_check: KeyCheckArea,
    pub(crate) keymap: ShortcutsArea,
    pub(crate) keys: KeysArea,
    pub(crate) leave: LeaveArea,
    pub(crate) link_device: LinkDeviceArea,
    pub(crate) link_warning: LinkWarning,
    pub(crate) members: MembersArea,
    /// The composer's @mention list; part of the composer, so no area of its own.
    pub(crate) mentions: MentionPicker,
    /// The small menu next to its button that is open.
    pub(crate) menu: Option<Menu>,
    /// The custom emoji of the messages that came into view, in any window.
    pub(crate) near_emoji: emoticon::Near,
    /// The sign-ins to the account that the user has not said are theirs.
    pub(crate) new_sessions: std::sync::Arc<[photon_api::new_sessions::NewSession]>,
    pub(crate) notifications: NoticesArea,
    /// The room on screen, whose call presence and Join button the call area shows.
    pub(crate) open_room: Option<RoomId>,
    /// The user's own picture and status.
    pub(crate) own: OwnArea,
    pub(crate) pack_editor: PackEditorArea,
    pub(crate) panels: PanelsArea,
    /// The card of past calls.
    pub(crate) past_calls: PastCallsArea,
    /// The pictures the timeline and the viewer show.
    pub(crate) picture_edit: PictureEditArea,
    pub(crate) pictures: Pictures,
    pub(crate) planned_calls: PlannedCallsArea,
    pub(crate) polls: PollsArea,
    pub(crate) profile: ProfileArea,
    pub(crate) rail: RailArea,
    /// The cards of the calls that ring, over everything else.
    pub(crate) remind: RemindArea,
    pub(crate) report: ReportArea,
    pub(crate) ring_ask: RingAskArea,
    pub(crate) ringing: RingingArea,
    pub(crate) room_files: RoomFilesArea,
    pub(crate) room_info: RoomInfoArea,
    pub(crate) room_list: RoomListArea,
    /// The room that has a window of its own.
    pub(crate) room_window: ThreadWindowArea,
    /// The core's on-screen text.
    pub(crate) say: Words,
    /// The user's own share and its prompt; other people's shares come from the call.
    pub(crate) screen_share: ShareArea,
    pub(crate) search: SearchArea,
    pub(crate) send_files: SendFilesArea,
    pub(crate) send_later: SendLaterArea,
    pub(crate) sessions: SessionsArea,
    pub(crate) settings: SettingsArea,
    /// The card on which a part of a share is marked.
    pub(crate) share_part: SharePartArea,
    pub(crate) share_picker: SharePickerArea,
    pub(crate) sign_in: SignInArea,
    pub(crate) sign_out: SignOutArea,
    pub(crate) source: SourceArea,
    pub(crate) space_folders: SpaceFoldersArea,
    pub(crate) space_rooms: SpaceRoomsArea,
    /// What can be done about a misspelled word; part of the composer, as `mentions` is.
    pub(crate) spelling: SpellingMenu,
    pub(crate) switcher: SwitcherArea,
    pub(crate) text_file: TextFileArea,
    pub(crate) thread_list: ThreadListArea,
    /// The thread that has a window of its own.
    pub(crate) thread_window: ThreadWindowArea,
    pub(crate) timeline: TimelineArea,
    /// The video shown to everybody in the call.
    pub(crate) together: Option<TogetherVm>,
    pub(crate) video_recording: FilmingArea,
    /// The picture viewer card; part of the timeline, so no area of its own.
    pub(crate) viewer: ViewerArea,
    pub(crate) voice: VoiceArea,
    /// The voice message being recorded; part of the composer, so no area of its own.
    pub(crate) voice_recording: RecordingArea,
    pub(crate) watch: WatchArea,
}

impl IcedFrontend {
    /// Drag this over the room list and the rail, or nothing any more.
    pub(crate) fn set_dragged(&mut self, dragged: Option<Dragged>) {
        self.room_list.set_dragged(dragged.clone());
        self.rail.set_dragged(dragged);
    }

    pub(crate) const fn is_dragging(&self) -> bool {
        self.rail.is_dragging()
    }

    /// A GUI that shows the on-screen text of the core `S`.
    #[must_use]
    pub fn new<S: StringsApi>() -> Self {
        Self {
            app_lock: AppLockArea::default(),
            banner: BannerArea::default(),
            call: CallArea::default(),
            camera_effects: CameraEffectsArea::default(),
            commands: CommandArea::default(),
            composer: ComposerArea::default(),
            device_check: DeviceCheckArea::default(),
            devices: DevicePickerArea::default(),
            dialogs: DialogsArea::default(),
            edits: EditsArea::default(),
            emoji: EmojiPickerArea::default(),
            emoji_suggestions: EmojiSuggester::default(),
            encryption: EncryptionArea::new(S::text),
            explore: ExploreArea::default(),
            export: ExportArea::default(),
            past_calls: PastCallsArea::default(),
            forum: ForumArea::default(),
            forward: ForwardArea::default(),
            identity_reset: IdentityResetArea::default(),
            join: JoinArea::default(),
            jump_date: JumpDateArea::default(),
            keymap: ShortcutsArea::default(),
            key_check: KeyCheckArea::default(),
            keys: KeysArea::default(),
            leave: LeaveArea::default(),
            accounts: AccountsArea::default(),
            link_device: LinkDeviceArea::default(),
            link_warning: LinkWarning::default(),
            members: MembersArea::default(),
            mentions: MentionPicker::default(),
            menu: None,
            near_emoji: emoticon::Near::default(),
            new_sessions: std::sync::Arc::default(),
            notifications: NoticesArea,
            open_room: None,
            own: OwnArea::default(),
            pack_editor: PackEditorArea::default(),
            panels: PanelsArea::default(),
            picture_edit: PictureEditArea::default(),
            planned_calls: PlannedCallsArea::default(),
            polls: PollsArea::default(),
            pictures: Pictures::default(),
            profile: ProfileArea::default(),
            rail: RailArea::default(),
            report: ReportArea::default(),
            ring_ask: RingAskArea::default(),
            ringing: RingingArea::default(),
            room_files: RoomFilesArea::default(),
            room_info: RoomInfoArea::default(),
            space_rooms: SpaceRoomsArea::default(),
            room_list: RoomListArea::new(S::text),
            say: S::text,
            screen_share: ShareArea::default(),
            search: SearchArea::default(),
            send_files: SendFilesArea::default(),
            remind: RemindArea::default(),
            send_later: SendLaterArea::default(),
            sessions: SessionsArea::default(),
            settings: SettingsArea::default(),
            share_part: SharePartArea::default(),
            share_picker: SharePickerArea::default(),
            sign_in: SignInArea::default(),
            sign_out: SignOutArea::default(),
            source: SourceArea::default(),
            space_folders: SpaceFoldersArea::default(),
            spelling: SpellingMenu::default(),
            switcher: SwitcherArea::default(),
            text_file: TextFileArea::default(),
            thread_list: ThreadListArea::default(),
            room_window: ThreadWindowArea::new(OwnWindow::Room),
            thread_window: ThreadWindowArea::new(OwnWindow::Thread),
            timeline: TimelineArea::default(),
            together: None,
            viewer: ViewerArea::new(S::text),
            voice: VoiceArea::default(),
            video_recording: FilmingArea::default(),
            voice_recording: RecordingArea::default(),
            watch: WatchArea::default(),
        }
    }

    /// The names of the areas this GUI does not draw yet, in window order.
    #[must_use]
    pub fn unbuilt(&self) -> Vec<&'static str> {
        [
            (
                tr!("Sign in"),
                <<Self as Frontend>::SignIn as SignInView>::SUPPORTED,
            ),
            (
                tr!("Rooms"),
                <<Self as Frontend>::RoomList as RoomListView>::SUPPORTED,
            ),
            (
                "Timeline",
                <<Self as Frontend>::Timeline as TimelineView>::SUPPORTED,
            ),
            (
                "Composer",
                <<Self as Frontend>::Composer as ComposerView>::SUPPORTED,
            ),
            (
                "Encryption",
                <<Self as Frontend>::Encryption as EncryptionView>::SUPPORTED,
            ),
            (tr!("Call"), <<Self as Frontend>::Call as CallView>::SUPPORTED),
            (
                "Screen share",
                <<Self as Frontend>::ScreenShare as ScreenShareView>::SUPPORTED,
            ),
            (
                tr!("Settings"),
                <<Self as Frontend>::Settings as SettingsView>::SUPPORTED,
            ),
            (
                tr!("Notifications"),
                <<Self as Frontend>::Notifications as NotificationView>::SUPPORTED,
            ),
            (
                "Keymap",
                <<Self as Frontend>::Keymap as KeymapView>::SUPPORTED,
            ),
            (
                "Profile",
                <<Self as Frontend>::Profile as ProfileView>::SUPPORTED,
            ),
            (
                tr!("Members"),
                <<Self as Frontend>::Members as MembersView>::SUPPORTED,
            ),
            (tr!("Voice"), <<Self as Frontend>::Voice as VoiceView>::SUPPORTED),
            (
                "Camera effects",
                <<Self as Frontend>::CameraEffects as CameraEffectsView>::SUPPORTED,
            ),
            (
                "Device check",
                <<Self as Frontend>::DeviceCheck as DeviceCheckView>::SUPPORTED,
            ),
            (
                "Ringing",
                <<Self as Frontend>::Ringing as RingingView>::SUPPORTED,
            ),
            (
                "Call reactions",
                <<Self as Frontend>::CallReactions as CallReactionsView>::SUPPORTED,
            ),
        ]
        .into_iter()
        .filter(|(_, built)| !built)
        .map(|(area, _)| area)
        .collect()
    }

    /// What the small call window shows.
    #[must_use]
    pub fn call_window(&self) -> Element<'_, Message> {
        self.call.small_view(
            &self.call_faces(),
            self.voice.shown(),
            self.keymap.keymap(),
        )
    }

    /// The thread that has a window of its own, and its window.
    #[must_use]
    pub const fn thread_window(&self) -> &ThreadWindowArea {
        &self.thread_window
    }

    /// The room that has a window of its own, and its window.
    #[must_use]
    pub const fn room_window(&self) -> &ThreadWindowArea {
        &self.room_window
    }

    pub(crate) const fn own_window(&mut self, which: OwnWindow) -> &mut ThreadWindowArea {
        match which {
            OwnWindow::Room => &mut self.room_window,
            OwnWindow::Thread => &mut self.thread_window,
        }
    }

    pub(crate) const fn own_window_ref(&self, which: OwnWindow) -> &ThreadWindowArea {
        match which {
            OwnWindow::Room => &self.room_window,
            OwnWindow::Thread => &self.thread_window,
        }
    }

    /// Which of the windows of their own `id` is, if it is one.
    pub(crate) fn own_window_of(&self, id: iced::window::Id) -> Option<OwnWindow> {
        [OwnWindow::Room, OwnWindow::Thread]
            .into_iter()
            .find(|&which| self.own_window_ref(which).id() == Some(id))
    }

    /// The room of the message `event`: a window of its own may show one of another room than
    /// the open one.
    pub(crate) fn room_of(&self, event: &EventId) -> Option<&RoomId> {
        [OwnWindow::Room, OwnWindow::Thread]
            .into_iter()
            .map(|which| &self.own_window_ref(which).timeline)
            .find(|window| window.has(event))
            .map_or_else(|| self.open_room_id(), TimelineArea::room)
    }

    /// Close the action bar and menu that a button opened, in every window.
    pub(crate) fn close_actions(&mut self) {
        self.timeline_area().close_actions();
        self.room_window.timeline.close_actions();
        self.thread_window.timeline.close_actions();
    }

    /// What the window `which` shows.
    #[must_use]
    pub fn own_window_view(&self, which: OwnWindow) -> Element<'_, Message> {
        self.own_window_ref(which)
            .view(&self.timeline, &self.pictures, self.say)
    }

    /// Every built area, from the latest view-models it was shown.
    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        let card = self.top_card();
        // The emoji open beside the button that asks for them, with the messages in sight.
        let beside = card.is_none();
        let card = card.or_else(|| self.emoji.card(self.emoji_source()));
        let keys = self.keymap.keymap();
        let placed = self
            .panels
            .place_folded(self.call.held(), self.watch.chat_folded());
        // What has no place is not built: a call that fills the window draws no chat.
        let has_chat = placed.has_chat();
        let side = has_chat.then(|| self.side_page()).flatten();
        let tools_fit = self.panels.tools_fit(&placed, side.is_some());
        let actions_fit = self.panels.actions_fit(&placed, side.is_some());
        // An invitation has no pages to open, and its card names the room.
        let room = self.call_room();
        let drawer = matches!(placed.rooms, crate::panels::Rooms::Drawer);
        let named = room.filter(|_| has_chat && !drawer);
        // Then only what the call area always draws is there, with no gaps around it.
        let bar_is_empty =
            call_bar::says_nothing(self.call.vm(), room, self.call.recording());
        let base = layout::arrange(Areas {
            banner: column![
                self.banner.view(),
                crate::new_sessions::line(&self.new_sessions),
                self.key_check.line(),
            ]
            .boxed(),
            sign_in: self.sign_in.view(self.accounts.instead()),
            rail: (!self.rail.is_hidden()).then(|| {
                self.rail.view(&self.pictures, self.own.view(&self.pictures, self.menu))
            }),
            rooms: if placed.has_rooms() {
                self.room_list.view(&self.pictures, self.menu)
            } else {
                Space::new().boxed()
            },
            timeline: if has_chat {
                self.chat(actions_fit)
            } else {
                Space::new().boxed()
            },
            composer: if has_chat {
                column![
                    crate::identity::line(
                        self.encryption.changed_identities(),
                        self.open_room.as_ref(),
                    ),
                    self.composer_unless_invited(tools_fit),
                ]
                .boxed()
            } else {
                Space::new().boxed()
            },
            side: side.map(|page| Side {
                page,
                covers: !self.panels.side_fits(&placed),
            }),
            stage: self.watch.over_stage(if self.watch.calm() || bar_is_empty {
                self.call_or_video()
            } else {
                let stage = column![
                    self.screen_share.view(self.call.vm(), self.call.video()),
                    // While a call is held the tiles take the stage's height, so the bar
                    // sits at its foot; out of a call it is a line under the composer.
                    iced::widget::container(self.call_or_video())
                        .height(if self.call.held() {
                            iced::Length::Fill
                        } else {
                            iced::Length::Shrink
                        }),
                    self.bar_of_the_call(keys),
                ]
                .spacing(8);
                stage.boxed()
            }),
            title: named.map(|room| room_heading::title(room, &self.pictures)),
            openers: named
                .map(|room| self.room_bar(room, self.panels.room_bar_fits(&placed))),
            placed,
            chat_button: self.watch.chat_button(keys),
            keys,
            phone: self.panels.is_phone(),
            // The open screen is a card; under any card the opener keeps its place, inert.
            settings: tool::tip(
                self.settings.opener(),
                keys.with_keys(tr!("Settings"), KeyAction::OpenSettings),
                Position::Bottom,
            ),
        });
        self.ringing.over(cards::layer(base, card, self.panels.is_phone(), beside), &self.pictures)
    }

    fn bar_of_the_call<'a>(&'a self, keys: &KeymapVm) -> Element<'a, Message> {
        let bar = if self.panels.is_phone() {
            call_bar::on_phone
        } else {
            call_bar::view
        };
        bar(
            self.call.vm(),
            self.call_room(),
            self.voice.shown(),
            self.camera_effects.shown(),
            self.call.reactions(),
            (
                self.call.recording(),
                self.call.captions(),
                self.call.clip(),
            ),
            self.call.bar_menu(),
            keys,
            self.say,
        )
    }

    /// The open room's messages, over the command, emoji or mention list that fills the composer.
    fn chat(&self, actions_fit: bool) -> Element<'_, Message> {
        column![self.open_room(actions_fit)]
            .extend(
                self.commands
                    .view(self.composer.draft())
                    .map(|list| list.map(Message::Command).boxed()),
            )
            .extend(
                self.emoji_suggestions
                    .view(self.composer.draft(), self.emoji_source())
                    .map(|list| list.map(Message::EmojiSuggestion).boxed()),
            )
            .extend(
                self.mentions
                    .view()
                    .map(|list| list.map(Message::Mention).boxed()),
            )
            .extend(
                self.spelling
                    .view(self.composer.draft())
                    .map(|list| list.map(Message::Spelling).boxed()),
            )
            .boxed()
    }

    /// Whether the open room's chat is drawn: neither folded away beside a call, nor behind the
    /// room list in a narrow window.
    #[must_use]
    pub fn chat_on_screen(&self) -> bool {
        let placed = self
            .panels
            .place_folded(self.call.held(), self.watch.chat_folded());
        let folded = matches!(placed.stage, Some(crate::panels::Stage::Alone));
        let covered = matches!(placed.rooms, crate::panels::Rooms::Drawer);
        !folded && !covered
    }

    /// Whether the composer is drawn, with nothing over it: a card, the room drawer or a side
    /// panel that covers the chat.
    #[must_use]
    pub fn composer_on_screen(&self) -> bool {
        let placed = self
            .panels
            .place_folded(self.call.held(), self.watch.chat_folded());
        self.composer.draft().is_some()
            && !self.has_card()
            && crate::invite::card(self.room_list.rows(), self.room_list.state()).is_none()
            && !matches!(placed.stage, Some(crate::panels::Stage::Alone))
            && !matches!(placed.rooms, crate::panels::Rooms::Drawer)
            && (self.side_page().is_none() || self.panels.side_fits(&placed))
    }

    /// The side panel's page, if one is open. A lane that adds a page adds its area here.
    fn side_page(&self) -> Option<Element<'_, Message>> {
        self.search
            .view()
            .or_else(|| self.members.view(&self.pictures))
            .or_else(|| self.room_files.view(&self.pictures))
            .or_else(|| {
                let room = self.room_info.room();
                let forum = room.and_then(|room| self.forum.choice(room));
                self.room_info.view(&self.pictures, forum)
            })
            .or_else(|| self.thread_list.view())
    }

    /// The card in front, if one is open. A lane that adds a card adds its area here.
    fn top_card(&self) -> Option<Element<'_, Message>> {
        // Over every other card: it can open from anywhere.
        if let Some(card) = self.keymap.card() {
            return Some(card);
        }
        if let Some(card) = self.sign_out.card() {
            return Some(card);
        }
        if let Some(card) = self
            .switcher
            .card(&self.room_list.state().start_dm, &self.pictures)
        {
            return Some(card);
        }
        if let Some(card) = self.device_check.card(
            self.call.vm(),
            self.call.video(),
            self.camera_effects.shown(),
            self.say,
        ) {
            return Some(card);
        }
        if let Some(card) = self.share_picker.card() {
            return Some(card);
        }
        let part = self.share_part.card(self.call.vm(), self.call.video());
        if let Some(card) = part.or_else(|| self.devices.view(self.call.vm())) {
            return Some(card);
        }
        if let Some(card) = self.picture_edit.card() {
            return Some(card);
        }
        if let Some(card) = self.send_files.card() {
            return Some(card);
        }
        if let Some(card) = self.leave.card().or_else(|| self.ring_ask.card()) {
            return Some(card);
        }
        let next = self.link_warning.card();
        let next = next.or_else(|| self.report.card());
        let next = next.or_else(|| self.planned_calls.card());
        let next = next.or_else(|| self.pack_editor.card(self.emoji_source()));
        let next = next.or_else(|| self.polls.card());
        if let Some(card) = next.or_else(|| self.remind.card()) {
            return Some(card);
        }
        if let Some(card) = self.send_later.card(&self.room_list) {
            return Some(card);
        }
        if let Some(card) = self.forward.card(&self.pictures) {
            return Some(card);
        }
        let next = self.edits.card();
        let next = next.or_else(|| self.source.card());
        if let Some(card) = next.or_else(|| self.text_file.card()) {
            return Some(card);
        }
        if let Some(card) = self.space_folders.card(self.rail.items(), self.rail.folders()) {
            return Some(card);
        }
        if let Some(card) = self.join.card(&self.pictures) {
            return Some(card);
        }
        // Under the join card, which one of its rooms opens.
        if let Some(card) = self.export.card() {
            return Some(card);
        }
        if let Some(card) = self.jump_date.card() {
            return Some(card);
        }
        if let Some(card) = self.explore.card(&self.pictures) {
            return Some(card);
        }
        if let Some(card) = self.past_calls.card() {
            return Some(card);
        }
        if let Some(card) = self.timeline.saved.card() {
            return Some(card);
        }
        self.lower_card()
    }

    /// The card in front when none of [`Self::top_card`]'s own is open.
    fn lower_card(&self) -> Option<Element<'_, Message>> {
        if self.dialogs.is_open() {
            return self.dialogs.card(self.room_list.state(), &self.pictures);
        }
        self.timeline
            .videos
            .card(&self.pictures)
            .or_else(|| self.viewer.card(&self.pictures))
            // Over the encryption panel, which opens it.
            .or_else(|| self.identity_reset.card())
            .or_else(|| {
                let open = self.encryption.is_open();
                open.then(|| self.encryption.view(&self.keys, &self.key_check))
            })
            .or_else(|| self.room_info.card(&self.pictures, &self.space_rooms))
            .or_else(|| self.link_device.card())
            .or_else(|| self.sessions.card())
            .or_else(|| self.accounts.card())
            .or_else(|| self.profile.ignore.card())
            .or_else(|| self.app_lock.card())
            .or_else(|| self.profile.view(&self.pictures))
            // Under the profile, which one of its friends opens.
            .or_else(|| {
                let chat = &self.room_list.state().start_dm;
                self.profile.friends.card(chat, &self.pictures)
            })
            .or_else(|| {
                self.settings.is_open().then(|| {
                    if self.panels.is_phone() {
                        self.settings.phone_view()
                    } else {
                        self.settings.view()
                    }
                })
            })
            .or_else(|| self.timeline.delete_card())
            .or_else(|| self.timeline.selection.card())
    }

    /// The picture viewer, for the shell to drive.
    pub const fn viewer_area(&mut self) -> &mut ViewerArea {
        &mut self.viewer
    }

    /// Whether the picture viewer is open.
    #[must_use]
    pub const fn viewer_open(&self) -> bool {
        self.viewer.is_open()
    }

    /// The pictures the window holds, for the shell to load.
    pub const fn pictures(&mut self) -> &mut Pictures {
        &mut self.pictures
    }

    /// Where the main window draws custom emoji from.
    const fn emoji_source(&self) -> emoticon::Source<'_> {
        emoticon::Source {
            pictures: &self.pictures,
            clock: self.timeline.emoji_clock,
        }
    }

    /// The pictures the window shows: each message picture's thumbnail, the viewer's
    /// full-size one, and the pictures of the rooms, spaces and people in calls on screen.
    #[must_use]
    pub fn wanted_pictures(&self) -> Vec<Wanted> {
        let mut wanted = self.timeline.wanted_pictures();
        wanted.extend(self.room_window.timeline.wanted_pictures());
        wanted.extend(self.thread_window.timeline.wanted_pictures());
        wanted.extend(self.near_emoji.wanted());
        wanted.extend(self.emoji_suggestions.wanted_pictures());
        wanted.extend(self.room_window.emoji.wanted_pictures());
        wanted.extend(self.thread_window.emoji.wanted_pictures());
        wanted.extend(self.switcher.wanted_pictures());
        wanted.extend(self.viewer.wanted());
        wanted.extend(self.rail.wanted_pictures());
        wanted.extend(self.own.wanted_picture());
        wanted.extend(self.ringing.wanted_pictures());
        wanted.extend(self.room_list.wanted_pictures());
        wanted.extend(self.dialogs.wanted_pictures());
        wanted.extend(self.forward.wanted_pictures());
        wanted.extend(self.join.wanted_picture());
        wanted.extend(self.explore.wanted_pictures());
        wanted.extend(self.room_files.wanted_pictures());
        wanted.extend(self.profile.wanted_picture());
        wanted.extend(self.profile.friends.wanted_pictures());
        wanted.extend(self.room_info.wanted_pictures());
        wanted.extend(self.space_rooms.wanted_pictures());
        wanted.extend(
            self.call_avatars()
                .map(|(_, key)| (MediaKey::new(Arc::clone(key)), PictureSize::Avatar)),
        );
        wanted
    }

    /// The picture of each person in the call, as the room list knows it: the call itself
    /// carries none, as in Bevy.
    fn call_avatars(&self) -> impl Iterator<Item = (&photon_api::UserId, &Arc<str>)> {
        let participants = &self.call.vm().participants;
        self.room_list
            .rows()
            .iter()
            .flat_map(|row| row.call.iter())
            .filter(|person| participants.iter().any(|p| p.user == person.user))
            .filter_map(|person| Some((&person.user, person.avatar.as_ref()?)))
    }

    /// The call's tiles and its line.
    fn call_view(&self) -> Element<'_, Message> {
        let outgoing = self.ringing.outgoing();
        let call = self.call.view_waiting(&self.call_faces(), outgoing, self.menu);
        crate::captions::over(call, self.call.captions())
    }

    /// The loaded pictures of the people in the call, for their avatar cards.
    fn call_faces(&self) -> Faces {
        self.call_avatars()
            .filter_map(|(user, key)| {
                let shown = self
                    .pictures
                    .get(&MediaKey::new(Arc::clone(key)), PictureSize::Avatar)?;
                Some((user.clone(), shown.clone()))
            })
            .collect()
    }

    /// Show the video everybody in the call may watch, or none.
    pub fn show_together(&mut self, shown: Option<&TogetherVm>) {
        self.together = shown.cloned();
    }

    /// The call, with the video its people watch together over it.
    fn call_or_video(&self) -> Element<'_, Message> {
        let videos = &self.timeline.videos;
        let shown = self.together.as_ref();
        crate::watch_together::over(self.call_view(), shown, videos, &self.pictures)
    }

    /// Whether a card is open in front of the window.
    #[must_use]
    pub fn has_card(&self) -> bool {
        self.top_card().is_some() || self.emoji.is_open()
    }

    /// The member list, for the shell to close.
    #[must_use]
    pub const fn members_area(&self) -> &MembersArea {
        &self.members
    }

    /// The profile card, for the shell to close.
    #[must_use]
    pub const fn profile_area(&self) -> &ProfileArea {
        &self.profile
    }

    /// The profile card, for the editor's own messages.
    pub const fn profile_area_mut(&mut self) -> &mut ProfileArea {
        &mut self.profile
    }

    /// The sync-lost banner, for the shell to feed.
    pub const fn banner_area(&mut self) -> &mut BannerArea {
        &mut self.banner
    }

    /// The open room: its invite card while it is an unanswered invite, else its timeline.
    fn open_room(&self, actions_fit: bool) -> Element<'_, Message> {
        crate::invite::card(self.room_list.rows(), self.room_list.state())
            .unwrap_or_else(|| {
                let timeline = self.posts().unwrap_or_else(|| {
                    let open = self.timeline.room();
                    let start = open
                        .and_then(|room| self.room_list.row(room))
                        .map(|room| crate::room_start::view(room, &self.pictures, !self.room_info.is_open()));
                    let timeline = self.timeline
                        .view_in(&self.pictures, self.say, actions_fit, start);
                    match self.forum.back(self.timeline.room()) {
                        Some(back) if !self.timeline.shows_thread() => {
                            column![back, timeline].spacing(4).boxed()
                        }
                        _ => timeline,
                    }
                });
                match self.timeline.aloud.bar() {
                    Some(bar) => column![timeline, bar].spacing(6).boxed(),
                    None => timeline,
                }
            })
    }

    /// The buttons for the line of the name of `room`, which is `wide` or not. A room of posts
    /// has no window of its own.
    fn room_bar(&self, room: &photon_api::rooms::RoomRow, wide: bool) -> Element<'_, Message> {
        let timeline = &self.timeline;
        let posts = !timeline.shows_thread() && self.forum.shows_posts(timeline.room());
        let openers = if posts { timeline.openers() } else { timeline.room_openers() };
        // A call that is going on is joined from its line under the chat.
        let calls = call_bar::can_start(self.call.vm(), room).then(room_bar::calls);
        let tools = calls.into_iter().flatten().chain(openers).collect();
        room_bar::line(tools, wide, self.menu, self.keymap.keymap())
    }

    /// The posts of the open room, unless it is a chat, or a thread or an older part of it is
    /// on show.
    fn posts(&self) -> Option<Element<'_, Message>> {
        let timeline = &self.timeline;
        if timeline.shows_thread() || !self.forum.shows_posts(timeline.room()) {
            return None;
        }
        let messages = timeline.messages();
        // The pinned posts come first; the banner has what is pinned besides them, such as an
        // answer or a post from long ago.
        let more_pins = timeline.pins.any_but(|event| self.forum.lists(event));
        let banner = more_pins.then(|| timeline.pins.banner()).flatten();
        let head = column![].extend(banner).boxed();
        Some(self.forum.view(
            head,
            !messages.at_start,
            messages.loading_older,
        ))
    }

    /// The composer, except while the open room is an invitation, which has nothing to write.
    /// The room the call bar is for: the open room, unless it is still an invite, whose call
    /// cannot be joined before the room is.
    pub(crate) fn call_room(&self) -> Option<&photon_api::rooms::RoomRow> {
        if crate::invite::card(self.room_list.rows(), self.room_list.state()).is_some() {
            return None;
        }
        self.open_room
            .as_ref()
            .and_then(|room| self.room_list.row(room))
    }

    fn composer_unless_invited(&self, wide: bool) -> Element<'_, Message> {
        if crate::invite::card(self.room_list.rows(), self.room_list.state()).is_some() {
            return iced::widget::Space::new().boxed();
        }
        let draft = self.composer.draft();
        let room = draft
            .and_then(composer_hint::room_of)
            .and_then(|room| self.room_list.row(room));
        let mut hint = composer_hint::hint(draft, room);
        let chat = matches!(draft, Some(photon_api::DraftId::Composer(_)));
        if chat && self.forum.shows_posts(self.open_room.as_ref()) {
            tr(START_A_POST).clone_into(&mut hint);
        }
        let offers = self.voice_recording.offers(draft) && !self.video_recording.is_for(draft);
        let composer = self.composer.view(self.suggesting(), offers, hint, wide, self.menu);
        // The column is there without a line too, or the field would lose the caret when one
        // comes or goes.
        let films = &self.video_recording.sources;
        let line = self
            .video_recording
            .view(draft, self.call.video(), self.say)
            .or_else(|| self.voice_recording.view(draft, films, self.say));
        let line = line.map(|line| iced::widget::container(line).padding(iced::padding::bottom(4)));
        column![line, composer].boxed()
    }

    /// A suggestion list is open above the composer, so the field hands it the keys that move
    /// through it, accept and close. A new list adds itself here.
    #[must_use]
    pub fn suggesting(&self) -> bool {
        self.commands.is_open(self.composer.draft())
            || self.emoji_suggestions.is_open(self.composer.draft())
            || self.mentions.is_open()
            || self.spelling.is_open(self.composer.draft())
    }

    /// The device picker, for its own messages.
    pub const fn device_picker_area(&mut self) -> &mut DevicePickerArea {
        &mut self.devices
    }

    /// The create-room and start-chat dialogs.
    #[must_use]
    pub const fn dialogs(&self) -> &DialogsArea {
        &self.dialogs
    }

    /// The dialogs, for their own messages.
    pub const fn dialogs_area(&mut self) -> &mut DialogsArea {
        &mut self.dialogs
    }

    /// The room list, for what the shell does with its rows.
    #[must_use]
    pub const fn room_list_area(&self) -> &RoomListArea {
        &self.room_list
    }

    /// Show the rail and the slice of the list it picks, to the rail and the room list.
    pub fn show_nav(&mut self, nav: &Arc<NavVm>) {
        self.rail.show_nav(Arc::clone(nav));
        self.room_list.show_nav(Arc::clone(nav));
    }

    /// Show the call presence of `room`, the room now on screen.
    pub fn show_open_room(&mut self, room: RoomId) {
        self.open_room = Some(room);
    }

    /// The room on screen, if one was opened.
    #[must_use]
    pub const fn open_room_id(&self) -> Option<&RoomId> {
        self.open_room.as_ref()
    }

    /// The settings screen, for its own messages.
    pub const fn settings_area(&mut self) -> &mut SettingsArea {
        &mut self.settings
    }

    /// The @mention picker, for its own messages and the composer's hook.
    pub const fn mentions_area(&mut self) -> &mut MentionPicker {
        &mut self.mentions
    }

    /// The encryption panel, for its own messages.
    pub const fn encryption_area(&mut self) -> &mut EncryptionArea {
        &mut self.encryption
    }

    /// The composer, for its own messages.
    pub const fn composer_area(&mut self) -> &mut ComposerArea {
        &mut self.composer
    }

    /// The timeline, for its own messages.
    pub const fn timeline_area(&mut self) -> &mut TimelineArea {
        &mut self.timeline
    }

    /// The call area, for the stage's own messages.
    pub const fn call_area(&mut self) -> &mut CallArea {
        &mut self.call
    }

    /// The panel sizes and the rooms drawer, for their own messages.
    pub const fn panels_area(&mut self) -> &mut PanelsArea {
        &mut self.panels
    }

    /// The panel sizes and the rooms drawer.
    #[must_use]
    pub const fn panels(&self) -> &PanelsArea {
        &self.panels
    }

    /// Apply a panels message, with the call as it stands.
    pub fn panels_update(&mut self, message: crate::panels::PanelMsg) {
        let held = self.call.held();
        self.panels
            .update_folded(message, held, self.watch.chat_folded());
    }

    /// The sign-in area, for the form's own messages.
    pub const fn sign_in_area(&mut self) -> &mut SignInArea {
        &mut self.sign_in
    }

    /// The room switcher card.
    pub const fn switcher_area(&mut self) -> &mut SwitcherArea {
        &mut self.switcher
    }
}

impl Frontend for IcedFrontend {
    type SignIn = SignInArea;
    type RoomList = RoomListArea;
    type Timeline = TimelineArea;
    type Composer = ComposerArea;
    type Encryption = EncryptionArea;
    type Call = CallArea;
    type ScreenShare = ShareArea;
    type Settings = SettingsArea;
    type Notifications = NoticesArea;
    type Keymap = ShortcutsArea;
    type Profile = ProfileArea;
    type Members = MembersArea;
    type Voice = VoiceArea;
    type CameraEffects = CameraEffectsArea;
    type DeviceCheck = DeviceCheckArea;
    type Ringing = RingingArea;
    // The tiles and the bar show them, so the call area holds them.
    type CallReactions = CallArea;

    fn sign_in(&mut self) -> &mut Self::SignIn {
        &mut self.sign_in
    }

    fn room_list(&mut self) -> &mut Self::RoomList {
        &mut self.room_list
    }

    fn timeline(&mut self) -> &mut Self::Timeline {
        &mut self.timeline
    }

    fn composer(&mut self) -> &mut Self::Composer {
        &mut self.composer
    }

    fn encryption(&mut self) -> &mut Self::Encryption {
        &mut self.encryption
    }

    fn call(&mut self) -> &mut Self::Call {
        &mut self.call
    }

    fn screen_share(&mut self) -> &mut Self::ScreenShare {
        &mut self.screen_share
    }

    fn settings(&mut self) -> &mut Self::Settings {
        &mut self.settings
    }

    fn notifications(&mut self) -> &mut Self::Notifications {
        &mut self.notifications
    }

    fn keymap(&mut self) -> &mut Self::Keymap {
        &mut self.keymap
    }

    fn profile(&mut self) -> &mut Self::Profile {
        &mut self.profile
    }

    fn members(&mut self) -> &mut Self::Members {
        &mut self.members
    }

    fn voice(&mut self) -> &mut Self::Voice {
        &mut self.voice
    }

    fn camera_effects(&mut self) -> &mut Self::CameraEffects {
        &mut self.camera_effects
    }

    fn device_check(&mut self) -> &mut Self::DeviceCheck {
        &mut self.device_check
    }

    fn call_reactions(&mut self) -> &mut Self::CallReactions {
        &mut self.call
    }

    fn ringing(&mut self) -> &mut Self::Ringing {
        &mut self.ringing
    }

    fn way_in(action: UserAction) -> WayIn {
        way_in_for(action)
    }
}

const fn control(name: &'static str) -> WayIn {
    WayIn::Control(ControlId::new(name))
}

/// Where the desktop client's user asks for `action`. The match has no wildcard, so an action
/// the core gains does not build until it is reached from here, and the check below refuses a
/// decline. That makes the build errors the list of what is left to build.
#[deny(clippy::wildcard_enum_match_arm)]
#[allow(clippy::too_many_lines, reason = "one line for each action")]
const fn way_in_for(action: UserAction) -> WayIn {
    match action {
        UserAction::UnlockStore => control("vault.unlock"),
        UserAction::ForgetSavedSignIn => control("vault.forget"),
        UserAction::FindServer => control("sign_in.find_server"),
        UserAction::SignInPassword => control("sign_in.password"),
        UserAction::SignInSso => control("sign_in.sso"),
        UserAction::SignInWithPhone => control("sign_in.phone"),
        UserAction::CancelSignIn => control("sign_in.cancel"),
        UserAction::OpenRoom => control("room_list.row"),
        UserAction::NextRoom => WayIn::Shortcut(KeyAction::NextRoom),
        UserAction::PreviousRoom => WayIn::Shortcut(KeyAction::PreviousRoom),
        UserAction::NextUnreadRoom => WayIn::Shortcut(KeyAction::NextUnreadRoom),
        UserAction::PreviousUnreadRoom => WayIn::Shortcut(KeyAction::PreviousUnreadRoom),
        UserAction::NextMention => WayIn::Shortcut(KeyAction::NextMention),
        UserAction::NextSpace => WayIn::Shortcut(KeyAction::NextSpace),
        UserAction::PreviousSpace => WayIn::Shortcut(KeyAction::PreviousSpace),
        UserAction::RoomBack => WayIn::Shortcut(KeyAction::RoomBack),
        UserAction::RoomForward => WayIn::Shortcut(KeyAction::RoomForward),
        UserAction::OpenSwitcher => WayIn::Shortcut(KeyAction::QuickSwitcher),
        UserAction::PickSpace => control("rail.entry"),
        // The button at the rail's foot, then the card it opens.
        UserAction::ArrangeSpaces => control("rail.folders"),
        // The filter beside the room list's heading.
        UserAction::FilterRooms => control("room_list.filter"),
        UserAction::SortRooms => control("room_list.sort"),
        UserAction::FoldSection => control("room_list.section"),
        // The plus under the spaces.
        UserAction::CreateSpace => control("rail.new_space"),
        UserAction::HideSpaces => control("room_list.spaces"),
        UserAction::CreateRoom => control("room_list.new_room"),
        // A line of the open room's menu in the list.
        UserAction::CloseRoom => control("room_menu.close_room"),
        // Leave room at the foot of the room panel, then the card's Leave.
        UserAction::LeaveRoom => control("leave.confirm"),
        // Report in the message's action menu, then Send report on the card.
        UserAction::ReportMessage => control("timeline.report"),
        // The last line of the filter's menu.
        UserAction::MarkAllRead => control("room_list.mark_all_read"),
        // A line of the menu a right click, or the Menu key, opens on a room's row.
        UserAction::MarkRoomRead | UserAction::MarkRoomUnread => control("room_menu.mark"),
        UserAction::TagRoom => control("room_menu.tag"),
        UserAction::ArchiveRoom => control("room_menu.archive"),
        UserAction::SetOwnSection => control("room_menu.own_section"),
        UserAction::OrderRoom => control("room_menu.move"),
        // The field of the start-chat card, which lists who it finds.
        UserAction::FindPeople => control("start_chat.person"),
        // Public rooms under the room list.
        UserAction::BrowseRooms => control("room_list.browse"),
        // Rooms in this space, under a space's rooms.
        UserAction::ExploreSpace => control("room_list.explore_space"),
        UserAction::JoinListedRooms => control("explore.join_all"),
        // Forward in the message's action menu, then Send beside a room.
        UserAction::Forward => control("timeline.forward"),
        // Join room under the room list, or a link to a room this account is not in.
        UserAction::JoinRoom => control("room_list.join_room"),
        // On the join card, for a room that takes requests.
        UserAction::AskToJoin => control("join.ask"),
        UserAction::StartDm => control("room_list.start_chat"),
        UserAction::AcceptInvite => control("invite.accept"),
        UserAction::DeclineInvite => control("invite.decline"),
        // Typing and Enter in the composer's field, and Ctrl+V there with a picture on
        // the clipboard.
        UserAction::EditDraft | UserAction::Send | UserAction::PastePicture => {
            control("composer.field")
        }
        // A row of the list that opens above the composer on a typed `:name`.
        UserAction::PickCommand => control("composer.command"),
        UserAction::PickEmoji => control("composer.emoji"),
        UserAction::OpenEmojiCard => control("composer.emoji_card"),
        UserAction::SendSticker => control("emoji_picker.sticker"),
        UserAction::UsePack => control("emoji_picker.use_pack"),
        UserAction::HidePack => control("emoji_picker.hide_pack"),
        // A row of the list a right-click or the Menu key opens on a misspelled word.
        UserAction::FixSpelling | UserAction::LearnWord => control("composer.spelling"),
        // A row of the @mention list that opens above the composer on `@`.
        UserAction::PickMention => control("composer.mention"),
        UserAction::EditPicture => control("composer.edit_picture"),
        // The composer's Attach button, or Ctrl+Shift+U in its field.
        UserAction::AttachFile => control("composer.attach"),
        UserAction::TakeScreenshot => control("composer.screenshot"),
        // Copy above a block of code.
        UserAction::CopyCode => control("timeline.copy_code"),
        // The spoiler itself, or Show spoiler in the message's action menu.
        UserAction::RevealSpoiler => control("timeline.spoiler"),
        // Under a message whose send failed.
        UserAction::RetrySend => control("timeline.retry_send"),
        UserAction::SendLater => control("composer.send_later"),
        UserAction::DeleteUnsent => control("timeline.delete_unsent"),
        // A reaction chip, or a quick reaction in the message's action bar.
        UserAction::React => control("timeline.react"),
        // An answer of the poll in its message.
        UserAction::VotePoll => control("timeline.poll_answer"),
        // End poll under the poll, and on the card it opens.
        UserAction::EndPoll => control("timeline.end_poll"),
        // The Poll button beside the composer.
        UserAction::CreatePoll => control("composer.poll"),
        // Beside the buttons that start a call.
        UserAction::PlanCall => control("call_bar.plan"),
        // Going and Can't go under the planned call.
        UserAction::AnswerPlannedCall => control("timeline.planned_call_answer"),
        // Reply in the message's action bar.
        UserAction::Reply => control("timeline.reply"),
        // Edit in the message's action bar, or Up in the empty composer.
        UserAction::Edit => control("timeline.edit"),
        // Delete in the message's action bar, then the delete card's Delete.
        UserAction::Delete => control("timeline.delete"),
        // A message's "N replies", which opens its thread.
        UserAction::OpenThread => control("timeline.thread"),
        // A scroll near the top of the timeline, or Try again when that failed.
        UserAction::LoadOlder => control("timeline.load_older"),
        // The quote above a reply, or a link to a message.
        UserAction::ShowMessage => control("timeline.quote"),
        // The button after the last row of an older part of the room, and the pills over it.
        UserAction::BackToReply => control("timeline.back_to_reply"),
        UserAction::LoadNewer => control("timeline.load_newer"),
        UserAction::ShowLatest => control("timeline.latest"),
        // A day heading in the timeline, then a day on the card.
        UserAction::JumpToDate => control("timeline.day"),
        // Its shortcut, or the Search button above the timeline.
        UserAction::PickMessage => WayIn::Shortcut(KeyAction::PickMessage),
        UserAction::SearchMessages => WayIn::Shortcut(KeyAction::SearchMessages),
        // The Mentions button at the top of the room list.
        UserAction::ShowMentions => control("rooms.mentions"),
        // The Calls line under it.
        UserAction::ShowPastCalls => control("rooms.past_calls"),
        // Copy link in the message's action bar.
        // Copy on the bar that shows while messages are being picked.
        UserAction::CopyMessages => control("timeline.copy_messages"),
        UserAction::CopyPermalink => control("timeline.copy_link"),
        UserAction::CopyRoomLink => control("room_menu.copy_link"),
        UserAction::ShowRoomCode => control("room_menu.show_code"),
        // Save in the action bar of a message with a picture or file.
        UserAction::PlayVideo => control("timeline.play_video"),
        UserAction::WriteOutVoice => control("timeline.write_out_voice"),
        UserAction::PlayVoice => control("timeline.play_voice"),
        UserAction::RecordVideo => control("composer.record_video"),
        UserAction::RecordVoice => control("composer.record_voice"),
        UserAction::SaveFile => control("timeline.save_file"),
        // Show in folder, on the line that says a file was saved.
        UserAction::HandOverFile => control("files.hand_over"),
        UserAction::ShowSavedFile => control("files.show_saved"),
        // A message's picture, which opens the picture viewer.
        UserAction::ViewPicture => control("timeline.picture"),
        // A link in a message, or its Open button in the message's action bar.
        UserAction::OpenLink => control("timeline.link"),
        // The button above the timeline: hides or shows the list, or opens the drawer.
        UserAction::ToggleRoomList => control("room_list.toggle"),
        UserAction::OpenSettings => control("settings.open"),
        UserAction::EditSetting => control("settings.row"),
        UserAction::JoinOrLeaveCall => control("call_bar.join_leave"),
        // The card that opens before a call is joined.
        UserAction::CheckDevices => control("device_check"),
        // The card that shows over everything while a call rings.
        UserAction::AnswerCall => control("ringing.join"),
        UserAction::DeclineCall => control("ringing.decline"),
        UserAction::RaiseHand => control("call_bar.hand"),
        UserAction::RingPerson => control("profile.ring_in"),
        UserAction::ReactInCall => control("call_bar.react"),
        UserAction::PlayCallSound => control("call_bar.soundboard"),
        UserAction::ToggleMicrophone => control("call_bar.microphone"),
        // The key the Voice page names, held; the microphone's menu turns the mode on.
        UserAction::PushToTalk => control("call_bar.push_to_talk"),
        // A person's Volume button on their tile, then the button under its slider.
        UserAction::AskToMute => WayIn::Menu(
            ControlId::new("call.tile_volume"),
            ControlId::new("call.tile_volume.ask_to_mute"),
        ),
        UserAction::LockCall => control("call.lock"),
        UserAction::LetIntoCall => control("call.lock.let_in"),
        UserAction::TakeOutOfCall => WayIn::Menu(
            ControlId::new("call.tile_volume"),
            ControlId::new("call.tile_volume.take_out"),
        ),
        UserAction::ShowVideoToCall => control("timeline.video_to_call"),
        UserAction::WatchTogether => control("call.watch_together"),
        UserAction::DismissMuteAsk => control("call_bar.mute_ask.dismiss"),
        UserAction::SplitCall => control("call.breakout"),
        UserAction::EndGroups => control("call.breakout.end"),
        UserAction::MoveToGroup => WayIn::Menu(
            ControlId::new("call.tile_volume"),
            ControlId::new("call.tile_volume.group"),
        ),
        UserAction::SetStage => control("call.stage"),
        UserAction::LetSpeak => WayIn::Menu(
            ControlId::new("call.tile_volume"),
            ControlId::new("call.tile_volume.let_speak"),
        ),
        UserAction::SetCallTopic => control("call.topic"),
        UserAction::CopyCallLink => control("call.copy_link"),
        UserAction::ToggleDeafen => control("call_bar.deafen"),
        UserAction::RecordCall => control("call_bar.record"),
        UserAction::ShowCaptions => control("call_bar.captions"),
        UserAction::ToggleCamera => control("call_bar.camera"),
        UserAction::PickDevice => control("call_bar.devices"),
        UserAction::ToggleScreenShare => control("call_bar.screen_share"),
        UserAction::SharePart => control("call_bar.share_part"),
        UserAction::ShareCamera => control("call_bar.share_camera"),
        UserAction::ToggleObsShare => control("call_bar.obs_share"),
        UserAction::PauseShare => control("call_bar.pause_share"),
        UserAction::SaveClip => control("call_bar.save_clip"),
        UserAction::NextShareAudio => control("call_bar.share_audio"),
        UserAction::ShareSound => control("call_bar.share_sound"),
        UserAction::FollowActiveTab => control("call_bar.follow_tab"),
        UserAction::PreviewShare => control("call.preview_share"),
        // Watch in the share prompt or on the person's tile.
        UserAction::WatchShare => control("call.watch_share"),
        UserAction::DrawOnShare => control("call.draw_on_share"),
        // Beside it, on a screen somebody else shares.
        UserAction::ControlScreen => control("call.control_screen"),
        // On the card over the share button while somebody asks or controls.
        UserAction::LetControlScreen => control("call_bar.control.allow"),
        // Retry on the tile of the person whose stream is paused.
        UserAction::RetryPausedMedia => control("call.retry_paused"),
        // A person's Volume button on their tile, then its slider.
        UserAction::SetParticipantVolume => WayIn::Menu(
            ControlId::new("call.tile_volume"),
            ControlId::new("call.tile_volume.slider"),
        ),
        // The same card, in its second row.
        UserAction::HideCallReactions => WayIn::Menu(
            ControlId::new("call.tile_volume"),
            ControlId::new("call.tile_volume.reactions"),
        ),
        UserAction::HearFirst => WayIn::Menu(
            ControlId::new("call.tile_volume"),
            ControlId::new("call.tile_volume.hear_first"),
        ),
        // Manage… beside Your sessions on the settings' account page, then a row's buttons.
        UserAction::ManageSessions => control("settings.sessions"),
        // On the line at the top of the window about a new sign-in.
        UserAction::AcceptSession => control("new_sessions.accept"),
        UserAction::RenameSession => control("sessions.rename"),
        // Show code… beside Link another device on the settings' account page.
        UserAction::SwitchAccount => control("accounts.use"),
        UserAction::AddAccount => control("accounts.add"),
        UserAction::LinkDevice => control("settings.link_device"),
        UserAction::EndSession => control("sessions.sign_out"),
        // Beside Password and email, and Close your account, on the same page.
        UserAction::OpenServerPage => control("settings.server_page"),
        UserAction::VerifySession => control("sessions.verify"),
        UserAction::StartVerification => control("encryption.start_verification"),
        UserAction::AnswerVerification => control("encryption.verification_step"),
        // On the line over the composer that says whose identity changed.
        UserAction::AcceptIdentity => control("identity.accept"),
        UserAction::SetUpRecovery => control("encryption.set_up"),
        UserAction::RestoreRecovery => control("encryption.restore"),
        // Each opens a form under the key backup, whose last button does it.
        UserAction::ChangeRecoveryKey => control("keys.change"),
        UserAction::CheckRecoveryKey => control("key_check.check"),
        // On the line at the top of the window that asks about the key.
        UserAction::PutOffKeyCheck => control("key_check.later"),
        UserAction::ExportRoomKeys => control("keys.export"),
        UserAction::ImportRoomKeys => control("keys.import"),
        UserAction::ResetIdentity => control("identity_reset.confirm"),
        UserAction::OpenProfile => control("timeline.sender"),
        // Save in the editor on one's own card.
        UserAction::EditProfile => control("profile.save"),
        // The Members button above the timeline, and the list's Close.
        UserAction::ToggleMemberList => control("timeline.members"),
        // The Threads button above the timeline, and the list's Close.
        UserAction::ListThreads => control("timeline.threads"),
        // Pin or Unpin in the message's action menu.
        UserAction::PinMessage => control("timeline.pin"),
        // The Room info button above the timeline, and the panel's Close.
        UserAction::MarkUnreadFrom => control("timeline.unread_from"),
        UserAction::ToggleRoomInfo => control("timeline.room_info"),
        // Translate in the message's action menu, and Hide beside the translation.
        UserAction::TranslateMessage => control("timeline.translate"),
        // Read aloud in the message's action menu, and Stop reading under the timeline.
        UserAction::ReadAloud => control("timeline.read_aloud"),
        UserAction::ExportChat => control("room_info.export"),
        // The mark on an edited message.
        UserAction::SeeEdits => control("timeline.edited"),
        // View source in the message's action menu.
        UserAction::SaveMessage => control("timeline.save_for_later"),
        // Remind me in the message's action menu, and in the saved messages.
        UserAction::RemindMe => control("timeline.remind_me"),
        UserAction::ListSaved => control("room_list.saved"),
        UserAction::ViewSource => control("timeline.view_source"),
        // Read beside a text file in a message.
        UserAction::ReadFile => control("timeline.read_file"),
        // Under a message that will not decrypt.
        UserAction::AskForKey => control("timeline.ask_for_key"),
        // "Always hide" on the message's menu.
        UserAction::HideEmoji => control("timeline.hide_emoji"),
        // "Show", under the message.
        UserAction::UncoverMessage => control("timeline.uncover"),
        // Edit or Change picture on the room panel.
        UserAction::ToggleRoomFiles => control("timeline.files"),
        UserAction::EditRoom => control("room_info.edit"),
        UserAction::SetForum => control("room_info.forum"),
        // Addresses on the room panel, then the change.
        UserAction::ChangeAddresses => control("room_info.addresses"),
        UserAction::SetRoomNotify => control("room_info.notify"),
        UserAction::ArrangeSpace => control("space_settings.rooms"),
        UserAction::InvitePerson => control("room_info.invite"),
        // Let in or Refuse under the person, on the room panel.
        UserAction::AnswerJoinRequest => control("room_info.answer"),
        // A step on the profile card of someone in the room, then the question's yes.
        UserAction::ModeratePerson => control("moderation.confirm"),
        UserAction::ChangeGroup => control("groups.change"),
        UserAction::OpenRoomPacks => control("pack_editor.open"),
        UserAction::ChangePack => control("pack_editor.change"),
        // On someone's profile card, and on the card the privacy settings open.
        UserAction::IgnorePerson => control("profile.ignore"),
        UserAction::SetFriend => control("profile.friend"),
        // The row under Mentions in the room list.
        UserAction::OpenFriends => control("room_list.friends"),
        UserAction::MutePerson => control("profile.mute_person"),
        UserAction::SetPresence => control("profile.presence"),
        UserAction::TellWhenOnline => control("profile.tell_when_online"),
        // The pill at the top right of a watched screen.
        UserAction::ToggleWatchChat => control("watch.chat_pill"),
        // Its shortcut, or Lock on the settings' privacy page.
        UserAction::LockApp => WayIn::Shortcut(KeyAction::LockApp),
        UserAction::UnlockApp => control("lock.unlock"),
        // The buttons beside the PIN on the settings' privacy page.
        UserAction::ChangePin => control("settings.pin"),
        // Its shortcut, or Save on the settings' telemetry page.
        UserAction::SaveDiagnostics => WayIn::Shortcut(KeyAction::SaveDiagnostics),
        UserAction::ShowShortcuts => WayIn::Shortcut(KeyAction::ShortcutsHelp),
        // Its shortcut, or Sign out on the settings' account page.
        UserAction::SignOut => WayIn::Shortcut(KeyAction::SignOut),
    }
}

// The desktop client offers everything: a declined action or an undrawn area fails the build.
const _: () = {
    let mut left = UserAction::ALL;
    while let Some((action, rest)) = left.split_first() {
        assert!(
            !matches!(way_in_for(*action), WayIn::Declined(_)),
            "photon-iced declines a UserAction; the desktop client must offer every one"
        );
        left = rest;
    }
    assert!(
        photon_api::frontend::draws_every_area::<IcedFrontend>(),
        "photon-iced leaves an area `Unsupported`; the desktop client must draw every one"
    );
};

#[cfg(test)]
mod tests {
    use photon_api::calls::{CallStatus, CallVm, ParticipantRow};
    use photon_api::rooms::{CallPerson, RoomRow, RoomsVm};
    use photon_api::strings::MessageId;

    use super::*;

    struct Words;

    impl StringsApi for Words {
        fn text(_: MessageId) -> &'static str {
            "?"
        }
    }

    fn person(name: &str, avatar: Option<&str>) -> CallPerson {
        CallPerson {
            user: photon_api::UserId::new(format!("@{name}:example.org")),
            name: name.into(),
            avatar: avatar.map(Arc::from),
        }
    }

    /// A GUI in a call with Ana, whose room lists her (with her picture) and Bo (in the
    /// room's call but not in this one, also with a picture).
    fn in_a_call() -> IcedFrontend {
        let mut gui = IcedFrontend::new::<Words>();
        let room = RoomRow {
            call: Arc::from([
                person("ana", Some("mxc://example.org/ana")),
                person("bo", Some("mxc://example.org/bo")),
                person("cy", None),
            ]),
            ..RoomRow::new(RoomId::new("!a:example.org"), "Standup")
        };
        gui.room_list.show_rooms(&Arc::from([room]), &RoomsVm::default());
        gui.call.show_call(&CallVm {
            status: CallStatus::Connected,
            participants: ["ana", "cy"]
                .iter()
                .map(|name| ParticipantRow {
                    me: false,
                    user: photon_api::UserId::new(format!("@{name}:example.org")),
                    speaking: false,
                    microphone_muted: false,
                    deafened: false,
                    music: false,
                    connection: photon_api::calls::LinkQuality::Fine,
                })
                .collect(),
            ..CallVm::default()
        });
        gui
    }

    #[test]
    fn the_window_wants_the_picture_of_each_person_in_the_call() {
        let gui = in_a_call();
        assert_eq!(
            gui.wanted_pictures(),
            [(MediaKey::new("mxc://example.org/ana"), PictureSize::Avatar)],
            "Bo is not in this call and Cy has no picture"
        );
    }

    #[test]
    fn a_callers_card_shows_their_loaded_picture() {
        let mut gui = in_a_call();
        assert!(gui.call_faces().is_empty(), "nothing has loaded");
        gui.pictures
            .hold_ready("mxc://example.org/ana", PictureSize::Avatar);
        gui.pictures
            .hold_ready("mxc://example.org/bo", PictureSize::Avatar);
        let faces = gui.call_faces();
        assert_eq!(faces.len(), 1, "only Ana is in this call with a picture");
        assert!(matches!(
            faces.get(&photon_api::UserId::new("@ana:example.org")),
            Some(crate::media::Shown::Ready { .. })
        ));
    }

    #[test]
    fn the_composer_timeline_and_tile_controls_are_the_ways_in() {
        let control = |name| WayIn::Control(ControlId::new(name));
        for (action, way) in [
            (UserAction::PickMention, control("composer.mention")),
            (UserAction::AttachFile, control("composer.attach")),
            (UserAction::PastePicture, control("composer.field")),
            (UserAction::PlayVideo, control("timeline.play_video")),
            (UserAction::WriteOutVoice, control("timeline.write_out_voice")),
            (UserAction::PlayVoice, control("timeline.play_voice")),
            (UserAction::RecordVideo, control("composer.record_video")),
            (UserAction::RecordVoice, control("composer.record_voice")),
            (UserAction::TakeScreenshot, control("composer.screenshot")),
            (UserAction::SaveFile, control("timeline.save_file")),
            (UserAction::ViewPicture, control("timeline.picture")),
            (
                UserAction::SetParticipantVolume,
                WayIn::Menu(
                    ControlId::new("call.tile_volume"),
                    ControlId::new("call.tile_volume.slider"),
                ),
            ),
        ] {
            assert_eq!(IcedFrontend::way_in(action), way, "{}", action.name());
        }
    }

    #[test]
    fn every_area_is_drawn_and_the_trait_hands_out_the_drawn_share_area() {
        let mut gui = IcedFrontend::new::<Words>();
        assert!(gui.unbuilt().is_empty(), "{:?}", gui.unbuilt());
        let through_trait: *const ShareArea = Frontend::screen_share(&mut gui);
        assert!(std::ptr::eq(through_trait, &raw const gui.screen_share));
    }
}
