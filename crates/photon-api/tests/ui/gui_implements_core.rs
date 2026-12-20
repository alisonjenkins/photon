// A GUI crate must not be able to implement the core: `PhotonCore` is sealed, and the seal
// is only nameable with feature `implementor`. Every feature trait is implemented here, so
// the seal is the one thing missing.
use photon_api::PhotonCore;
use photon_api::RoomId;
use photon_api::calls::CallApi;
use photon_api::drafts::DraftsApi;
use photon_api::encryption::EncryptionApi;
use photon_api::events::{EventSink, EventsApi};
use photon_api::keymap::KeymapApi;
use photon_api::media::{MediaApi, MediaFailed, MediaKey, PictureRequest, PictureSize, SavedFile};
use photon_api::rooms::{NewRoom, RoomRow, RoomsApi, RoomsFailure, RoomsVm};
use photon_api::sealed::Sealed;
use photon_api::session::{
    BoxFuture, PasswordSignIn, Session, SessionApi, SessionPoll, SessionSlot, SessionVm,
    SignInFailed, SignedIn, SignedOut, SignedOutAgain, SsoSignIn,
};
use photon_api::settings::SettingsApi;
use photon_api::share::ShareApi;
use photon_api::sounds::SoundsApi;
use photon_api::sync::{SyncApi, SyncVm};
use photon_api::timeline::TimelineApi;
use photon_api::vault::{Asking, Checking, Unavailable, Vault, VaultApi, VaultSlot, VaultVm};

struct Gui;

impl Sealed for Gui {}
// SessionApi is implemented at the end of the file.
// CallApi, DraftsApi, EncryptionApi, RoomsApi and TimelineApi are implemented at the end of the file.
impl ShareApi for Gui {}
// SettingsApi and MediaApi are implemented at the end of the file.
impl SoundsApi for Gui {}
// StringsApi is implemented at the end of the file.
impl KeymapApi for Gui {
    fn keymap(&self) -> &photon_api::Observable<photon_api::keymap::KeymapVm> {
        unimplemented!()
    }
    fn rebind(
        &self,
        _: photon_api::keymap::Action,
        _: Option<photon_api::keymap::KeyChord>,
    ) -> Result<(), photon_api::keymap::Conflict> {
        Ok(())
    }
}
impl EventsApi for Gui {
    fn attach_events(&self, _: std::sync::Arc<dyn EventSink>) {}
    fn detach_events(&self) {}
}
impl VaultApi for Gui {
    fn vault(&self) -> &photon_api::Observable<VaultVm> {
        unimplemented!()
    }
    fn gate(&self) -> Vault<Checking> {
        unimplemented!()
    }
    fn probe(&self, _: Vault<Checking>) -> BoxFuture<VaultSlot> {
        unimplemented!()
    }
    fn retry(&self, _: Vault<Unavailable>) -> Vault<Checking> {
        unimplemented!()
    }
    fn submit(
        &self,
        _: Vault<Asking>,
        _: photon_api::session::Password,
        _: photon_api::session::Password,
    ) -> BoxFuture<VaultSlot> {
        unimplemented!()
    }
    fn forget_saved(&self, _: Vault<Asking>) -> BoxFuture<VaultSlot> {
        unimplemented!()
    }
}
impl SyncApi for Gui {
    fn sync(&self) -> &photon_api::Observable<SyncVm> {
        unimplemented!()
    }
    fn poll_sync(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        unimplemented!()
    }
    fn restart_sync(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        unimplemented!()
    }
}
impl PhotonCore for Gui {}

fn main() {}

impl SettingsApi for Gui {
    fn settings(&self) -> &photon_api::Observable<photon_api::settings::SettingsVm> {
        unimplemented!()
    }

    fn edit_setting(
        &self,
        _: &str,
        _: &str,
        _: photon_api::settings::Edit,
    ) -> Result<(), photon_api::settings::SettingsEditError> {
        unimplemented!()
    }

    fn call_prefs(&self) -> &photon_api::Observable<photon_api::calls::CallPrefs> {
        unimplemented!()
    }
}

impl SessionApi for Gui {
    fn session(&self) -> &photon_api::Observable<SessionVm> {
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
    fn sign_out_card(&self) -> &photon_api::Observable<Option<photon_api::session::SignOutVm>> {
        unimplemented!()
    }
    fn ask_sign_out(&self) {}
    fn keep_session(&self) {}
    fn confirm_sign_out(&self, _: std::time::Duration) -> photon_api::session::SignOutStep {
        photon_api::session::SignOutStep::Idle
    }
    fn poll_sign_out(&self, _: std::time::Duration) -> photon_api::session::SignOutStep {
        photon_api::session::SignOutStep::Idle
    }
}

impl EncryptionApi for Gui {
    fn encryption(&self) -> &photon_api::Observable<photon_api::encryption::EncryptionVm> {
        unimplemented!()
    }
    fn refresh_encryption(&self, _: &Session<SignedIn>) -> BoxFuture<()> {
        unimplemented!()
    }
    fn poll_encryption(&self, _: &Session<SignedIn>) {}
    fn start_verification(
        &self,
        _: &Session<SignedIn>,
        _: photon_api::encryption::VerifyWith,
    ) -> BoxFuture<()> {
        unimplemented!()
    }
    fn verification_step(
        &self,
        _: &Session<SignedIn>,
        _: photon_api::encryption::VerificationCommand,
    ) -> BoxFuture<()> {
        unimplemented!()
    }
    fn setup_recovery(
        &self,
        _: &Session<SignedIn>,
        _: Option<photon_api::encryption::RecoveryKey>,
    ) -> BoxFuture<
        Result<photon_api::encryption::RecoveryKey, photon_api::encryption::EncryptionFailure>,
    > {
        unimplemented!()
    }
    fn restore_recovery(
        &self,
        _: &Session<SignedIn>,
        _: photon_api::encryption::RecoveryKey,
    ) -> BoxFuture<Result<(), photon_api::encryption::EncryptionFailure>> {
        unimplemented!()
    }
    fn forget_encryption(&self) {}
}

impl RoomsApi for Gui {
    fn room_list(&self) -> &photon_api::ObservableList<RoomRow> {
        unimplemented!()
    }
    fn rooms(&self) -> &photon_api::Observable<RoomsVm> {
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

impl TimelineApi for Gui {
    fn timeline(&self) -> &photon_api::Observable<photon_api::timeline::TimelineVm> {
        unimplemented!()
    }
    fn show_room(&self, _: Option<&str>) {}
    fn pump(&self) {}
    fn parse_event_id(&self, _: &str) -> Option<photon_api::EventId> {
        None
    }
    fn parse_user_id(&self, _: &str) -> Option<photon_api::UserId> {
        None
    }
    fn send(
        &self,
        _: &Session<SignedIn>,
        _: photon_api::timeline::OutgoingMessage,
    ) -> BoxFuture<Result<(), photon_api::timeline::TimelineError>> {
        unimplemented!()
    }
    fn load_older(&self) -> Option<BoxFuture<()>> {
        None
    }
    fn send_file(
        &self,
        _: &Session<SignedIn>,
        _: photon_api::timeline::FileToSend,
    ) -> BoxFuture<Result<(), photon_api::timeline::SendFileFailed>> {
        unimplemented!()
    }
    fn react(
        &self,
        _: &Session<SignedIn>,
        _: &photon_api::EventId,
        _: &str,
    ) -> BoxFuture<Result<(), photon_api::timeline::TimelineError>> {
        unimplemented!()
    }
    fn redact(
        &self,
        _: &Session<SignedIn>,
        _: &photon_api::EventId,
        _: &photon_api::capabilities::CanRedact,
    ) -> BoxFuture<Result<(), photon_api::timeline::TimelineError>> {
        unimplemented!()
    }
    fn edit(
        &self,
        _: &Session<SignedIn>,
        _: &photon_api::EventId,
        _: String,
        _: &photon_api::capabilities::CanEdit,
    ) -> BoxFuture<Result<(), photon_api::timeline::EditFailed>> {
        unimplemented!()
    }
    fn thread(&self) -> &photon_api::Observable<photon_api::timeline::ThreadVm> {
        unimplemented!()
    }
    fn open_thread(
        &self,
        _: &Session<SignedIn>,
        _: &photon_api::EventId,
    ) -> BoxFuture<Result<(), photon_api::timeline::ThreadFailed>> {
        unimplemented!()
    }
    fn close_thread(&self) {}
    fn mark_read(&self, _: photon_api::Millis) -> photon_api::timeline::MarkRead {
        photon_api::timeline::MarkRead::Nothing
    }
    fn notice_typing(
        &self,
        _: &photon_api::DraftId,
        _: photon_api::Millis,
    ) -> Option<BoxFuture<()>> {
        unimplemented!()
    }
    fn focus_changed(&self, _: bool) {}
}

impl DraftsApi for Gui {
    fn draft(&self, _: &photon_api::DraftId) -> photon_api::drafts::DraftVm {
        unimplemented!()
    }

    fn edit_draft(
        &self,
        _: &photon_api::DraftId,
        _: photon_api::drafts::DraftEdit,
    ) -> Result<photon_api::drafts::DraftVm, photon_api::drafts::DraftError> {
        unimplemented!()
    }

    fn clear_draft(&self, _: &photon_api::DraftId) {}

    fn composer_draft_id(&self, _: &str, _: Option<&str>) -> photon_api::DraftId {
        unimplemented!()
    }

    fn mentions(&self) -> &photon_api::Observable<photon_api::drafts::MentionsVm> {
        unimplemented!()
    }

    fn mention_caret(
        &self,
        _: &Session<SignedIn>,
        _: &photon_api::DraftId,
        _: usize,
    ) -> Option<BoxFuture<()>> {
        unimplemented!()
    }

    fn pick_mention(
        &self,
        _: &photon_api::DraftId,
        _: &photon_api::drafts::MentionTarget,
    ) -> Option<photon_api::drafts::MentionPick> {
        unimplemented!()
    }

    fn outgoing_mentions(&self, _: &photon_api::DraftId) -> Vec<photon_api::drafts::MentionSpan> {
        unimplemented!()
    }
    fn outgoing(&self, _: &photon_api::DraftId) -> Option<photon_api::drafts::OutgoingDraft> {
        unimplemented!()
    }

    fn attach(
        &self,
        _: &photon_api::DraftId,
        _: photon_api::drafts::DraftAttachment,
    ) -> photon_api::drafts::DraftVm {
        unimplemented!()
    }

    fn discard_attachment(&self, _: &photon_api::DraftId) -> photon_api::drafts::DraftVm {
        unimplemented!()
    }
    fn reply_to(&self, _: &photon_api::DraftId, _: &photon_api::EventId) -> Option<photon_api::drafts::ReplyVm> {
        unimplemented!()
    }
    fn reply(&self, _: &photon_api::DraftId) -> Option<photon_api::drafts::ReplyVm> {
        unimplemented!()
    }
    fn cancel_reply(&self, _: &photon_api::DraftId) {
        unimplemented!()
    }
    fn reply_sent(&self, _: &photon_api::DraftId, _: &photon_api::EventId) {
        unimplemented!()
    }
}

impl photon_api::links::LinksApi for Gui {
    fn classify_link(&self, _: &str) -> Option<photon_api::links::LinkGo> {
        unimplemented!()
    }
    fn copy_permalink(
        &self,
        _: &photon_api::RoomId,
        _: &photon_api::EventId,
    ) -> photon_api::session::BoxFuture<
        Result<std::sync::Arc<str>, photon_api::links::PermalinkFailed>,
    > {
        unimplemented!()
    }
}
impl photon_api::emoji::EmojiApi for Gui {
    fn emoji(&self, _: &str) -> photon_api::emoji::EmojiVm {
        unimplemented!()
    }
    fn emoji_used(&self, _: &str) {}
}

impl CallApi for Gui {
    fn call(&self) -> &photon_api::Observable<photon_api::calls::CallVm> {
        unimplemented!()
    }
    fn idle_call(&self) -> photon_api::calls::Call<photon_api::calls::Idle> {
        unimplemented!()
    }
    fn join(
        &self,
        _: &Session<SignedIn>,
        _: photon_api::calls::Call<photon_api::calls::Idle>,
        _: photon_api::RoomId,
    ) -> BoxFuture<
        Result<photon_api::calls::Call<photon_api::calls::Joined>, photon_api::calls::JoinFailed>,
    > {
        unimplemented!()
    }
    fn leave(
        &self,
        _: photon_api::calls::Call<photon_api::calls::Joined>,
    ) -> BoxFuture<photon_api::calls::Call<photon_api::calls::Idle>> {
        unimplemented!()
    }
    fn set_microphone_muted(
        &self,
        _: &photon_api::calls::Call<photon_api::calls::Joined>,
        _: bool,
    ) {
    }
    fn set_camera_on(&self, _: &photon_api::calls::Call<photon_api::calls::Joined>, _: bool) {}
    fn list_devices(&self, _: &photon_api::calls::Call<photon_api::calls::Joined>) {}
    fn choose_device(
        &self,
        _: &photon_api::calls::Call<photon_api::calls::Joined>,
        _: photon_api::calls::DeviceKind,
        _: Option<std::sync::Arc<str>>,
    ) {
    }
    fn set_participant_volume(
        &self,
        _: &photon_api::calls::Call<photon_api::calls::Joined>,
        _: &photon_api::UserId,
        _: photon_api::Volume,
    ) {
    }
    fn watch(&self) -> &photon_api::Observable<photon_api::calls::WatchVm> {
        unimplemented!()
    }
    fn watch_activity(
        &self,
        _: bool,
        _: bool,
        _: photon_api::Millis,
    ) -> Option<photon_api::Millis> {
        unimplemented!()
    }
}

impl photon_api::strings::StringsApi for Gui {
    fn text(_: photon_api::strings::MessageId) -> &'static str {
        ""
    }
}

impl MediaApi for Gui {
    fn picture(&self, _: &MediaKey, _: PictureSize) -> PictureRequest {
        unimplemented!()
    }
    fn saving_line(&self, _: &str) -> String {
        unimplemented!()
    }
    fn save_file(
        &self,
        _: &MediaKey,
        _: &str,
    ) -> Result<BoxFuture<Result<SavedFile, MediaFailed>>, MediaFailed> {
        unimplemented!()
    }
    fn open_saved(&self, _: &SavedFile) -> Result<(), MediaFailed> {
        unimplemented!()
    }
}
