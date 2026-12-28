//! The Bevy GUI as a `photon_api::Frontend` (spec 016).
//!
//! Every area has a real view here: the core pushes each one's snapshot to its panel, and the
//! Bevy systems draw from the panels.

use bevy::ecs::system::SystemParam;
use bevy::prelude::{Local, Res, Resource};
use photon_api::Frontend;
use photon_api::Unsupported;
use photon_api::frontend::VrOnly;
use photon_api::actions::{ControlId, UserAction, WayIn};
use photon_api::calls::CallVm;
use photon_api::keymap::Action as Chord;
use photon_api::members::MembersVm;
use photon_api::navigation::NavVm;
use photon_api::profiles::ProfileCardVm;
use photon_api::rooms::{RoomRow, RoomsVm};
use photon_api::settings::Page;

use crate::call::panel::CallPanel;
use crate::notifications::NotificationsPanel;
use crate::share::panel::ScreenSharePanel;
use crate::ui::composer::ComposerPanel;
use crate::ui::keymap::panel::KeymapPanel;
use crate::ui::members::MembersPanel;
use crate::ui::voice::{CameraEffectsPanel, VoicePanel};
use crate::ui::profile::ProfilePanel;
use crate::ui::recovery::EncryptionPanel;
use crate::ui::room_list::RoomListPanel;
use crate::ui::settings::SettingsPanel;
use crate::ui::sign_in::SignInPanel;
use crate::ui::timeline::TimelinePanel;

/// The Bevy GUI: one panel per area, each kept up to date by the core.
#[derive(Debug, Default, Resource)]
pub struct BevyFrontend {
    sign_in: SignInPanel,
    room_list: RoomListPanel,
    timeline: TimelinePanel,
    composer: ComposerPanel,
    encryption: EncryptionPanel,
    call: CallPanel,
    screen_share: ScreenSharePanel,
    settings: SettingsPanel,
    notifications: NotificationsPanel,
    keymap: KeymapPanel,
    profile: ProfilePanel,
    members: MembersPanel,
    voice: VoicePanel,
    camera_effects: CameraEffectsPanel,
    device_check: Unsupported<VrOnly>,
    call_reactions: Unsupported<VrOnly>,
    ringing: Unsupported<VrOnly>,
}

impl BevyFrontend {
    #[must_use]
    pub fn new() -> Self {
        Self {
            sign_in: SignInPanel::new(),
            room_list: RoomListPanel::new(),
            timeline: TimelinePanel::new(),
            composer: ComposerPanel::new(),
            encryption: EncryptionPanel::new(),
            call: CallPanel::new(),
            screen_share: ScreenSharePanel::new(),
            settings: SettingsPanel::new(),
            notifications: NotificationsPanel,
            keymap: KeymapPanel::new(),
            profile: ProfilePanel::new(),
            members: MembersPanel::new(),
            voice: VoicePanel::new(),
            camera_effects: CameraEffectsPanel::new(),
            device_check: Unsupported::new(),
            call_reactions: Unsupported::new(),
            ringing: Unsupported::new(),
        }
    }

    /// The room list as the core last showed it, for the systems that draw it.
    #[must_use]
    pub const fn shown_rooms(&self) -> &RoomListPanel {
        &self.room_list
    }

    /// The call as the core last showed it, for the systems that draw it.
    #[must_use]
    pub const fn shown_call(&self) -> &CallVm {
        self.call.shown()
    }

    /// The settings pages as the core last showed them, for the systems that draw them.
    #[must_use]
    pub const fn shown_settings(&self) -> &SettingsPanel {
        &self.settings
    }

    /// The profile card as the core last showed it; `None` while none is open.
    #[must_use]
    pub const fn shown_profile(&self) -> Option<&ProfileCardVm> {
        self.profile.card()
    }

    /// The member list as the core last showed it; `None` while none is open.
    #[must_use]
    pub const fn shown_members(&self) -> Option<&MembersVm> {
        self.members.list()
    }
}

/// The member list as the core last showed it, for a system that draws from it.
#[derive(SystemParam)]
pub struct ShownMembers<'w, 's> {
    gui: Res<'w, BevyFrontend>,
    seen: Local<'s, Option<u64>>,
}

impl ShownMembers<'_, '_> {
    #[must_use]
    pub fn list(&self) -> Option<&MembersVm> {
        self.gui.members.list()
    }

    /// Whether the list changed since this system last asked; true on its first ask.
    pub fn changed(&mut self) -> bool {
        let now = Some(self.gui.members.generation());
        let changed = *self.seen != now;
        *self.seen = now;
        changed
    }
}

/// The profile card as the core last showed it, for a system that draws from it.
#[derive(SystemParam)]
pub struct ShownProfile<'w, 's> {
    gui: Res<'w, BevyFrontend>,
    seen: Local<'s, Option<u64>>,
}

impl ShownProfile<'_, '_> {
    #[must_use]
    pub fn card(&self) -> Option<&ProfileCardVm> {
        self.gui.profile.card()
    }

    /// Whether the card changed since this system last asked; true on its first ask.
    pub fn changed(&mut self) -> bool {
        let now = Some(self.gui.profile.generation());
        let changed = *self.seen != now;
        *self.seen = now;
        changed
    }
}

/// The settings pages as the core last showed them, for a system that draws from them.
#[derive(SystemParam)]
pub struct ShownSettings<'w, 's> {
    gui: Res<'w, BevyFrontend>,
    seen: Local<'s, Option<u64>>,
}

impl ShownSettings<'_, '_> {
    /// The pages in the order the screen lists them.
    #[must_use]
    pub fn pages(&self) -> &[Page] {
        self.gui.settings.pages()
    }

    /// Whether the pages changed since this system last asked; true on its first ask.
    pub fn changed(&mut self) -> bool {
        let now = Some(self.gui.settings.generation());
        let changed = *self.seen != now;
        *self.seen = now;
        changed
    }
}

/// The room list as the core last showed it, for a system that draws from it.
#[derive(SystemParam)]
pub struct ShownRooms<'w, 's> {
    gui: Res<'w, BevyFrontend>,
    seen: Local<'s, Option<u64>>,
}

impl ShownRooms<'_, '_> {
    /// The rows, in list order.
    #[must_use]
    pub fn rows(&self) -> &[RoomRow] {
        self.gui.room_list.rows()
    }

    #[must_use]
    pub fn state(&self) -> &RoomsVm {
        self.gui.room_list.state()
    }

    /// The rail and the slice of the list it shows.
    #[must_use]
    pub fn nav(&self) -> &NavVm {
        self.gui.room_list.nav()
    }

    /// The rows the rail shows, in list order.
    #[must_use]
    pub fn visible(&self) -> Vec<&RoomRow> {
        self.gui.room_list.visible()
    }

    /// The row of the room with this id, if the list holds it.
    #[must_use]
    pub fn row(&self, id: &str) -> Option<&RoomRow> {
        self.rows().iter().find(|row| row.id.as_str() == id)
    }

    /// Whether the list changed since this system last asked; true on its first ask. A system
    /// that skips the ask on a frame (behind `||`) redraws once more on its next ask, which
    /// is harmless.
    pub fn changed(&mut self) -> bool {
        let now = Some(self.gui.room_list.generation());
        let changed = *self.seen != now;
        *self.seen = now;
        changed
    }
}

/// The call as the core last showed it, for a system that draws from it.
#[derive(SystemParam)]
pub struct ShownCall<'w, 's> {
    gui: Res<'w, BevyFrontend>,
    seen: Local<'s, Option<u64>>,
}

impl ShownCall<'_, '_> {
    #[must_use]
    pub fn vm(&self) -> &CallVm {
        self.gui.call.shown()
    }

    /// Whether the call changed since this system last asked; true on its first ask. A system
    /// that skips the ask on a frame (behind `||`) redraws once more on its next ask, which
    /// is harmless.
    pub fn changed(&mut self) -> bool {
        let now = Some(self.gui.call.generation());
        let changed = *self.seen != now;
        *self.seen = now;
        changed
    }
}

/// Bevy shows a formatted message's plain body, which has no code block or spoiler to act on.
const FORMATTED_MESSAGE: WayIn = WayIn::declined::<VrOnly>();

/// A `/` or `:name` typed in VR stays as typed.
const SHORTCODES: WayIn = WayIn::declined::<VrOnly>();

impl Frontend for BevyFrontend {
    type SignIn = SignInPanel;
    type RoomList = RoomListPanel;
    type Timeline = TimelinePanel;
    type Composer = ComposerPanel;
    type Encryption = EncryptionPanel;
    type Call = CallPanel;
    type ScreenShare = ScreenSharePanel;
    type Settings = SettingsPanel;
    type Notifications = NotificationsPanel;
    type Keymap = KeymapPanel;
    type Profile = ProfilePanel;
    type Members = MembersPanel;
    type Voice = VoicePanel;
    type CameraEffects = CameraEffectsPanel;
    type DeviceCheck = Unsupported<VrOnly>;
    type Ringing = Unsupported<VrOnly>;
    type CallReactions = Unsupported<VrOnly>;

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
        &mut self.call_reactions
    }

    fn ringing(&mut self) -> &mut Self::Ringing {
        &mut self.ringing
    }

    // Scoped, not crate-wide: a wildcard here would hide a new action from this GUI.
    #[deny(clippy::wildcard_enum_match_arm)]
    #[allow(clippy::too_many_lines, reason = "one line for each action")]
    fn way_in(action: UserAction) -> WayIn {
        let control = |name| WayIn::Control(ControlId::new(name));
        match action {
            UserAction::UnlockStore => control("passphrase.submit"),
            UserAction::ForgetSavedSignIn => control("passphrase.forget"),
            UserAction::SignInPassword => control("sign_in.password"),
            UserAction::SignInSso => control("sign_in.sso"),
            UserAction::CancelSignIn => control("sign_in.cancel"),
            UserAction::SignOut => WayIn::Shortcut(Chord::SignOut),
            UserAction::OpenRoom => control("room_list.row"),
            UserAction::NextRoom => WayIn::Shortcut(Chord::NextRoom),
            UserAction::PreviousRoom => WayIn::Shortcut(Chord::PreviousRoom),
            UserAction::NextUnreadRoom => WayIn::Shortcut(Chord::NextUnreadRoom),
            UserAction::PreviousUnreadRoom => WayIn::Shortcut(Chord::PreviousUnreadRoom),
            UserAction::OpenSwitcher => WayIn::Shortcut(Chord::QuickSwitcher),
            UserAction::PickSpace => control("room_list.rail"),
            UserAction::ToggleRoomList => WayIn::Shortcut(Chord::ToggleRoomList),
            UserAction::CreateRoom => WayIn::Shortcut(Chord::CreateRoom),
            UserAction::AcceptIdentity
            | UserAction::CloseRoom
            | UserAction::FindServer
            | UserAction::SignInWithPhone
            | UserAction::SwitchAccount
            | UserAction::AddAccount
            | UserAction::LeaveRoom
            | UserAction::ReportMessage
            | UserAction::ArrangeSpaces
            | UserAction::FilterRooms
            | UserAction::SortRooms
            | UserAction::FoldSection
            | UserAction::MarkAllRead
            | UserAction::FixSpelling
            | UserAction::LearnWord
            | UserAction::HideSpaces
            | UserAction::MarkRoomRead
            | UserAction::MarkRoomUnread
            | UserAction::CopyRoomLink
            | UserAction::ShowRoomCode
            | UserAction::TagRoom
            | UserAction::ArchiveRoom
            | UserAction::SetOwnSection
            | UserAction::OrderRoom
            | UserAction::FindPeople
            | UserAction::BrowseRooms
            | UserAction::VotePoll
            | UserAction::EndPoll
            | UserAction::CreatePoll
            | UserAction::PickMessage
            | UserAction::PlanCall
            | UserAction::AnswerPlannedCall
            | UserAction::TakeScreenshot
            | UserAction::SearchMessages
            | UserAction::ShowMentions
            | UserAction::ShowPastCalls
            | UserAction::ExploreSpace
            | UserAction::JoinListedRooms
            | UserAction::Forward
            | UserAction::JoinRoom
            | UserAction::AskToJoin
            | UserAction::RetrySend
            | UserAction::SendLater
            | UserAction::DeleteUnsent
            | UserAction::CheckDevices
            | UserAction::PlayCallSound
            | UserAction::AnswerCall
            | UserAction::DeclineCall
            | UserAction::RingPerson
            | UserAction::RecordCall
            | UserAction::ShowCaptions
            | UserAction::RaiseHand
            | UserAction::RetryPausedMedia
            | UserAction::ReactInCall
            | UserAction::HideCallReactions
            | UserAction::HearFirst
            | UserAction::SetStage
            | UserAction::LetSpeak
            | UserAction::SplitCall
            | UserAction::MoveToGroup
            | UserAction::EndGroups
            | UserAction::PushToTalk
            | UserAction::ListThreads
            | UserAction::AskToMute
            | UserAction::LockCall
            | UserAction::LetIntoCall
            | UserAction::TakeOutOfCall
            | UserAction::ShowVideoToCall
            | UserAction::WatchTogether
            | UserAction::DismissMuteAsk
            | UserAction::CopyMessages
            | UserAction::PinMessage
            | UserAction::EditPicture
            | UserAction::ToggleRoomFiles
            | UserAction::ExportChat
            | UserAction::MarkUnreadFrom
            | UserAction::ToggleRoomInfo
            | UserAction::ReadAloud
            | UserAction::SaveMessage
            | UserAction::RemindMe
            | UserAction::ListSaved
            | UserAction::SeeEdits
            | UserAction::TranslateMessage
            | UserAction::ViewSource
            | UserAction::PlayVideo
            | UserAction::WriteOutVoice
            | UserAction::PlayVoice
            | UserAction::RecordVideo
            | UserAction::RecordVoice
            | UserAction::ReadFile
            | UserAction::AskForKey
            | UserAction::HideEmoji
            | UserAction::OpenEmojiCard
            | UserAction::SendSticker
            | UserAction::UsePack
            | UserAction::HidePack
            | UserAction::UncoverMessage
            | UserAction::EditRoom
            | UserAction::SetForum
            | UserAction::SharePart
            | UserAction::ToggleDeafen
            | UserAction::ChangeAddresses
            | UserAction::SetRoomNotify
            | UserAction::ArrangeSpace
            | UserAction::SetCallTopic
            | UserAction::CopyCallLink
            | UserAction::CreateSpace
            | UserAction::InvitePerson
            | UserAction::AnswerJoinRequest
            | UserAction::ModeratePerson
            | UserAction::ChangeGroup
            | UserAction::OpenRoomPacks
            | UserAction::ChangePack
            | UserAction::IgnorePerson
            | UserAction::SetFriend
            | UserAction::OpenFriends
            | UserAction::MutePerson
            | UserAction::PreviewShare
            | UserAction::ManageSessions
            | UserAction::PauseShare
            | UserAction::HandOverFile
            | UserAction::SaveClip
            | UserAction::AcceptSession
            | UserAction::DrawOnShare
            | UserAction::ControlScreen
            | UserAction::LetControlScreen
            | UserAction::RenameSession
            | UserAction::LinkDevice
            | UserAction::EndSession
            | UserAction::OpenServerPage
            | UserAction::TellWhenOnline
            | UserAction::LockApp
            | UserAction::UnlockApp
            | UserAction::ChangePin
            | UserAction::VerifySession
            | UserAction::ChangeRecoveryKey
            | UserAction::CheckRecoveryKey
            | UserAction::PutOffKeyCheck
            | UserAction::ShareCamera
            | UserAction::ShowSavedFile
            | UserAction::ExportRoomKeys
            | UserAction::ImportRoomKeys
            | UserAction::ShareSound
            | UserAction::ResetIdentity
            | UserAction::NextMention
            | UserAction::NextSpace
            | UserAction::PreviousSpace
            | UserAction::RoomBack
            | UserAction::RoomForward => WayIn::declined::<VrOnly>(),
            UserAction::StartDm => WayIn::Shortcut(Chord::StartChat),
            UserAction::AcceptInvite => control("room_list.accept_invite"),
            UserAction::DeclineInvite => control("room_list.decline_invite"),
            UserAction::EditDraft => control("composer.field"),
            // Typing `/` or `:name` offers commands and emoji in the flat window only.
            UserAction::PickCommand | UserAction::PickEmoji => SHORTCODES,
            UserAction::PickMention => control("composer.mention"),
            UserAction::Send => control("composer.send"),
            UserAction::Reply => control("timeline.reply"),
            UserAction::Edit => control("timeline.edit"),
            UserAction::Delete => control("timeline.delete"),
            UserAction::React => control("timeline.react"),
            UserAction::OpenThread => control("timeline.thread"),
            UserAction::AttachFile => WayIn::Shortcut(Chord::Upload),
            UserAction::PastePicture => control("composer.paste_picture"),
            UserAction::SaveFile => control("timeline.save_file"),
            UserAction::ViewPicture => control("timeline.picture"),
            UserAction::CopyPermalink => control("timeline.copy_link"),
            UserAction::CopyCode | UserAction::RevealSpoiler => FORMATTED_MESSAGE,
            UserAction::OpenLink => control("timeline.link"),
            UserAction::LoadOlder => control("timeline.load_older"),
            UserAction::ShowMessage
            | UserAction::BackToReply
            | UserAction::LoadNewer
            | UserAction::ShowLatest
            | UserAction::JumpToDate => {
                WayIn::declined::<VrOnly>()
            }
            UserAction::JoinOrLeaveCall => WayIn::Shortcut(Chord::JoinOrLeaveCall),
            UserAction::ToggleMicrophone => WayIn::Shortcut(Chord::ToggleMicrophone),
            UserAction::ToggleCamera => WayIn::Shortcut(Chord::ToggleCamera),
            UserAction::PickDevice => WayIn::Shortcut(Chord::DevicePicker),
            UserAction::ToggleScreenShare => WayIn::Shortcut(Chord::ToggleScreenShare),
            UserAction::ToggleObsShare => WayIn::Shortcut(Chord::ToggleObsShare),
            UserAction::NextShareAudio => WayIn::Shortcut(Chord::ToggleShareAudio),
            UserAction::FollowActiveTab => WayIn::Shortcut(Chord::FollowActiveTab),
            UserAction::ToggleWatchChat => WayIn::Shortcut(Chord::ToggleWatchChat),
            UserAction::WatchShare => control("call.watch_share"),
            UserAction::SetParticipantVolume => WayIn::Menu(
                ControlId::new("call.tile_menu"),
                ControlId::new("call.tile_menu.volume"),
            ),
            UserAction::OpenProfile => control("timeline.sender"),
            UserAction::EditProfile => control("profile.save"),
            UserAction::ToggleMemberList => control("timeline.members"),
            UserAction::SetPresence => control("profile.presence"),
            UserAction::StartVerification => WayIn::Shortcut(Chord::VerifyDevice),
            UserAction::AnswerVerification => control("verification.answer"),
            UserAction::SetUpRecovery => WayIn::Shortcut(Chord::Recovery),
            UserAction::RestoreRecovery => control("recovery.restore"),
            UserAction::OpenSettings => WayIn::Shortcut(Chord::OpenSettings),
            UserAction::EditSetting => control("settings.row"),
            UserAction::SaveDiagnostics => WayIn::Shortcut(Chord::SaveDiagnostics),
            UserAction::ShowShortcuts => WayIn::Shortcut(Chord::ShortcutsHelp),
        }
    }
}

#[cfg(test)]
mod way_in_tests {
    use std::collections::HashSet;

    use photon_api::frontend::Reason;
    use photon_api::keymap::Action as Chord;

    use super::*;

    /// Bevy is the VR GUI: it may leave a new flat-window feature to the desktop client
    /// (photon-iced), but for no other reason.
    #[test]
    fn bevy_declines_an_action_only_because_it_is_for_vr() {
        for action in UserAction::ALL {
            if let WayIn::Declined(why) = BevyFrontend::way_in(*action) {
                assert_eq!(why, VrOnly::WHY, "{}", action.name());
            }
        }
    }

    /// The chords of actions left to the desktop client, which shares the keymap.
    const DESKTOP_ONLY: [(Chord, UserAction); 10] = [
        (Chord::LockApp, UserAction::LockApp),
        (Chord::MarkRoomRead, UserAction::MarkRoomRead),
        (Chord::NextMention, UserAction::NextMention),
        (Chord::NextSpace, UserAction::NextSpace),
        (Chord::PickMessage, UserAction::PickMessage),
        (Chord::PreviousSpace, UserAction::PreviousSpace),
        (Chord::RoomBack, UserAction::RoomBack),
        (Chord::RoomForward, UserAction::RoomForward),
        (Chord::SearchMessages, UserAction::SearchMessages),
        (Chord::ToggleDeafen, UserAction::ToggleDeafen),
    ];

    #[test]
    fn every_keymap_chord_is_the_way_in_to_some_action() {
        let used: HashSet<_> = UserAction::ALL
            .iter()
            .filter_map(|a| match BevyFrontend::way_in(*a) {
                WayIn::Shortcut(chord) => Some(chord),
                WayIn::Control(_) | WayIn::Menu(..) | WayIn::Declined(_) => None,
            })
            .collect();
        for chord in Chord::ALL {
            let left = DESKTOP_ONLY.iter().any(|(desktop, _)| *desktop == chord);
            assert_ne!(used.contains(&chord), left, "{chord:?}");
        }
        for (chord, action) in DESKTOP_ONLY {
            let way_in = BevyFrontend::way_in(action);
            assert!(matches!(way_in, WayIn::Declined(_)), "{chord:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use photon_api::frontend::{
        CallView, CameraEffectsView, ComposerView, EncryptionView, KeymapView, MembersView,
        NotificationView, ProfileView, RoomListView, ScreenShareView, SettingsView, SignInView,
        TimelineView, VoiceView,
    };

    use super::*;

    /// Which areas the Bevy GUI draws through the contract, by name.
    fn supported_areas<F: Frontend>() -> Vec<&'static str> {
        [
            ("sign_in", <F::SignIn as SignInView>::SUPPORTED),
            ("room_list", <F::RoomList as RoomListView>::SUPPORTED),
            ("timeline", <F::Timeline as TimelineView>::SUPPORTED),
            ("composer", <F::Composer as ComposerView>::SUPPORTED),
            ("encryption", <F::Encryption as EncryptionView>::SUPPORTED),
            ("call", <F::Call as CallView>::SUPPORTED),
            (
                "screen_share",
                <F::ScreenShare as ScreenShareView>::SUPPORTED,
            ),
            ("settings", <F::Settings as SettingsView>::SUPPORTED),
            (
                "notifications",
                <F::Notifications as NotificationView>::SUPPORTED,
            ),
            ("keymap", <F::Keymap as KeymapView>::SUPPORTED),
            ("profile", <F::Profile as ProfileView>::SUPPORTED),
            ("members", <F::Members as MembersView>::SUPPORTED),
            ("voice", <F::Voice as VoiceView>::SUPPORTED),
            (
                "camera_effects",
                <F::CameraEffects as CameraEffectsView>::SUPPORTED,
            ),
        ]
        .into_iter()
        .filter_map(|(area, supported)| supported.then_some(area))
        .collect()
    }

    #[test]
    fn every_area_has_moved_behind_the_contract() {
        assert_eq!(
            supported_areas::<BevyFrontend>(),
            vec![
                "sign_in",
                "room_list",
                "timeline",
                "composer",
                "encryption",
                "call",
                "screen_share",
                "settings",
                "notifications",
                "keymap",
                "profile",
                "members",
                "voice",
                "camera_effects",
            ]
        );
    }

    #[test]
    fn the_settings_panel_keeps_the_pages_it_is_shown() {
        use photon_api::settings::{PageInfo, Row, SettingsVm};

        let mut gui = BevyFrontend::new();
        let before = gui.shown_settings().generation();
        let shown = SettingsVm {
            pages: [Page {
                info: PageInfo {
                    id: "calls",
                    title: "Calls",
                    group: photon_api::settings::PageGroup::App,
                    order: 30,
                },
                rows: vec![Row::toggle("notify", "Notify", true)],
            }]
            .into(),
        };
        gui.settings().show_settings(&shown);
        assert_eq!(gui.shown_settings().pages(), &*shown.pages);
        assert_ne!(
            gui.shown_settings().generation(),
            before,
            "readers notice the new pages without Bevy change detection"
        );
    }

    #[test]
    fn the_keymap_panel_keeps_the_snapshot_it_is_shown() {
        use photon_api::keymap::{Action, Binding, Key, KeyChord, KeymapVm, ModifierStyle};

        let mut gui = BevyFrontend::new();
        let shown = KeymapVm {
            style: ModifierStyle::Mac,
            bindings: [Binding {
                action: Action::QuickSwitcher,
                chord: KeyChord::ctrl(Key::K),
                keys: "\u{2318}K".to_owned(),
            }]
            .into(),
            help: std::sync::Arc::default(),
        };
        gui.keymap().show_keymap(&shown);
        assert_eq!(gui.keymap().shown(), &shown);
    }

    #[test]
    fn the_room_list_panel_keeps_the_snapshot_it_is_shown() {
        use photon_api::RoomId;
        use photon_api::rooms::{RoomRow, RoomsVm};

        let mut gui = BevyFrontend::new();
        let before = gui.shown_rooms().generation();
        let rows = std::sync::Arc::from([RoomRow::new(RoomId::new("!a:example.org"), "General")]);
        let state = RoomsVm {
            loaded: true,
            ..RoomsVm::default()
        };
        gui.room_list().show_rooms(&rows, &state);
        assert_eq!(gui.shown_rooms().rows(), &*rows);
        assert_eq!(gui.shown_rooms().state(), &state);
        assert_ne!(
            gui.shown_rooms().generation(),
            before,
            "readers notice the new snapshot without Bevy change detection"
        );
    }

    #[test]
    fn the_timeline_panel_keeps_the_snapshot_it_is_shown() {
        use photon_api::timeline::TimelineVm;

        let mut gui = BevyFrontend::new();
        let shown = TimelineVm {
            at_start: true,
            ..TimelineVm::default()
        };
        gui.timeline().show_timeline(&shown);
        assert_eq!(gui.timeline().shown(), &shown);
    }

    #[test]
    fn the_sign_in_panel_keeps_the_snapshot_it_is_shown() {
        use photon_api::session::{SessionFailure, SessionState, SessionVm};

        let mut gui = BevyFrontend::new();
        let failed = SessionVm {
            state: SessionState::Failed(SessionFailure::BadCredentials),
            user: None,
        };
        gui.sign_in().show_session(&failed);
        assert_eq!(gui.sign_in().shown(), &failed);
    }

    #[test]
    fn the_composer_panel_keeps_the_draft_it_is_shown() {
        use photon_api::DraftId;
        use photon_api::drafts::DraftVm;

        let mut gui = BevyFrontend::new();
        let draft = DraftVm {
            text: "half a thought".into(),
            ..DraftVm::default()
        };
        gui.composer().show_draft(&DraftId::SearchQuery, &draft);
        assert_eq!(gui.composer().shown(&DraftId::SearchQuery), Some(&draft));
    }

    #[test]
    fn the_call_panel_keeps_the_snapshot_it_is_shown() {
        use photon_api::calls::{CallFailure, CallStatus, CallVm};

        let mut gui = BevyFrontend::new();
        let failed = CallVm {
            status: CallStatus::Failed(CallFailure::MediaServerUnreachable),
            ..CallVm::default()
        };
        gui.call().show_call(&failed);
        assert_eq!(gui.call().shown(), &failed);
    }

    #[test]
    fn the_screen_share_panel_keeps_the_share_and_prompt_it_is_shown() {
        use photon_api::share::{SharePromptVm, ShareVm, SharedAudio, SharedVideo};

        let mut gui = BevyFrontend::new();
        let share = ShareVm {
            video: SharedVideo::Window {
                title: "Notes".into(),
            },
            audio: SharedAudio::SystemMix,
            follow_active_tab: false,
            transcoded: false,
            audio_can_change: true,
            cut: photon_api::share_cut::ShareCut::default(),
            flow: photon_api::share::ShareFlow::Running,
        };
        gui.screen_share().show_share(Some(&share));
        gui.screen_share()
            .show_share_prompt(Some(&SharePromptVm::WaitingForStream));
        assert_eq!(gui.screen_share().shown_share(), Some(&share));
        assert_eq!(
            gui.screen_share().shown_prompt(),
            Some(&SharePromptVm::WaitingForStream)
        );
        gui.screen_share().show_share(None);
        assert_eq!(gui.screen_share().shown_share(), None);
    }

    #[test]
    fn the_encryption_panel_keeps_the_snapshot_it_is_shown() {
        use photon_api::encryption::{EncryptionFailure, EncryptionVm};

        let mut gui = BevyFrontend::new();
        let mut shown = EncryptionVm::default();
        shown.recovery.error = Some(EncryptionFailure::InvalidRecoveryKey);
        gui.encryption().show_encryption(&shown);
        assert_eq!(gui.encryption().shown(), &shown);
    }
}
