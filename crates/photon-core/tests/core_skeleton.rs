//! The core skeleton: `Core` is a `PhotonCore`, `FakeCore` is the same core over the fake
//! port, and publishing state requests a UI wake.

use elementium_client::{EncryptionStatus, RecoveryKey};
use elementium_platform::BoxFuture;
use photon_api::{Observable, PhotonCore};
use photon_core::Core;
use photon_core::client_port::{
    AccountInfo, ClientPortError, EncryptionPort, PasswordSignIn, SessionPort, SsoSignIn,
    VerificationCommand, VerificationUpdate,
};

const fn is_photon_core<C: PhotonCore>() {}

struct AnyPort;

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

#[test]
fn core_over_any_port_is_a_photon_core() {
    is_photon_core::<Core<AnyPort>>();
}

#[cfg(feature = "fake")]
#[test]
fn fake_core_is_a_photon_core_over_the_fake_port() {
    use elementium_client::fake::FakeClient;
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
    elementium_platform::ui_wake::install(move || {
        hook.fetch_add(1, Ordering::SeqCst);
    });

    let state = Observable::new(0_u8, photon_core::request_ui_wake);
    state.publish(1);

    elementium_platform::ui_wake::uninstall();
    assert_eq!(seen.load(Ordering::SeqCst), 1);
}
