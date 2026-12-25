//! `PhotonCore`: the one trait a GUI is generic over, sealed so only `photon-core` can
//! implement it (research R7).
//!
//! Rust cannot seal a trait to exactly one other crate. The sealing trait is nameable only
//! with feature `implementor`, which `scripts/check-crate-boundaries.sh` allows `photon-core`
//! alone to enable.

use crate::account_notify::AccountNotifyApi;
use crate::call_log::CallLogApi;
use crate::call_reactions::CallReactionsApi;
use crate::call_trust::CallTrustApi;
use crate::calls::CallApi;
use crate::camera_effects::CameraEffectsApi;
use crate::chat_log::ChatLogApi;
use crate::close_room::CloseRoomApi;
use crate::commands::CommandsApi;
use crate::connection::ConnectionApi;
use crate::delete_several::DeleteSeveralApi;
use crate::device_check::DeviceCheckApi;
use crate::drafts::DraftsApi;
use crate::addresses::AddressesApi;
use crate::edit_room::EditRoomApi;
use crate::emoji::EmojiApi;
use crate::encryption::EncryptionApi;
use crate::events::EventsApi;
use crate::explore::ExploreApi;
use crate::export::ExportApi;
use crate::identity_reset::IdentityResetApi;
use crate::ignore::IgnoreApi;
use crate::invite::InviteApi;
use crate::invite_block::InviteBlockApi;
use crate::forward::ForwardApi;
use crate::find_server::FindServerApi;
use crate::join::JoinApi;
use crate::join_requests::JoinRequestsApi;
use crate::jump::JumpApi;
use crate::kept_drafts::KeptDraftsApi;
use crate::jump_date::JumpDateApi;
use crate::key_check::KeyCheckApi;
use crate::keymap::KeymapApi;
use crate::keys::KeysApi;
use crate::leave::LeaveApi;
use crate::link_previews::LinkPreviewsApi;
use crate::link_device::LinkDeviceApi;
use crate::report::ReportApi;
use crate::links::LinksApi;
use crate::mark_all_read::MarkAllReadApi;
use crate::media::MediaApi;
use crate::members::MembersApi;
use crate::moderation::ModerationApi;
use crate::navigation::NavigationApi;
use crate::people::PeopleApi;
use crate::picture_edit::PictureEditApi;
use crate::polls::PollsApi;
use crate::phone_sign_in::PhoneSignInApi;
use crate::pins::PinsApi;
use crate::profiles::ProfilesApi;
use crate::removed::RemovedApi;
use crate::ring_ask::RingAskApi;
use crate::ring_in::RingInApi;
use crate::recording::RecordingApi;
use crate::ringing::RingingApi;
use crate::room_files::RoomFilesApi;
use crate::room_info::RoomInfoApi;
use crate::room_menu::RoomMenuApi;
use crate::room_notify::RoomNotifyApi;
use crate::rooms::RoomsApi;
use crate::saved::SavedApi;
use crate::search::SearchApi;
use crate::server_page::ServerPageApi;
use crate::session::SessionApi;
use crate::sessions::SessionsApi;
use crate::settings::SettingsApi;
use crate::share::ShareApi;
use crate::smaller::SmallerApi;
use crate::sounds::SoundsApi;
use crate::edits::EditsApi;
use crate::source::SourceApi;
use crate::space_folders::SpaceFoldersApi;
use crate::spaces::SpacesApi;
use crate::spelling::SpellingApi;
use crate::status_end::StatusEndApi;
use crate::streamer::StreamerApi;
use crate::strings::StringsApi;
use crate::sync::SyncApi;
use crate::text_file::TextFileApi;
use crate::thread_list::ThreadListApi;
use crate::timeline::TimelineApi;
use crate::unread_from::UnreadFromApi;
use crate::unreadable::UnreadableApi;
use crate::vault::VaultApi;
use crate::voice::VoiceApi;
use crate::voice_messages::VoiceMessagesApi;

mod private {
    /// Implemented by the core type, and only nameable with feature `implementor`.
    pub trait Sealed {}
}

#[cfg(feature = "implementor")]
pub use private::Sealed;

/// Everything the core offers a GUI.
///
/// Every area trait is `Sized`, so no GUI can hold the core or an area as `dyn`: a GUI is
/// generic over `C: PhotonCore` and each call is direct (SC-006).
pub trait PhotonCore:
    private::Sealed
    + SessionApi
    + RoomsApi
    + NavigationApi
    + TimelineApi
    + UnreadFromApi
    + DraftsApi
    + AddressesApi
    + EditRoomApi
    + EncryptionApi
    + IdentityResetApi
    + InviteApi
    + CallApi
    + CameraEffectsApi
    + ChatLogApi
    + ShareApi
    + SettingsApi
    + SmallerApi
    + SoundsApi
    + EditsApi
    + SourceApi
    + SpaceFoldersApi
    + SpacesApi
    + SpellingApi
    + StatusEndApi
    + StreamerApi
    + StringsApi
    + ForwardApi
    + JoinApi
    + JoinRequestsApi
    + KeyCheckApi
    + KeymapApi
    + KeysApi
    + MediaApi
    + EventsApi
    + PeopleApi
    + PictureEditApi
    + PollsApi
    + PhoneSignInApi
    + PinsApi
    + ExploreApi
    + SavedApi
    + ExportApi
    + FindServerApi
    + SearchApi
    + ServerPageApi
    + SessionsApi
    + ProfilesApi
    + MembersApi
    + IgnoreApi
    + InviteBlockApi
    + ModerationApi
    + RoomFilesApi
    + RoomInfoApi
    + MarkAllReadApi
    + RoomMenuApi
    + RoomNotifyApi
    + UnreadableApi
    + VaultApi
    + VoiceApi
    + VoiceMessagesApi
    + JumpApi
    + KeptDraftsApi
    + JumpDateApi
    + LeaveApi
    + LinkPreviewsApi
    + LinkDeviceApi
    + ReportApi
    + LinksApi
    + EmojiApi
    + SyncApi
    + CloseRoomApi
    + TextFileApi
    + ThreadListApi
    + CommandsApi
    + ConnectionApi
    + DeleteSeveralApi
    + DeviceCheckApi
    + RemovedApi
    + RingAskApi
    + RingInApi
    + RecordingApi
    + RingingApi
    + AccountNotifyApi
    + CallLogApi
    + CallReactionsApi
    + CallTrustApi
{
}

impl<T> PhotonCore for T where
    T: private::Sealed
        + SessionApi
        + RoomsApi
        + NavigationApi
        + TimelineApi
        + UnreadFromApi
        + DraftsApi
        + AddressesApi
        + EditRoomApi
        + EncryptionApi
        + IdentityResetApi
        + InviteApi
        + CallApi
        + CameraEffectsApi
        + ChatLogApi
        + ShareApi
        + SettingsApi
        + SmallerApi
        + SoundsApi
        + EditsApi
        + SourceApi
        + SpaceFoldersApi
        + SpacesApi
        + SpellingApi
        + StatusEndApi
        + StreamerApi
        + StringsApi
        + ForwardApi
        + JoinApi
        + JoinRequestsApi
        + KeyCheckApi
        + KeymapApi
        + KeysApi
        + MediaApi
        + EventsApi
        + PeopleApi
        + PictureEditApi
        + PollsApi
        + PhoneSignInApi
        + PinsApi
        + ExploreApi
        + SavedApi
        + ExportApi
        + FindServerApi
        + SearchApi
        + ServerPageApi
        + SessionsApi
        + ProfilesApi
        + MembersApi
        + IgnoreApi
        + InviteBlockApi
        + ModerationApi
        + RoomFilesApi
        + RoomInfoApi
        + MarkAllReadApi
        + RoomMenuApi
        + RoomNotifyApi
        + UnreadableApi
        + VaultApi
    + VoiceApi
    + VoiceMessagesApi
        + JumpApi
        + KeptDraftsApi
        + JumpDateApi
        + LeaveApi
        + LinkPreviewsApi
        + LinkDeviceApi
        + ReportApi
        + LinksApi
        + EmojiApi
        + SyncApi
        + CloseRoomApi
        + TextFileApi
        + ThreadListApi
        + CommandsApi
        + ConnectionApi
        + DeleteSeveralApi
        + DeviceCheckApi
        + RemovedApi
        + RingAskApi
        + RingInApi
        + RecordingApi
        + RingingApi
        + AccountNotifyApi
        + CallLogApi
        + CallReactionsApi
        + CallTrustApi
{
}
