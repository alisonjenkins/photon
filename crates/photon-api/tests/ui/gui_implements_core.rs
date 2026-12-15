// A GUI crate must not be able to implement the core: `PhotonCore` is sealed, and the seal
// is only nameable with feature `implementor`. Every feature trait is implemented here, so
// the seal is the one thing missing.
use photon_api::PhotonCore;
use photon_api::calls::CallApi;
use photon_api::drafts::DraftsApi;
use photon_api::encryption::EncryptionApi;
use photon_api::keymap::KeymapApi;
use photon_api::rooms::RoomsApi;
use photon_api::sealed::Sealed;
use photon_api::session::{
    BoxFuture, PasswordSignIn, Session, SessionApi, SessionPoll, SessionSlot, SessionVm,
    SignInFailed, SignedIn, SignedOut, SignedOutAgain, SsoSignIn,
};
use photon_api::settings::SettingsApi;
use photon_api::share::ShareApi;
use photon_api::sounds::SoundsApi;
use photon_api::timeline::TimelineApi;

struct Gui;

impl Sealed for Gui {}
// SessionApi is implemented at the end of the file.
impl RoomsApi for Gui {}
impl TimelineApi for Gui {}
// DraftsApi and EncryptionApi are implemented at the end of the file.
impl CallApi for Gui {}
impl ShareApi for Gui {}
// SettingsApi is implemented at the end of the file.
impl SoundsApi for Gui {}
impl KeymapApi for Gui {}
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
}
