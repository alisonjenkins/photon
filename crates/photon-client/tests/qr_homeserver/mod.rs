//! A homeserver that signs devices in with a QR code: the mailbox the two devices leave each
//! other messages in, and the requests either of them makes.

#![allow(
    clippy::expect_used,
    unreachable_pub,
    reason = "test support, compiled into each test that uses it"
)]

use std::sync::{Arc, Mutex, PoisonError};

use matrix_sdk::Client;
use matrix_sdk::ruma::{device_id, user_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, Request, ResponseTemplate};

const RENDEZVOUS: &str = "/_matrix/client/unstable/org.matrix.msc4108/rendezvous";
const MAILBOX: &str = "/mailbox";

/// What the two devices leave for each other on the homeserver.
#[derive(Debug, Default)]
pub struct Mailbox {
    letter: String,
    version: u32,
    pub gone: bool,
}

pub type Shared = Arc<Mutex<Mailbox>>;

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
pub async fn homeserver() -> (MatrixMockServer, Shared) {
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

pub async fn alice(server: &MatrixMockServer, has_keys: bool) -> Client {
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
