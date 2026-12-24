//! Linking another device with a QR code, against the SDK's mock homeserver: the other device
//! is a second client that scans the code, as a phone would.

#![allow(clippy::expect_used, clippy::panic)]
#![cfg(not(target_arch = "wasm32"))]

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures_util::StreamExt;
use matrix_sdk::Client;
use matrix_sdk::authentication::oauth::qrcode::{LoginProgress, QrCodeData, QrProgress};
use matrix_sdk::ruma::{device_id, user_id};
use matrix_sdk::test_utils::client::oauth::mock_client_metadata;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::{CorrelationId, LinkCommand, LinkDeviceError, LinkStep, link_device};
use tokio::task::JoinHandle;
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, Request, ResponseTemplate};

const RENDEZVOUS: &str = "/_matrix/client/unstable/org.matrix.msc4108/rendezvous";
const MAILBOX: &str = "/mailbox";
const TIMEOUT: Duration = Duration::from_mins(1);

/// What the two devices leave for each other on the homeserver.
#[derive(Debug, Default)]
struct Mailbox {
    letter: String,
    version: u32,
    gone: bool,
}

type Shared = Arc<Mutex<Mailbox>>;

fn stamped(status: u16, version: u32) -> ResponseTemplate {
    ResponseTemplate::new(status)
        .append_header("ETag", version.to_string())
        .append_header("Expires", "Wed, 07 Sep 2022 14:28:51 GMT")
        .append_header("Last-Modified", "Wed, 07 Sep 2022 14:27:51 GMT")
}

fn gone() -> ResponseTemplate {
    ResponseTemplate::new(404).set_body_json(serde_json::json!({
        "errcode": "M_NOT_FOUND",
        "error": "no such session",
    }))
}

async fn mailbox(server: &MatrixMockServer) -> Shared {
    let shared = Shared::default();
    let address = format!("{}{MAILBOX}", server.uri());
    Mock::given(method("POST"))
        .and(path(RENDEZVOUS))
        .respond_with(
            stamped(200, 0)
                .append_header("X-Max-Bytes", "10240")
                .set_body_json(serde_json::json!({ "url": address })),
        )
        .mount(server.server())
        .await;
    let put = Arc::clone(&shared);
    Mock::given(method("PUT"))
        .and(path(MAILBOX))
        .respond_with(move |request: &Request| {
            let mut mailbox = put.lock().unwrap_or_else(PoisonError::into_inner);
            if mailbox.gone {
                return gone();
            }
            mailbox.letter = String::from_utf8_lossy(&request.body).into_owned();
            mailbox.version = mailbox.version.saturating_add(1);
            stamped(200, mailbox.version)
        })
        .mount(server.server())
        .await;
    let get = Arc::clone(&shared);
    Mock::given(method("GET"))
        .and(path(MAILBOX))
        .respond_with(move |request: &Request| {
            let mailbox = get.lock().unwrap_or_else(PoisonError::into_inner);
            if mailbox.gone {
                return gone();
            }
            let seen = request
                .headers
                .get("if-none-match")
                .and_then(|seen| seen.to_str().ok());
            if seen == Some(mailbox.version.to_string().as_str()) {
                stamped(304, mailbox.version)
            } else {
                stamped(200, mailbox.version).set_body_string(mailbox.letter.clone())
            }
        })
        .mount(server.server())
        .await;
    shared
}

/// A homeserver that signs devices in with a QR code, and a new device's own requests.
async fn homeserver() -> (MatrixMockServer, Shared) {
    let server = MatrixMockServer::new().await;
    server
        .mock_versions()
        .with_feature("org.matrix.msc4108", true)
        .ok()
        .mount()
        .await;
    let oauth = server.oauth();
    oauth.mock_server_metadata().ok().mount().await;
    oauth.mock_registration().ok().mount().await;
    oauth
        .mock_device_authorization()
        .ok_with_interval(1)
        .mount()
        .await;
    oauth.mock_token().ok().mount().await;
    server.mock_who_am_i().ok().mount().await;
    server.mock_upload_keys().ok().mount().await;
    server.mock_query_keys().ok().mount().await;
    server.mock_upload_cross_signing_keys().ok().mount().await;
    server
        .mock_upload_cross_signing_signatures()
        .ok()
        .mount()
        .await;
    // The new device is unknown until it signs in.
    let devices = r"^/_matrix/client/v3/devices/";
    Mock::given(method("GET"))
        .and(path_regex(devices))
        .respond_with(gone())
        .up_to_n_times(1)
        .with_priority(1)
        .mount(server.server())
        .await;
    Mock::given(method("GET"))
        .and(path_regex(devices))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "device_id": "NEW",
        })))
        .mount(server.server())
        .await;
    let mailbox = mailbox(&server).await;
    (server, mailbox)
}

async fn alice(server: &MatrixMockServer, has_keys: bool) -> Client {
    let client = server
        .client_builder_for_crypto_end_to_end(
            user_id!("@example:localhost"),
            device_id!("ALICE_DEVICE"),
        )
        .no_server_versions()
        .logged_in_with_oauth()
        .build()
        .await;
    if has_keys {
        client
            .encryption()
            .bootstrap_cross_signing(None)
            .await
            .expect("Alice gets her keys");
    }
    client
}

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
