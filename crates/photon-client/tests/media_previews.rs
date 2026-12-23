#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! Which pictures show without asking: what this account reads and sends.

mod homeserver;

use photon_client::{
    PasswordCredentials, SignedIn, set_show_media, show_media, sign_in_with_password,
};
use photon_client::ShowMedia;
use photon_platform::fake::FakeSecretStore;
use serde_json::{Value, json};
use wiremock::matchers::{method, path_regex};
use wiremock::{MockServer, ResponseTemplate};

const CHOICE: &str = r"/account_data/io\.element\.msc4278\.media_preview_config$";

async fn sign_in(server: &str, store: &std::path::Path) -> SignedIn {
    sign_in_with_password(
        &PasswordCredentials {
            homeserver: server,
            username: "alice",
            password: "hunter2",
        },
        "Photon",
        &FakeSecretStore::default(),
        &store.join("store"),
    )
    .await
    .expect("sign in")
}

async fn answer(server: &MockServer, verb: &str, status: u16, body: Value) {
    wiremock::Mock::given(method(verb))
        .and(path_regex(CHOICE))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

/// The homeserver keeps none of the names the choice may have, but for those mounted before.
async fn no_choice(server: &MockServer) {
    let missing = json!({ "errcode": "M_NOT_FOUND", "error": "none" });
    wiremock::Mock::given(method("GET"))
        .and(path_regex(r"/account_data/.*media_preview_config$"))
        .respond_with(ResponseTemplate::new(404).set_body_json(missing))
        .mount(server)
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_choice_is_read_and_written_where_element_keeps_it() {
    let store = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_media", "MEDIADEV").await;
    let session = sign_in(&server.uri(), store.path()).await;
    let kept = json!({ "media_previews": "off", "invite_avatars": "off" });
    answer(server.server(), "GET", 200, kept).await;
    answer(server.server(), "PUT", 200, json!({})).await;
    no_choice(server.server()).await;

    // This device knows nothing yet, so it asks without being told to.
    let read = show_media(&session, false).await.expect("read");
    assert_eq!(read, ShowMedia::Never);
    set_show_media(&session, ShowMedia::Private)
        .await
        .expect("changed");
    let requests = server
        .server()
        .received_requests()
        .await
        .expect("requests are recorded");
    let sent: Vec<Value> = requests
        .iter()
        .filter(|request| {
            request.method.as_str() == "PUT"
                && request.url.path().ends_with(".media_preview_config")
        })
        .map(|request| serde_json::from_slice(&request.body).expect("a JSON body"))
        .collect();
    assert_eq!(
        sent,
        [json!({ "media_previews": "private", "invite_avatars": "off" })],
        "the change lost what else is kept there"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_choice_shows_every_picture() {
    let store = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_media", "MEDIADEV").await;
    let session = sign_in(&server.uri(), store.path()).await;
    no_choice(server.server()).await;
    let read = show_media(&session, true).await.expect("read");
    assert_eq!(read, ShowMedia::Always);
}
