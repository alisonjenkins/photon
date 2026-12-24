//! Linking another device with a QR code, against the SDK's mock homeserver: the other device
//! is a second client that scans the code, as a phone would.

#![allow(clippy::expect_used, clippy::panic)]
#![cfg(not(target_arch = "wasm32"))]

mod qr_homeserver;

use std::sync::PoisonError;
use std::time::Duration;

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures_util::StreamExt;
use matrix_sdk::Client;
use matrix_sdk::authentication::oauth::qrcode::{LoginProgress, QrCodeData, QrProgress};
use matrix_sdk::test_utils::client::oauth::mock_client_metadata;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::{CorrelationId, LinkCommand, LinkDeviceError, LinkStep, link_device};
use qr_homeserver::{alice, homeserver};
use tokio::task::JoinHandle;

const TIMEOUT: Duration = Duration::from_mins(1);

struct Link {
    steps: UnboundedReceiver<LinkStep>,
    commands: UnboundedSender<LinkCommand>,
    ends: JoinHandle<Result<(), LinkDeviceError>>,
}

fn link(client: Client) -> Link {
    let (steps_in, steps) = unbounded();
    let (commands, commands_out) = unbounded();
    let ends = tokio::spawn(async move {
        link_device(&client, &CorrelationId::new(), steps_in, commands_out).await
    });
    Link {
        steps,
        commands,
        ends,
    }
}

impl Link {
    async fn next(&mut self) -> LinkStep {
        tokio::time::timeout(TIMEOUT, self.steps.next())
            .await
            .expect("a step in time")
            .expect("a step")
    }

    fn say(&self, command: LinkCommand) {
        self.commands
            .unbounded_send(command)
            .expect("the linking listens");
    }

    async fn end(self) -> Result<(), LinkDeviceError> {
        let Self {
            steps: _steps,
            commands: _commands,
            ends,
        } = self;
        tokio::time::timeout(TIMEOUT, ends)
            .await
            .expect("an end in time")
            .expect("no panic")
    }
}

struct Phone {
    client: Client,
    digits: tokio::sync::oneshot::Receiver<u8>,
    signs_in: JoinHandle<bool>,
}

/// A new device that scans `code`.
async fn phone(server: &MatrixMockServer, code: &[u8]) -> Phone {
    let code = QrCodeData::from_bytes(code).expect("the code reads");
    let client = Client::builder()
        .homeserver_url(server.uri())
        .build()
        .await
        .expect("a client");
    let (digits_in, digits) = tokio::sync::oneshot::channel();
    let bob = client.clone();
    let signs_in = tokio::spawn(async move {
        let oauth = bob.oauth();
        let registration = mock_client_metadata().into();
        let login = oauth.login_with_qr_code(Some(&registration)).scan(&code);
        let mut progress = Box::pin(login.subscribe_to_progress());
        let shows = tokio::spawn(async move {
            let mut digits_in = Some(digits_in);
            while let Some(state) = progress.next().await {
                if let LoginProgress::EstablishingSecureChannel(QrProgress { check_code }) = state
                    && let Some(digits_in) = digits_in.take()
                {
                    let _ = digits_in.send(check_code);
                }
            }
        });
        let signed_in = login.await.is_ok();
        shows.abort();
        signed_in
    });
    Phone {
        client,
        digits,
        signs_in,
    }
}

async fn code(link: &mut Link) -> Vec<u8> {
    match link.next().await {
        LinkStep::Code(code) => code,
        other => panic!("no code first: {other:?}"),
    }
}

#[tokio::test]
async fn a_phone_that_scans_the_code_is_signed_in_and_verified() {
    let (server, _) = homeserver().await;
    let mut link = link(alice(&server, true).await);
    let code = code(&mut link).await;
    let phone = phone(&server, &code).await;
    assert_eq!(link.next().await, LinkStep::Scanned);
    let digits = phone.digits.await.expect("the phone shows digits");
    link.say(LinkCommand::Digits(digits));
    match link.next().await {
        LinkStep::Allow(page) => {
            assert!(page.starts_with(&server.uri()), "another page: {page}");
        }
        other => panic!("no page to allow it on: {other:?}"),
    }
    link.say(LinkCommand::PageOpened);
    assert_eq!(link.next().await, LinkStep::SendingKeys);
    link.end().await.expect("the phone is linked");
    assert!(phone.signs_in.await.expect("no panic"), "not signed in");
    let keys = phone.client.encryption().cross_signing_status().await;
    assert!(
        keys.expect("the phone has keys").is_complete(),
        "the phone did not get the account's keys"
    );
}

#[tokio::test]
async fn wrong_digits_link_nothing() {
    let (server, _) = homeserver().await;
    let mut link = link(alice(&server, true).await);
    let code = code(&mut link).await;
    let phone = phone(&server, &code).await;
    assert_eq!(link.next().await, LinkStep::Scanned);
    let digits = phone.digits.await.expect("the phone shows digits");
    link.say(LinkCommand::Digits(u8::from(digits == 0)));
    let ended = link.end().await;
    assert!(
        matches!(ended, Err(LinkDeviceError::WrongDigits)),
        "{ended:?}"
    );
    phone.signs_in.abort();
}

#[tokio::test]
async fn giving_up_before_the_page_opens_tells_the_phone() {
    let (server, _) = homeserver().await;
    let mut link = link(alice(&server, true).await);
    let code = code(&mut link).await;
    let phone = phone(&server, &code).await;
    assert_eq!(link.next().await, LinkStep::Scanned);
    let digits = phone.digits.await.expect("the phone shows digits");
    link.say(LinkCommand::Digits(digits));
    assert!(matches!(link.next().await, LinkStep::Allow(_)));
    link.commands.close_channel();
    let ended = link.end().await;
    assert!(
        matches!(ended, Err(LinkDeviceError::Cancelled)),
        "{ended:?}"
    );
    phone.signs_in.abort();
}

#[tokio::test]
async fn a_code_nobody_scanned_expires() {
    let (server, mailbox) = homeserver().await;
    let mut link = link(alice(&server, true).await);
    let _ = code(&mut link).await;
    mailbox.lock().unwrap_or_else(PoisonError::into_inner).gone = true;
    let ended = link.end().await;
    assert!(matches!(ended, Err(LinkDeviceError::Expired)), "{ended:?}");
}

#[tokio::test]
async fn a_session_without_the_keys_cannot_link() {
    let (server, _) = homeserver().await;
    let ended = link(alice(&server, false).await).end().await;
    assert!(matches!(ended, Err(LinkDeviceError::NoKeys)), "{ended:?}");
}

#[tokio::test]
async fn a_homeserver_without_it_says_so() {
    let server = MatrixMockServer::new().await;
    server.mock_versions().ok().mount().await;
    server.oauth().mock_server_metadata().ok().mount().await;
    let ended = link(alice(&server, false).await).end().await;
    assert!(
        matches!(ended, Err(LinkDeviceError::NotOffered)),
        "{ended:?}"
    );
}

#[test]
fn neither_the_code_nor_the_page_is_written_to_a_log() {
    let steps = [
        LinkStep::Code(b"secret".to_vec()),
        LinkStep::Allow("https://example.org/secret".to_owned()),
    ];
    let written = format!("{steps:?}");
    assert_eq!(written, "[Code(..), Allow(..)]");
}
