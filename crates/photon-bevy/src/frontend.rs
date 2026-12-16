//! The Bevy GUI as a `photon_api::Frontend` (spec 016).
//!
//! This is the registry each migration lane edits: a lane that moves an area behind the
//! contract replaces that area's `Unsupported<NotYetMoved>` here with the real view, in the
//! same change that deletes the Bevy-side logic it replaces. When no `NotYetMoved` is left
//! (task T045), the reason is deleted so it cannot be reused.

use bevy::ecs::system::SystemParam;
use bevy::prelude::{Local, Res, Resource};
use photon_api::Frontend;
use photon_api::calls::CallVm;
use photon_api::rooms::{RoomRow, RoomsVm};
use photon_api::settings::Page;

use crate::call::panel::CallPanel;
use crate::notifications::NotificationsPanel;
use crate::share::panel::ScreenSharePanel;
use crate::ui::composer::ComposerPanel;
use crate::ui::keymap::panel::KeymapPanel;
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
}

#[cfg(test)]
mod tests {
    use photon_api::frontend::{
        CallView, ComposerView, EncryptionView, KeymapView, NotificationView, RoomListView,
        ScreenShareView, SettingsView, SignInView, TimelineView,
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
                "keymap"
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
        use photon_api::keymap::{Action, Key, KeyChord, KeymapVm, ModifierStyle};

        let mut gui = BevyFrontend::new();
        let shown = KeymapVm {
            style: ModifierStyle::Mac,
            bindings: [(Action::QuickSwitcher, KeyChord::ctrl(Key::K))].into(),
        };
        gui.keymap().show_keymap(&shown);
        assert_eq!(gui.keymap().shown(), &shown);
    }

    #[test]
    fn the_room_list_panel_keeps_the_snapshot_it_is_shown() {
        use photon_api::RoomId;
        use photon_api::rooms::{Membership, RoomKind, RoomRow, RoomsVm, UnreadBadge};

        let mut gui = BevyFrontend::new();
        let before = gui.shown_rooms().generation();
        let rows = [RoomRow {
            id: RoomId::new("!a:example.org"),
            name: "General".into(),
            membership: Membership::Joined,
            kind: RoomKind::Room,
            unread: UnreadBadge::None,
            mentions: 0,
            avatar: None,
            call: [].into(),
            order_key: 0,
        }];
        let state = RoomsVm {
            loaded: true,
            ..RoomsVm::default()
        };
        gui.room_list().show_rooms(&rows, &state);
        assert_eq!(gui.shown_rooms().rows(), &rows);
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
            mentions: [].into(),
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
