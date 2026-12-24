//! Signing in with a QR code that a phone scans, against the SDK's mock homeserver: the phone
//! is a second client that has the account.

#![allow(clippy::expect_used, clippy::panic)]
#![cfg(not(target_arch = "wasm32"))]

mod qr_homeserver;

use std::path::Path;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures_util::StreamExt;
use matrix_sdk::Client;
use matrix_sdk::authentication::oauth::qrcode::{GrantLoginProgress, QrCodeData, QrProgress};
use photon_client::{
    PhoneSignInError, PhoneSignInRequest, PhoneStep, SignedIn, sign_in_with_phone,
};
use photon_platform::fake::FakeSecretStore;
use qr_homeserver::{alice, homeserver};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const TIMEOUT: Duration = Duration::from_mins(1);

struct SignIn {
    steps: UnboundedReceiver<PhoneStep>,
    digits: UnboundedSender<u8>,
    ends: JoinHandle<Result<SignedIn, PhoneSignInError>>,
    _dir: tempfile::TempDir,
    store: std::path::PathBuf,
}

fn sign_in(homeserver: String) -> SignIn {
    let dir = tempfile::tempdir().expect("a folder");
    let store = dir.path().join("store");
    let (steps_in, steps) = unbounded();
    let (digits, digits_out) = unbounded();
    let place = store.clone();
    let ends = tokio::spawn(async move {
        let request = PhoneSignInRequest {
            homeserver: &homeserver,
            client_name: "Test client",
            client_uri: "https://example.org/client",
        };
        let secrets = Arc::new(FakeSecretStore::default());
        sign_in_with_phone(&request, steps_in, digits_out, &*secrets, &place).await
    });
    SignIn {
        steps,
        digits,
        ends,
        _dir: dir,
        store,
    }
}

impl SignIn {
    async fn next(&mut self) -> PhoneStep {
        tokio::time::timeout(TIMEOUT, self.steps.next())
            .await
            .expect("a step in time")
            .expect("a step")
    }

    async fn code(&mut self) -> Vec<u8> {
        match self.next().await {
            PhoneStep::Code(code) => code,
            other => panic!("no code first: {other:?}"),
        }
    }

    async fn end(
        ends: JoinHandle<Result<SignedIn, PhoneSignInError>>,
    ) -> Result<SignedIn, PhoneSignInError> {
        tokio::time::timeout(TIMEOUT, ends)
            .await
            .expect("an end in time")
            .expect("no panic")
    }
}

struct Phone {
    digits: oneshot::Receiver<u8>,
    lets_in: JoinHandle<bool>,
}

/// The phone, signed in as `client`, scans `code` and allows the new device.
fn phone(client: Client, code: &[u8]) -> Phone {
    let code = QrCodeData::from_bytes(code).expect("the code reads");
    let (digits_in, digits) = oneshot::channel();
    let lets_in = tokio::spawn(async move {
        let oauth = client.oauth();
        let grant = oauth.grant_login_with_qr_code().scan(&code);
        let mut progress = Box::pin(grant.subscribe_to_progress());
        let user = tokio::spawn(async move {
            let mut digits_in = Some(digits_in);
            while let Some(state) = progress.next().await {
                match state {
                    GrantLoginProgress::EstablishingSecureChannel(QrProgress { check_code }) => {
                        if let Some(digits_in) = digits_in.take() {
                            let _ = digits_in.send(check_code);
                        }
                    }
                    GrantLoginProgress::WaitingForAuth {
                        continuation_sender,
                        ..
                    } => {
                        let _ = continuation_sender.confirm().await;
                    }
                    _ => {}
                }
            }
        });
        let let_in = grant.await.is_ok();
        user.abort();
        let_in
    });
    Phone { digits, lets_in }
}

fn is_gone(store: &Path) -> bool {
    !store.exists()
}

#[tokio::test]
async fn a_phone_signs_a_new_device_in_and_it_starts_out_verified() {
    let (server, _) = homeserver().await;
    let mut signing = sign_in(server.uri());
    let code = signing.code().await;
    let phone = phone(alice(&server, true).await, &code);
    assert_eq!(signing.next().await, PhoneStep::Scanned);
    let digits = phone.digits.await.expect("the phone shows digits");
    signing.digits.unbounded_send(digits).expect("it listens");
    assert!(matches!(signing.next().await, PhoneStep::Allow(_)));
    assert_eq!(signing.next().await, PhoneStep::TakingKeys);
    let signed_in = SignIn::end(signing.ends).await.expect("signed in");
    assert!(phone.lets_in.await.expect("no panic"), "not let in");
    let meta = &signed_in.session.meta;
    assert_eq!(meta.homeserver.trim_end_matches('/'), server.uri());
    assert!(meta.oauth_client_id.is_some(), "it cannot be restored");
    let keys = signed_in.client.encryption().cross_signing_status().await;
    assert!(
        keys.expect("it has keys").is_complete(),
        "the phone did not send the account's keys"
    );
}

#[tokio::test]
async fn wrong_digits_sign_nobody_in_and_leave_nothing_behind() {
    let (server, _) = homeserver().await;
    let mut signing = sign_in(server.uri());
    let code = signing.code().await;
    let phone = phone(alice(&server, true).await, &code);
    assert_eq!(signing.next().await, PhoneStep::Scanned);
    let digits = phone.digits.await.expect("the phone shows digits");
    let wrong = u8::from(digits == 0);
    signing.digits.unbounded_send(wrong).expect("it listens");
    let ended = SignIn::end(signing.ends).await;
    assert!(
        matches!(ended, Err(PhoneSignInError::WrongDigits)),
        "{ended:?}"
    );
    assert!(is_gone(&signing.store));
    phone.lets_in.abort();
}

#[tokio::test]
async fn giving_up_ends_it_and_leaves_nothing_behind() {
    let (server, _) = homeserver().await;
    let mut signing = sign_in(server.uri());
    let _ = signing.code().await;
    drop(signing.digits);
    let ended = SignIn::end(signing.ends).await;
    assert!(
        matches!(ended, Err(PhoneSignInError::Cancelled)),
        "{ended:?}"
    );
    assert!(is_gone(&signing.store));
}

#[tokio::test]
async fn a_code_nobody_scanned_expires() {
    let (server, mailbox) = homeserver().await;
    let mut signing = sign_in(server.uri());
    let _ = signing.code().await;
    mailbox.lock().unwrap_or_else(PoisonError::into_inner).gone = true;
    let ended = SignIn::end(signing.ends).await;
    assert!(matches!(ended, Err(PhoneSignInError::Expired)), "{ended:?}");
}

#[test]
fn neither_code_is_written_to_a_log() {
    let steps = [
        PhoneStep::Code(b"secret".to_vec()),
        PhoneStep::Allow("secret".to_owned()),
    ];
    assert_eq!(format!("{steps:?}"), "[Code(..), Allow(..)]");
}
