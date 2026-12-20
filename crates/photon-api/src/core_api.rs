//! `PhotonCore`: the one trait a GUI is generic over, sealed so only `photon-core` can
//! implement it (research R7).
//!
//! Rust cannot seal a trait to exactly one other crate. The sealing trait is nameable only
//! with feature `implementor`, which `scripts/check-crate-boundaries.sh` allows `photon-core`
//! alone to enable.

use crate::calls::CallApi;
use crate::drafts::DraftsApi;
use crate::emoji::EmojiApi;
use crate::encryption::EncryptionApi;
use crate::events::EventsApi;
use crate::keymap::KeymapApi;
use crate::links::LinksApi;
use crate::media::MediaApi;
use crate::members::MembersApi;
use crate::navigation::NavigationApi;
use crate::profiles::ProfilesApi;
use crate::rooms::RoomsApi;
use crate::session::SessionApi;
use crate::settings::SettingsApi;
use crate::share::ShareApi;
use crate::sounds::SoundsApi;
use crate::strings::StringsApi;
use crate::sync::SyncApi;
use crate::timeline::TimelineApi;
use crate::vault::VaultApi;

mod private {
    /// Implemented by the core type, and only nameable with feature `implementor`.
    pub trait Sealed {}
}

#[cfg(any(test, feature = "implementor"))]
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
    + DraftsApi
    + EncryptionApi
    + CallApi
    + ShareApi
    + SettingsApi
    + SoundsApi
    + StringsApi
    + KeymapApi
    + MediaApi
    + EventsApi
    + ProfilesApi
    + MembersApi
    + VaultApi
    + LinksApi
    + EmojiApi
    + SyncApi
{
}

impl<T> PhotonCore for T where
    T: private::Sealed
        + SessionApi
        + RoomsApi
        + NavigationApi
        + TimelineApi
        + DraftsApi
        + EncryptionApi
        + CallApi
        + ShareApi
        + SettingsApi
        + SoundsApi
        + StringsApi
        + KeymapApi
        + MediaApi
        + EventsApi
        + ProfilesApi
        + MembersApi
        + VaultApi
        + LinksApi
        + EmojiApi
        + SyncApi
{
}

#[cfg(test)]
mod tests {
    // The fake never runs its session methods; it only has to be a `PhotonCore`.
    #![allow(clippy::unimplemented)]

    use super::*;
    use crate::RoomId;
    use crate::rooms::{NewRoom, RoomRow, RoomsFailure, RoomsVm};
    use crate::session::{
        BoxFuture, PasswordSignIn, Session, SessionPoll, SessionSlot, SessionVm, SignInFailed,
        SignedIn, SignedOut, SignedOutAgain, SsoSignIn,
    };
    use crate::timeline::{MarkRead, TimelineError, TimelineVm};

    struct Fake(
        crate::Observable<crate::settings::SettingsVm>,
        crate::Observable<crate::calls::CallPrefs>,
    );
    impl Sealed for Fake {}
    impl SessionApi for Fake {
        fn session(&self) -> &crate::Observable<SessionVm> {
            unimplemented!()
        }
        fn restore(&self, _: Session<SignedOut>) -> BoxFuture<SessionSlot> {
            unimplemented!()
        }
        fn sign_in_password(
            &self,
            _: Session<SignedOut>,
            _: PasswordSignIn,
        ) -> BoxFuture<Result<Session<SignedIn>, SignInFailed>> {
            unimplemented!()
        }
        fn sign_in_sso(
            &self,
            _: Session<SignedOut>,
            _: SsoSignIn,
        ) -> BoxFuture<Result<Session<SignedIn>, SignInFailed>> {
            unimplemented!()
        }
        fn cancel_sign_in(&self) {}
        fn replace_sign_in(&self) {}
        fn sign_out(&self, _: Session<SignedIn>) -> BoxFuture<SignedOutAgain> {
            unimplemented!()
        }
        fn poll_session_ended(&self, _: Session<SignedIn>) -> SessionPoll {
            unimplemented!()
        }
        fn sign_out_card(&self) -> &crate::Observable<Option<crate::session::SignOutVm>> {
            unimplemented!()
        }
        fn ask_sign_out(&self) {}
        fn keep_session(&self) {}
        fn confirm_sign_out(&self, _: std::time::Duration) -> crate::session::SignOutStep {
            crate::session::SignOutStep::Idle
        }
        fn poll_sign_out(&self, _: std::time::Duration) -> crate::session::SignOutStep {
            crate::session::SignOutStep::Idle
        }
    }
    impl LinksApi for Fake {
        fn classify_link(&self, _: &str) -> Option<crate::links::LinkGo> {
            unimplemented!()
        }
        fn copy_permalink(
            &self,
            _: &RoomId,
            _: &crate::EventId,
        ) -> BoxFuture<Result<std::sync::Arc<str>, crate::links::PermalinkFailed>> {
            unimplemented!()
        }
    }
    impl EmojiApi for Fake {
        fn emoji(&self, _: &str) -> crate::emoji::EmojiVm {
            unimplemented!()
        }
        fn emoji_used(&self, _: &str) {}
    }
    impl RoomsApi for Fake {
        fn room_list(&self) -> &crate::ObservableList<RoomRow> {
            unimplemented!()
        }
        fn rooms(&self) -> &crate::Observable<RoomsVm> {
            unimplemented!()
        }
        fn parse_room_id(&self, _: &str) -> Result<RoomId, RoomsFailure> {
            unimplemented!()
        }
        fn forget_dialog_results(&self) {}
        fn forget_invite_failure(&self) {}

        fn reject_open_room(&self, _: &str, _: RoomsFailure) {}
        fn start_room_list(&self, _: &Session<SignedIn>) -> BoxFuture<Result<(), RoomsFailure>> {
            unimplemented!()
        }
        fn poll_room_list(&self, _: &Session<SignedIn>) {}
        fn open_room(
            &self,
            _: &Session<SignedIn>,
            _: RoomId,
        ) -> BoxFuture<Result<RoomId, RoomsFailure>> {
            unimplemented!()
        }
        fn create_room(
            &self,
            _: &Session<SignedIn>,
            _: NewRoom,
        ) -> BoxFuture<Result<RoomId, RoomsFailure>> {
            unimplemented!()
        }
        fn start_dm(
            &self,
            _: &Session<SignedIn>,
            _: String,
        ) -> BoxFuture<Result<RoomId, RoomsFailure>> {
            unimplemented!()
        }
        fn answer_invite(
            &self,
            _: &Session<SignedIn>,
            _: RoomId,
            _: bool,
        ) -> BoxFuture<Result<(), RoomsFailure>> {
            unimplemented!()
        }
    }
    impl crate::navigation::NavigationApi for Fake {
        fn navigation(&self) -> &crate::Observable<crate::navigation::NavVm> {
            unimplemented!()
        }
        fn show_rail_entry(&self, _: crate::navigation::RailEntry) {}
        fn move_rail(&self, _: bool) {}
        fn step_room(&self, _: crate::navigation::RoomStep) -> Option<RoomId> {
            None
        }
        fn switcher(&self) -> crate::navigation::SwitcherVm {
            crate::navigation::SwitcherVm::default()
        }
    }
    impl TimelineApi for Fake {
        fn timeline(&self) -> &crate::Observable<TimelineVm> {
            unimplemented!()
        }
        fn show_room(&self, _: Option<&str>) {}
        fn pump(&self) {}
        fn parse_event_id(&self, _: &str) -> Option<crate::EventId> {
            None
        }
        fn parse_user_id(&self, _: &str) -> Option<crate::UserId> {
            None
        }
        fn send(
            &self,
            _: &Session<SignedIn>,
            _: crate::timeline::OutgoingMessage,
        ) -> BoxFuture<Result<(), TimelineError>> {
            unimplemented!()
        }
        fn react(
            &self,
            _: &Session<SignedIn>,
            _: &crate::EventId,
            _: &str,
        ) -> BoxFuture<Result<(), TimelineError>> {
            unimplemented!()
        }
        fn load_older(&self) -> Option<BoxFuture<()>> {
            None
        }
        fn send_file(
            &self,
            _: &Session<SignedIn>,
            _: crate::timeline::FileToSend,
        ) -> BoxFuture<Result<(), crate::timeline::SendFileFailed>> {
            unimplemented!()
        }
        fn redact(
            &self,
            _: &Session<SignedIn>,
            _: &crate::EventId,
            _: &crate::capabilities::CanRedact,
        ) -> BoxFuture<Result<(), TimelineError>> {
            unimplemented!()
        }
        fn edit(
            &self,
            _: &Session<SignedIn>,
            _: &crate::EventId,
            _: String,
            _: &crate::capabilities::CanEdit,
        ) -> BoxFuture<Result<(), crate::timeline::EditFailed>> {
            unimplemented!()
        }
        fn thread(&self) -> &crate::Observable<crate::timeline::ThreadVm> {
            unimplemented!()
        }
        fn open_thread(
            &self,
            _: &Session<SignedIn>,
            _: &crate::EventId,
        ) -> BoxFuture<Result<(), crate::timeline::ThreadFailed>> {
            unimplemented!()
        }
        fn close_thread(&self) {}
        fn mark_read(&self, _: crate::Millis) -> MarkRead {
            MarkRead::Nothing
        }
        fn notice_typing(&self, _: &crate::DraftId, _: crate::Millis) -> Option<BoxFuture<()>> {
            unimplemented!()
        }
        fn focus_changed(&self, _: bool) {}
    }
    impl DraftsApi for Fake {
        fn draft(&self, _: &crate::DraftId) -> crate::drafts::DraftVm {
            unimplemented!()
        }
        fn edit_draft(
            &self,
            _: &crate::DraftId,
            _: crate::drafts::DraftEdit,
        ) -> Result<crate::drafts::DraftVm, crate::drafts::DraftError> {
            unimplemented!()
        }
        fn clear_draft(&self, _: &crate::DraftId) {}
        fn composer_draft_id(&self, _: &str, _: Option<&str>) -> crate::DraftId {
            unimplemented!()
        }
        fn mentions(&self) -> &crate::Observable<crate::drafts::MentionsVm> {
            unimplemented!()
        }
        fn mention_caret(
            &self,
            _: &Session<SignedIn>,
            _: &crate::DraftId,
            _: usize,
        ) -> Option<BoxFuture<()>> {
            unimplemented!()
        }
        fn pick_mention(
            &self,
            _: &crate::DraftId,
            _: &crate::drafts::MentionTarget,
        ) -> Option<crate::drafts::MentionPick> {
            unimplemented!()
        }
        fn outgoing_mentions(&self, _: &crate::DraftId) -> Vec<crate::drafts::MentionSpan> {
            unimplemented!()
        }
        fn outgoing(&self, _: &crate::DraftId) -> Option<crate::drafts::OutgoingDraft> {
            unimplemented!()
        }
        fn attach(
            &self,
            _: &crate::DraftId,
            _: crate::drafts::DraftAttachment,
        ) -> crate::drafts::DraftVm {
            unimplemented!()
        }
        fn discard_attachment(&self, _: &crate::DraftId) -> crate::drafts::DraftVm {
            unimplemented!()
        }
        fn reply_to(&self, _: &crate::DraftId, _: &crate::EventId) -> Option<crate::drafts::ReplyVm> {
            unimplemented!()
        }
        fn reply(&self, _: &crate::DraftId) -> Option<crate::drafts::ReplyVm> {
            unimplemented!()
        }
        fn cancel_reply(&self, _: &crate::DraftId) {
            unimplemented!()
        }
        fn reply_sent(&self, _: &crate::DraftId, _: &crate::EventId) {
            unimplemented!()
        }
    }
    impl EncryptionApi for Fake {
        fn encryption(&self) -> &crate::Observable<crate::encryption::EncryptionVm> {
            unimplemented!()
        }
        fn refresh_encryption(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
            unimplemented!()
        }
        fn poll_encryption(&self, _: &Session<SignedIn>) {}
        fn start_verification(
            &self,
            _: &Session<SignedIn>,
            _: crate::encryption::VerifyWith,
        ) -> BoxFuture<()> {
            unimplemented!()
        }
        fn verification_step(
            &self,
            _: &Session<SignedIn>,
            _: crate::encryption::VerificationCommand,
        ) -> BoxFuture<()> {
            unimplemented!()
        }
        fn setup_recovery(
            &self,
            _: &Session<SignedIn>,
            _: Option<crate::encryption::RecoveryKey>,
        ) -> BoxFuture<Result<crate::encryption::RecoveryKey, crate::encryption::EncryptionFailure>>
        {
            unimplemented!()
        }
        fn restore_recovery(
            &self,
            _: &Session<SignedIn>,
            _: crate::encryption::RecoveryKey,
        ) -> BoxFuture<Result<(), crate::encryption::EncryptionFailure>> {
            unimplemented!()
        }
        fn forget_encryption(&self) {}
    }
    impl CallApi for Fake {
        fn call(&self) -> &crate::Observable<crate::calls::CallVm> {
            unimplemented!()
        }
        fn idle_call(&self) -> crate::calls::Call<crate::calls::Idle> {
            unimplemented!()
        }
        fn join(
            &self,
            _: &Session<SignedIn>,
            _: crate::calls::Call<crate::calls::Idle>,
            _: crate::RoomId,
        ) -> BoxFuture<Result<crate::calls::Call<crate::calls::Joined>, crate::calls::JoinFailed>>
        {
            unimplemented!()
        }
        fn leave(
            &self,
            _: crate::calls::Call<crate::calls::Joined>,
        ) -> BoxFuture<crate::calls::Call<crate::calls::Idle>> {
            unimplemented!()
        }
        fn set_microphone_muted(&self, _: &crate::calls::Call<crate::calls::Joined>, _: bool) {}
        fn set_camera_on(&self, _: &crate::calls::Call<crate::calls::Joined>, _: bool) {}
        fn list_devices(&self, _: &crate::calls::Call<crate::calls::Joined>) {}
        fn choose_device(
            &self,
            _: &crate::calls::Call<crate::calls::Joined>,
            _: crate::calls::DeviceKind,
            _: Option<std::sync::Arc<str>>,
        ) {
        }
        fn set_participant_volume(
            &self,
            _: &crate::calls::Call<crate::calls::Joined>,
            _: &crate::UserId,
            _: crate::Volume,
        ) {
        }
        fn watch(&self) -> &crate::Observable<crate::calls::WatchVm> {
            unimplemented!()
        }
        fn watch_activity(&self, _: bool, _: bool, _: crate::Millis) -> Option<crate::Millis> {
            unimplemented!()
        }
    }
    impl ShareApi for Fake {
        fn start_screen_share(&self, _: &crate::calls::Call<crate::calls::Joined>) {}
        fn start_stream_share(&self, _: &crate::calls::Call<crate::calls::Joined>) {}
        fn stop_share(&self, _: &crate::calls::Call<crate::calls::Joined>) {}
        fn next_share_audio(&self, _: &crate::calls::Call<crate::calls::Joined>) {}
        fn set_follow_active_tab(&self, _: &crate::calls::Call<crate::calls::Joined>, _: bool) {}
        fn watch_share(
            &self,
            _: &crate::calls::Call<crate::calls::Joined>,
            _: &crate::UserId,
            _: bool,
        ) {
        }
    }
    impl SettingsApi for Fake {
        fn settings(&self) -> &crate::Observable<crate::settings::SettingsVm> {
            &self.0
        }

        fn edit_setting(
            &self,
            _: &str,
            _: &str,
            _: crate::settings::Edit,
        ) -> Result<(), crate::settings::SettingsEditError> {
            Ok(())
        }

        fn call_prefs(&self) -> &crate::Observable<crate::calls::CallPrefs> {
            &self.1
        }
    }
    impl SoundsApi for Fake {}
    impl MembersApi for Fake {
        fn members(&self) -> &crate::Observable<Option<crate::members::MembersVm>> {
            unimplemented!()
        }
        fn open_members(&self, _: &Session<SignedIn>, _: RoomId) -> Option<BoxFuture<()>> {
            None
        }
        fn close_members(&self) {}
    }

    impl ProfilesApi for Fake {
        fn profile_card(&self) -> &crate::Observable<Option<crate::profiles::ProfileCardVm>> {
            unimplemented!()
        }
        fn open_profile(
            &self,
            _: &Session<SignedIn>,
            _: crate::UserId,
            _: Option<RoomId>,
        ) -> Option<BoxFuture<()>> {
            None
        }
        fn close_profile(&self) {}
        fn save_profile(
            &self,
            _: &Session<SignedIn>,
            _: crate::profiles::ProfileEdit,
        ) -> BoxFuture<Result<(), crate::profiles::ProfileSaveFailure>> {
            Box::pin(async { Ok(()) })
        }
        fn presence_refresh(&self) -> Option<BoxFuture<()>> {
            None
        }
        fn my_presence(&self) -> &crate::Observable<crate::profiles::MyPresenceVm> {
            unimplemented!()
        }
        fn set_presence(
            &self,
            _: &Session<SignedIn>,
            _: crate::profiles::PresenceChoice,
        ) -> BoxFuture<()> {
            Box::pin(async {})
        }
        fn notice_idle(&self, _: &Session<SignedIn>, _: bool) -> Option<BoxFuture<()>> {
            None
        }
    }
    impl StringsApi for Fake {
        fn text(_: crate::strings::MessageId) -> &'static str {
            ""
        }
    }
    impl KeymapApi for Fake {
        fn keymap(&self) -> &crate::Observable<crate::keymap::KeymapVm> {
            unimplemented!()
        }
        fn rebind(
            &self,
            _: crate::keymap::Action,
            _: Option<crate::keymap::KeyChord>,
        ) -> Result<(), crate::keymap::Conflict> {
            Ok(())
        }
    }
    impl MediaApi for Fake {
        fn picture(
            &self,
            _: &crate::media::MediaKey,
            _: crate::media::PictureSize,
        ) -> crate::media::PictureRequest {
            unimplemented!()
        }
        fn saving_line(&self, _: &str) -> String {
            unimplemented!()
        }
        fn save_file(
            &self,
            _: &crate::media::MediaKey,
            _: &str,
        ) -> Result<
            BoxFuture<Result<crate::media::SavedFile, crate::media::MediaFailed>>,
            crate::media::MediaFailed,
        > {
            unimplemented!()
        }
        fn open_saved(&self, _: &crate::media::SavedFile) -> Result<(), crate::media::MediaFailed> {
            unimplemented!()
        }
    }
    impl crate::sync::SyncApi for Fake {
        fn sync(&self) -> &crate::Observable<crate::sync::SyncVm> {
            unimplemented!()
        }
        fn poll_sync(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
            unimplemented!()
        }
        fn restart_sync(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
            unimplemented!()
        }
    }
    impl crate::vault::VaultApi for Fake {
        fn vault(&self) -> &crate::Observable<crate::vault::VaultVm> {
            unimplemented!()
        }
        fn gate(&self) -> crate::vault::Vault<crate::vault::Checking> {
            unimplemented!()
        }
        fn probe(
            &self,
            _: crate::vault::Vault<crate::vault::Checking>,
        ) -> BoxFuture<crate::vault::VaultSlot> {
            unimplemented!()
        }
        fn retry(
            &self,
            _: crate::vault::Vault<crate::vault::Unavailable>,
        ) -> crate::vault::Vault<crate::vault::Checking> {
            unimplemented!()
        }
        fn submit(
            &self,
            _: crate::vault::Vault<crate::vault::Asking>,
            _: crate::session::Password,
            _: crate::session::Password,
        ) -> BoxFuture<crate::vault::VaultSlot> {
            unimplemented!()
        }
        fn forget_saved(
            &self,
            _: crate::vault::Vault<crate::vault::Asking>,
        ) -> BoxFuture<crate::vault::VaultSlot> {
            unimplemented!()
        }
    }
    impl EventsApi for Fake {
        fn attach_events(&self, _: std::sync::Arc<dyn crate::events::EventSink>) {}
        fn detach_events(&self) {}
    }

    const fn needs_core<C: PhotonCore>() {}

    #[test]
    fn a_type_with_every_feature_trait_and_the_seal_is_a_core() {
        needs_core::<Fake>();
    }
}
