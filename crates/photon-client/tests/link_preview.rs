#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! Asking the homeserver what a link leads to.

mod homeserver;

use matrix_sdk::ruma::room_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::LinkPreviewError;
use photon_client::PasswordCredentials;
use photon_client::SignedIn;
use photon_client::link_preview;
use photon_client::sign_in_with_password;
use photon_platform::fake::FakeSecretStore;
use serde_json::Value;
use serde_json::json;
use wiremock::Mock;
use wiremock::ResponseTemplate;
use wiremock::matchers::method;
use wiremock::matchers::path_regex;
use wiremock::matchers::query_param;

const ROOM: &str = "!links:example.org";
const PAGE: &str = "https://example.org/film";

/// Alice signed in, in [`ROOM`], whose encryption state is `encryption` if that is known.
async fn alice(
    store: &tempfile::TempDir,
    encryption: Option<ResponseTemplate>,
) -> (SignedIn, MatrixMockServer) {
    let server = homeserver::password_homeserver("syt_links", "LINKSDEV").await;
    let session = sign_in_with_password(
        &PasswordCredentials {
            homeserver: &server.uri(),
            username: "alice",
            password: "hunter2",
        },
        "Photon",
        &FakeSecretStore::default(),
        &store.path().join("store"),
    )
    .await
    .expect("sign in");
    let room = server
        .sync_joined_room(&session.client, room_id!("!links:example.org"))
        .await;
    if let Some(encryption) = encryption {
        Mock::given(method("GET"))
            .and(path_regex("/state/m.room.encryption"))
            .respond_with(encryption)
            .mount(server.server())
            .await;
        room.request_encryption_state().await.expect("the state");
    }
    (session, server)
}

fn plain() -> ResponseTemplate {
    let missing = json!({ "errcode": "M_NOT_FOUND", "error": "not encrypted" });
    ResponseTemplate::new(404).set_body_json(missing)
}

async fn answer(server: &MatrixMockServer, data: Value, asked: u64) {
    Mock::given(method("GET"))
        .and(path_regex("/preview_url$"))
        .and(query_param("url", PAGE))
        .respond_with(ResponseTemplate::new(200).set_body_json(data))
        .expect(asked)
        .mount(server.server())
        .await;
}

#[tokio::test]
async fn a_link_in_an_unencrypted_room_is_looked_up() {
    let store = tempfile::tempdir().unwrap();
    let (alice, server) = alice(&store, Some(plain())).await;
    let data = json!({
        "og:title": "A film",
        "og:site_name": "Example",
        "og:description": "Two people and a boat",
        "og:image": "mxc://example.org/poster",
        "matrix:image:size": 1000,
    });
    answer(&server, data, 1).await;
    let page = link_preview(&alice, ROOM, PAGE, false)
        .await
        .expect("looked up")
        .expect("the page has a title");
    assert_eq!(page.title, "A film");
    assert_eq!(page.site.as_deref(), Some("Example"));
    assert_eq!(page.description.as_deref(), Some("Two people and a boat"));
    assert_eq!(page.picture.as_deref(), Some("mxc://example.org/poster"));
}

#[tokio::test]
async fn a_link_in_an_encrypted_room_stays_from_the_homeserver_until_allowed() {
    let store = tempfile::tempdir().unwrap();
    let encrypted = json!({ "algorithm": "m.megolm.v1.aes-sha2" });
    let encrypted = ResponseTemplate::new(200).set_body_json(encrypted);
    let (alice, server) = alice(&store, Some(encrypted)).await;
    answer(&server, json!({ "og:title": "A film" }), 1).await;
    let refused = link_preview(&alice, ROOM, PAGE, false).await;
    assert!(matches!(refused, Err(LinkPreviewError::Private { .. })));
    let allowed = link_preview(&alice, ROOM, PAGE, true).await;
    assert!(allowed.expect("looked up").is_some());
}

#[tokio::test]
async fn a_room_whose_encryption_is_not_known_counts_as_encrypted() {
    let store = tempfile::tempdir().unwrap();
    let (alice, server) = alice(&store, None).await;
    answer(&server, json!({ "og:title": "A film" }), 0).await;
    let refused = link_preview(&alice, ROOM, PAGE, false).await;
    assert!(matches!(refused, Err(LinkPreviewError::Private { .. })));
}

#[tokio::test]
async fn a_page_the_homeserver_cannot_reach_is_asked_for_once_and_not_named() {
    let store = tempfile::tempdir().unwrap();
    let (alice, server) = alice(&store, Some(plain())).await;
    Mock::given(method("GET"))
        .and(path_regex("/preview_url$"))
        .respond_with(ResponseTemplate::new(502))
        .expect(1)
        .mount(server.server())
        .await;
    let error = link_preview(&alice, ROOM, PAGE, false)
        .await
        .expect_err("it cannot be reached");
    assert!(!format!("{error} {error:?}").contains("film"));
}
