//! UI systems. The rebuild-time check (quickstart §2) touches this file.

use bevy::app::PluginGroupBuilder;
use bevy::prelude::*;

pub mod attach;
pub mod avatars;
pub mod backdrop;
pub mod call_bar;
pub mod chat_cards;
pub mod chat_fold;
pub mod composer;
pub mod create_room;
pub mod delete;
pub mod device_picker;
pub mod draft_sync;
pub mod edit;
pub mod emoji_picker;
pub mod files;
pub mod fit;
pub mod focus;
pub mod focus_ring;
pub mod image_viewer;
pub mod invite;
pub mod keymap;
pub mod layout;
pub mod links;
pub mod logo;
pub mod media;
pub mod members;
pub mod mentions;
pub mod mic_badge;
pub mod panel;
pub mod quiet_panels;
pub mod panel_pointer;
pub mod panel_sizes;
pub mod participants;
pub mod passphrase;
pub mod paste;
pub mod profile;
pub mod profile_editor;
pub mod recovery;
pub mod reply;
pub mod room_list;
pub mod room_switcher;
pub mod save_diagnostics;
pub mod settings;
pub mod share_window;
pub mod share_zoom;
pub mod sign_in;
pub mod sign_out;
pub mod stage_avatars;
pub mod stage_chrome;
pub mod start_dm;
pub mod startup_error;
pub mod style;
pub mod sync_banner;
pub mod text_select;
pub mod tile_menu;
pub mod timeline;
pub mod typing;
pub mod verification;
pub mod voice;
pub mod watch_idle;
pub mod wheel_scroll;

use crate::client_bridge::{
    ClientBridgePlugin, CreateRoomBridgePlugin, EncryptionBridgePlugin, HistoryBridgePlugin,
    InviteBridgePlugin, MembersBridgePlugin, PresenceBridgePlugin, ProfileBridgePlugin,
    ReadReceiptBridgePlugin, StartDmBridgePlugin, TypingBridgePlugin, VoiceBridgePlugin,
};
use attach::AttachPlugin;
use avatars::AvatarsPlugin;
use backdrop::BackdropViewPlugin;
use call_bar::{CallBarPlugin, CallBarViewPlugin};
use composer::ComposerPlugin;
use draft_sync::DraftSyncPlugin;
use create_room::{CreateRoomPlugin, CreateRoomViewPlugin};
use delete::{DeletePlugin, DeleteViewPlugin};
use device_picker::{DevicePickerPlugin, DevicePickerViewPlugin};
use edit::EditPlugin;
use emoji_picker::{EmojiPickerPlugin, EmojiPickerViewPlugin};
use files::FilesPlugin;
use fit::FitPlugin;
use focus::FocusPlugin;
use focus_ring::FocusRingViewPlugin;
use image_viewer::{ImageViewerPlugin, ImageViewerViewPlugin};
use invite::InvitePlugin;
use keymap::KeymapPlugin;
use media::MediaPlugin;
use members::{MembersPlugin, MembersViewPlugin};
use mentions::{MentionsPlugin, MentionsViewPlugin};
use panel_pointer::PanelPointerPlugin;
use passphrase::{PassphrasePlugin, PassphraseViewPlugin};
use profile::{ProfilePlugin, ProfileViewPlugin};
use profile_editor::{ProfileEditorPlugin, ProfileEditorViewPlugin};
use recovery::{RecoveryPlugin, RecoveryViewPlugin};
use reply::ReplyPlugin;
use room_list::{RoomListPlugin, RoomListViewPlugin};
use room_switcher::{RoomSwitcherPlugin, RoomSwitcherViewPlugin};
use settings::{SettingsScreenPlugin, SettingsViewPlugin};
use sign_in::{SignInPlugin, SignInViewPlugin};
use sign_out::{SignOutPlugin, SignOutViewPlugin};
use stage_avatars::StageAvatarsViewPlugin;
use mic_badge::MicBadgePlugin;
use stage_chrome::StageChromeViewPlugin;
use start_dm::{StartDmPlugin, StartDmViewPlugin};
use sync_banner::{SyncBannerPlugin, SyncBannerViewPlugin};
use timeline::{TimelineLogicPlugin, TimelineViewPlugin};
use typing::TypingPlugin;
use verification::{VerificationPlugin, VerificationViewPlugin};

/// The chat screens' logic: the client bridge, the focus model, the sign-in form, the room
/// list, the timeline and the composer, with no rendering.
///
/// Headless tests add this; it needs a `ClientHandle` and the `RuntimePlugin`.
///
/// A feature adds its own plugin to `ChatLogicFeatures` on a line of its own, in the
/// alphabetical "features" block, so two features landing together touch different lines.
#[derive(Debug, Default, Clone, Copy)]
pub struct ChatLogicPlugin;

impl Plugin for ChatLogicPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ChatLogicFeatures);
    }
}

/// The plugins `ChatLogicPlugin` adds, one per line.
#[derive(Debug, Default, Clone, Copy)]
struct ChatLogicFeatures;

impl PluginGroup for ChatLogicFeatures {
    fn build(self) -> PluginGroupBuilder {
        PluginGroupBuilder::start::<Self>()
            // Core: everything below reads these.
            .add(ClientBridgePlugin)
            .add(FocusPlugin)
            // Features, alphabetical.
            .add(AttachPlugin)
            .add(AvatarsPlugin)
            .add(CallBarPlugin)
            .add(ComposerPlugin)
            .add(CreateRoomBridgePlugin)
            .add(CreateRoomPlugin)
            .add(DeletePlugin)
            .add(DevicePickerPlugin)
            .add(DraftSyncPlugin)
            .add(EditPlugin)
            .add(EmojiPickerPlugin)
            .add(EncryptionBridgePlugin)
            .add(FilesPlugin)
            .add(HistoryBridgePlugin)
            .add(ImageViewerPlugin)
            .add(InviteBridgePlugin)
            .add(InvitePlugin)
            .add(KeymapPlugin)
            .add(links::LinksPlugin)
            .add(MediaPlugin)
            .add(MembersBridgePlugin)
            .add(VoiceBridgePlugin)
            .add(MembersPlugin)
            .add(MentionsPlugin)
            .add(PassphrasePlugin)
            .add(paste::PastePlugin)
            .add(PresenceBridgePlugin)
            .add(ProfileBridgePlugin)
            .add(ProfilePlugin)
            .add(ProfileEditorPlugin)
            .add(ReadReceiptBridgePlugin)
            .add(RecoveryPlugin)
            .add(ReplyPlugin)
            .add(RoomListPlugin)
            .add(RoomSwitcherPlugin)
            .add(SettingsScreenPlugin)
            .add(crate::settings::sections::SettingsSectionsPlugin)
            .add(SignInPlugin)
            .add(SignOutPlugin)
            .add(StartDmBridgePlugin)
            .add(StartDmPlugin)
            .add(SyncBannerPlugin)
            .add(TimelineLogicPlugin)
            .add(TypingBridgePlugin)
            .add(TypingPlugin)
            .add(VerificationPlugin)
    }
}

/// The chat screens' views on texture-backed panels. Needs the render plugins.
///
/// A feature adds its view plugin on a line of its own, in the alphabetical "features" block.
#[derive(Debug, Default, Clone, Copy)]
pub struct ChatViewPlugin;

impl Plugin for ChatViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ChatViewFeatures);
    }
}

/// The plugins `ChatViewPlugin` adds, one per line.
#[derive(Debug, Default, Clone, Copy)]
struct ChatViewFeatures;

impl PluginGroup for ChatViewFeatures {
    fn build(self) -> PluginGroupBuilder {
        PluginGroupBuilder::start::<Self>()
            // Core: the shared look and the focus ring.
            .add(FocusRingViewPlugin)
            .add(BackdropViewPlugin)
            .add(FitPlugin)
            // Features, alphabetical.
            .add(CallBarViewPlugin)
            .add(chat_cards::ChatCardsPlugin)
            .add(chat_fold::ChatFoldPlugin)
            .add(CreateRoomViewPlugin)
            .add(DeleteViewPlugin)
            .add(DevicePickerViewPlugin)
            .add(EmojiPickerViewPlugin)
            .add(ImageViewerViewPlugin)
            .add(MembersViewPlugin)
            .add(MentionsViewPlugin)
            .add(MicBadgePlugin)
            .add(panel_sizes::PanelSizesPlugin)
            .add(PassphraseViewPlugin)
            .add(paste::PasteViewPlugin)
            .add(ProfileViewPlugin)
            .add(ProfileEditorViewPlugin)
            .add(RecoveryViewPlugin)
            .add(RoomListViewPlugin)
            .add(RoomSwitcherViewPlugin)
            .add(SettingsViewPlugin)
            .add(share_window::ShareWindowPlugin)
            .add(share_zoom::ShareZoomPlugin)
            .add(keymap::shortcuts_help::ShortcutsHelpViewPlugin)
            .add(SignInViewPlugin)
            .add(SignOutViewPlugin)
            .add(StageAvatarsViewPlugin)
            .add(StageChromeViewPlugin)
            .add(StartDmViewPlugin)
            .add(SyncBannerViewPlugin)
            .add(text_select::TextSelectPlugin)
            .add(TimelineViewPlugin)
            .add(VerificationViewPlugin)
            .add(watch_idle::WatchCalmPlugin)
            // Last: it hit-tests against every panel above.
            .add(PanelPointerPlugin)
    }
}

/// An opaque panel's fill.
pub const BACKGROUND: Color = Color::srgb(0.08, 0.08, 0.12);

/// Window clear colour: deep navy, so the backdrop's light reads as glowing in the dark.
pub const SCENE_BACKGROUND: Color = Color::srgb(0.01, 0.015, 0.05);

/// Registers the UI systems.
pub fn plugin(app: &mut App) {
    app.insert_resource(ClearColor(SCENE_BACKGROUND)).add_systems(
        PostUpdate,
        (
            panel::wake_shown_panels.before(bevy::camera::CameraUpdateSystems),
            panel::sleep_hidden_panels
                .after(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate),
        ),
    )
    // Last, so it sees every change this frame made before the render world extracts it.
    .add_systems(Last, quiet_panels::draw_changed_panels);
}
