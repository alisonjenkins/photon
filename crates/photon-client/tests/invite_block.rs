#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! Refusing every invite: what this account reads and sends. Which homeservers offer it is
//! checked in `src/invite_block.rs`.

mod homeserver;

use photon_client::{
    PasswordCredentials, block_invites, invites_blocked, sign_in_with_password,
};
use photon_platform::fake::FakeSecretStore;
use serde_json::{Value, json};
use wiremock::ResponseTemplate;
use wiremock::matchers::{method, path_regex};

const CHOICE: &str = r"/account_data/m\.invite_permission_config$";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_choice_is_read_and_written_as_the_spec_names_it() {
    let store = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_block", "BLOCKDEV").await;
    // Before the sign-in, which reads what the homeserver offers.
    let versions = json!({ "versions": ["v1.11", "v1.18"] });
    wiremock::Mock::given(method("GET"))
        .and(path_regex("/_matrix/client/versions$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(versions))
        .with_priority(1)
        .mount(server.server())
        .await;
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
    for (verb, body) in [("GET", json!({ "default_action": "block" })), ("PUT", json!({}))] {
        wiremock::Mock::given(method(verb))
            .and(path_regex(CHOICE))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server.server())
            .await;
    }

    assert_eq!(invites_blocked(&session).await.expect("read"), Some(true));
    block_invites(&session, true).await.expect("blocked");
    block_invites(&session, false).await.expect("taken again");
    let sent: Vec<Value> = server
        .server()
        .received_requests()
        .await
        .expect("requests are recorded")
        .iter()
        .filter(|request| {
            request.method.as_str() == "PUT"
                && request.url.path().ends_with("/m.invite_permission_config")
        })
        .map(|request| serde_json::from_slice(&request.body).expect("a JSON body"))
        .collect();
    assert_eq!(sent, [json!({ "default_action": "block" }), json!({})]);
}
