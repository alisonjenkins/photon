//! The rooms shared with someone: those the store knows of, and those the homeserver lists.
#![recursion_limit = "256"]
#![allow(clippy::expect_used)]
#![cfg(not(target_arch = "wasm32"))]

mod homeserver;

use matrix_sdk::ruma::RoomId;
use matrix_sdk_test::JoinedRoomBuilder;
use photon_client::PasswordCredentials;
use photon_client::mutual_rooms;
use photon_client::sign_in_with_password;
use photon_platform::fake::FakeSecretStore;
use serde_json::json;
use wiremock::Mock;
use wiremock::ResponseTemplate;
use wiremock::matchers::method;
use wiremock::matchers::path_regex;
use wiremock::matchers::query_param;
use wiremock::matchers::query_param_is_missing;

const BOB: &str = "@bob:example.org";
const LIST: &str = "/_matrix/client/v1/mutual_rooms$";

/// The rooms shared with Bob on a homeserver of Matrix `version`, whose first page of them is
/// `first`. The store knows no one in any room.
async fn shared(version: &str, first: ResponseTemplate) -> Vec<String> {
    let store = tempfile::tempdir().expect("a folder");
    let server = homeserver::password_homeserver("syt_mutual", "MUTUALDEV").await;
    let versions = json!({ "versions": ["v1.11", version] });
    Mock::given(method("GET"))
        .and(path_regex("/_matrix/client/versions$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(versions))
        .with_priority(1)
        .mount(server.server())
        .await;
    let credentials = PasswordCredentials {
        homeserver: &server.uri(),
        username: "alice",
        password: "hunter2",
    };
    let secrets = FakeSecretStore::default();
    let store = store.path().join("store");
    let session = sign_in_with_password(&credentials, "Photon", &secrets, &store)
        .await
        .expect("sign in");
    for room in ["!club:example.org", "!work:example.org", "!mine:example.org"] {
        let room = RoomId::parse(room).expect("a room id");
        server
            .sync_room(&session.client, JoinedRoomBuilder::new(&room))
            .await;
    }
    Mock::given(method("GET"))
        .and(path_regex(LIST))
        .and(query_param("user_id", BOB))
        .and(query_param_is_missing("from"))
        .respond_with(first)
        .mount(server.server())
        .await;
    let second = json!({ "count": 3, "joined": ["!work:example.org"] });
    Mock::given(method("GET"))
        .and(path_regex(LIST))
        .and(query_param("from", "more"))
        .respond_with(ResponseTemplate::new(200).set_body_json(second))
        .mount(server.server())
        .await;
    let mut rooms = mutual_rooms(&session, BOB).await.expect("they are read");
    rooms.sort();
    rooms
}

fn first_page() -> ResponseTemplate {
    // The account is not in the second room as far as it knows.
    let first = json!({
        "count": 3,
        "joined": ["!club:example.org", "!unknown:example.org"],
        "next_batch": "more",
    });
    ResponseTemplate::new(200).set_body_json(first)
}

#[tokio::test]
async fn every_page_of_the_homeservers_list_counts() {
    let rooms = shared("v1.19", first_page()).await;
    assert_eq!(rooms, ["!club:example.org", "!work:example.org"]);
}

#[tokio::test]
async fn a_homeserver_that_does_not_offer_the_list_is_not_asked() {
    assert_eq!(shared("v1.18", first_page()).await, [""; 0]);
}

#[tokio::test]
async fn a_homeserver_that_fails_leaves_what_the_store_knows() {
    assert_eq!(shared("v1.19", ResponseTemplate::new(500)).await, [""; 0]);
}
