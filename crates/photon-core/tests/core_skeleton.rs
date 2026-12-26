//! The core skeleton: `Core` is a `PhotonCore`, `FakeCore` is the same core over the fake
//! port, and publishing state requests a UI wake.

use photon_client::{EncryptionStatus, ListDiff, RecoveryKey, RoomSummary};
use photon_platform::BoxFuture;
use photon_api::{Observable, PhotonCore};
use photon_core::Core;
use photon_core::client_port::{
    AccountInfo, CallsPort, ClientPortError, EncryptionPort, MessagesPort, OpenedRoom,
    PasswordSignIn, ReceiptsPort, RoomsPort, SessionPort, SsoSignIn, TimelineUpdate, TypingPort, ProfilesPort,
    VerificationCommand, VerificationUpdate,
};
use photon_core::timeline::TimelinePort;

const fn is_photon_core<C: PhotonCore>() {}

#[derive(Clone)]
struct AnyPort;

impl CallsPort for AnyPort {}

impl SessionPort for AnyPort {
    fn sign_in_password(
        &self,
        _: PasswordSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        Box::pin(async { Err(ClientPortError::NoSavedSession) })
    }

    fn sign_in_sso(
        &self,
        _: SsoSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        Box::pin(async { Err(ClientPortError::SsoUnavailable) })
    }

    fn restore_session(&self) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        Box::pin(async { Err(ClientPortError::NoSavedSession) })
    }
}

impl photon_core::client_port::IdentityResetPort for AnyPort {}

impl EncryptionPort for AnyPort {
    fn encryption_status(&self) -> BoxFuture<'static, Result<EncryptionStatus, ClientPortError>> {
        Box::pin(async { Err(ClientPortError::NotSignedIn) })
    }

    fn start_verification(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        Box::pin(async { Err(ClientPortError::NotSignedIn) })
    }

    fn verification_command(
        &self,
        _: VerificationCommand,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        Box::pin(async { Err(ClientPortError::NoVerification) })
    }

    fn poll_verification(&self) -> Option<VerificationUpdate> {
        None
    }

    fn setup_recovery(
        &self,
        _: Option<RecoveryKey>,
    ) -> BoxFuture<'static, Result<RecoveryKey, ClientPortError>> {
        Box::pin(async { Err(ClientPortError::NotSignedIn) })
    }

    fn restore_recovery(&self, _: RecoveryKey) -> BoxFuture<'static, Result<(), ClientPortError>> {
        Box::pin(async { Err(ClientPortError::NotSignedIn) })
    }
}

impl RoomsPort for AnyPort {
    fn start_room_list(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        Box::pin(async { Ok(()) })
    }

    fn poll_room_list(&self) -> Option<Vec<ListDiff<RoomSummary>>> {
        None
    }

    fn open_room(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<OpenedRoom, ClientPortError>> {
        Box::pin(async move { Ok(OpenedRoom { room_id }) })
    }
}

impl MessagesPort for AnyPort {
    fn poll_timeline(&self) -> Option<TimelineUpdate> {
        None
    }

    fn send_text(&self, _: String, _: String) -> BoxFuture<'static, Result<(), ClientPortError>> {
        Box::pin(async { Ok(()) })
    }
}

impl photon_core::client_port::ThreadsPort for AnyPort {}
impl photon_core::client_port::DevicesPort for AnyPort {}
impl photon_core::client_port::SavedPort for AnyPort {}
impl photon_core::client_port::DraftsPort for AnyPort {}
impl photon_core::client_port::ServerPagePort for AnyPort {}
impl photon_core::client_port::ImagePacksPort for AnyPort {}
impl photon_core::client_port::DirectFilesPort for AnyPort {}
impl photon_core::client_port::RemindersPort for AnyPort {}
impl photon_core::client_port::ScheduledPort for AnyPort {}
impl photon_core::client_port::SearchPort for AnyPort {}
impl TypingPort for AnyPort {}
impl ProfilesPort for AnyPort {}
impl ReceiptsPort for AnyPort {}

impl TimelinePort for AnyPort {
    fn paginate_older(&self, _: String) -> BoxFuture<'static, Result<bool, ClientPortError>> {
        Box::pin(async { Ok(true) })
    }
}

#[test]
fn core_over_any_port_is_a_photon_core() {
    is_photon_core::<Core<AnyPort>>();
}

#[test]
fn core_over_the_real_client_is_a_photon_core() {
    is_photon_core::<Core<photon_core::client_port::RealPort>>();
}

#[cfg(feature = "fake")]
#[test]
fn fake_core_is_a_photon_core_over_the_fake_port() {
    use photon_client::fake::FakeClient;
    use photon_core::{FakeCore, FakePort};

    is_photon_core::<FakeCore>();
    let (core, _entry): (Core<FakePort>, _) = FakeCore::new(FakePort::new(FakeClient::new()));
    // The port the core holds is the one handed in, and a clone shares its state.
    let _shared: FakePort = core.port().clone();
}

#[test]
fn the_core_wake_reaches_the_ui_wake_hook() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    let seen = Arc::new(AtomicU64::new(0));
    let hook = Arc::clone(&seen);
    photon_platform::ui_wake::install(move || {
        hook.fetch_add(1, Ordering::SeqCst);
    });

    let state = Observable::new(0_u8, photon_core::request_ui_wake);
    state.publish(1);

    photon_platform::ui_wake::uninstall();
    assert_eq!(seen.load(Ordering::SeqCst), 1);
}
