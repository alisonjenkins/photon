#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::panic)]
#![cfg(not(target_arch = "wasm32"))]
//! Finding a homeserver, and reading how one signs in there.

use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::{FindServerError, find_server};
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

/// A homeserver that lists `flows` as its sign-in types.
async fn homeserver(flows: Value) -> MatrixMockServer {
    let server = MatrixMockServer::new().await;
    server.mock_versions().ok().mount().await;
    let answer = ResponseTemplate::new(200).set_body_json(json!({ "flows": flows }));
    Mock::given(method("GET"))
        .and(path("/_matrix/client/v3/login"))
        .respond_with(answer)
        .mount(server.server())
        .await;
    server
}

#[tokio::test]
async fn a_password_homeserver_offers_only_the_password() {
    let server = homeserver(json!([{ "type": "m.login.password" }])).await;
    let found = find_server(&server.uri()).await.expect("found");
    assert!(found.password);
    assert!(!found.sso);
    assert!(!found.sign_up);
    assert_eq!(found.homeserver.trim_end_matches('/'), server.uri());
}

#[tokio::test]
async fn a_homeserver_with_its_own_page_offers_it_and_new_accounts_there() {
    let server = homeserver(json!([{ "type": "m.login.sso" }])).await;
    server.oauth().mock_server_metadata().ok().mount().await;
    let found = find_server(&server.uri()).await.expect("found");
    assert!(!found.password);
    assert!(found.sso);
    assert!(found.sign_up);
    assert!(!found.phone, "it keeps no codes");
}

#[tokio::test]
async fn a_homeserver_with_the_older_page_offers_it_but_no_new_accounts() {
    let server = homeserver(json!([{ "type": "m.login.sso" }, { "type": "m.login.token" }])).await;
    let found = find_server(&server.uri()).await.expect("found");
    assert!(!found.password);
    assert!(found.sso);
    assert!(!found.sign_up);
}

#[tokio::test]
async fn a_homeserver_that_keeps_codes_offers_the_phone() {
    let server = MatrixMockServer::new().await;
    let versions = server.mock_versions();
    versions
        .with_feature("org.matrix.msc4108", true)
        .ok()
        .mount()
        .await;
    let found = find_server(&server.uri()).await.expect("found");
    assert!(!found.phone, "it has no page that allows the device");

    server.oauth().mock_server_metadata().ok().mount().await;
    let found = find_server(&server.uri()).await.expect("found");
    assert!(found.phone);
}

#[tokio::test]
async fn the_servers_own_file_leads_to_its_homeserver() {
    let homeserver = homeserver(json!([{ "type": "m.login.password" }])).await;
    let name = MatrixMockServer::new().await;
    let answer = json!({ "m.homeserver": { "base_url": homeserver.uri() } });
    Mock::given(method("GET"))
        .and(path("/.well-known/matrix/client"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .mount(name.server())
        .await;
    let found = find_server(&name.uri()).await.expect("found");
    assert_eq!(found.homeserver.trim_end_matches('/'), homeserver.uri());
}

#[tokio::test]
async fn an_address_without_a_homeserver_is_not_found() {
    let nothing = MatrixMockServer::new().await;
    let refused = find_server(&nothing.uri()).await;
    assert!(matches!(refused, Err(FindServerError::NotFound { .. })));
}
