#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! A room's groups of people: what this account reads from the room and writes to it.

mod homeserver;

use std::sync::Arc;
use std::sync::Mutex;

use matrix_sdk::ruma::room_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::Group;
use photon_client::GroupsError;
use photon_client::PasswordCredentials;
use photon_client::SignedIn;
use photon_client::groups_event_type;
use photon_client::room_groups;
use photon_client::set_in_group;
use photon_client::sign_in_with_password;
use photon_platform::fake::FakeSecretStore;
use serde_json::Value;
use serde_json::json;
use wiremock::Mock;
use wiremock::Request;
use wiremock::ResponseTemplate;
use wiremock::matchers::method;
use wiremock::matchers::path_regex;

const ROOM: &str = "!club:example.org";
const AMY: &str = "@amy:example.org";
const BOB: &str = "@bob:example.org";

struct Alice {
    session: SignedIn,
    /// The content of the event that holds the groups.
    held: Arc<Mutex<Option<Value>>>,
    server: MatrixMockServer,
    _store: tempfile::TempDir,
}

fn path() -> String {
    format!("/state/{}/?$", groups_event_type())
}

/// Alice in the room, which holds `start` and takes what is written.
async fn alice(start: Option<Value>) -> Alice {
    let store = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_groups", "GROUPSDEV").await;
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
    let held = Arc::new(Mutex::new(start));
    let read = Arc::clone(&held);
    Mock::given(method("GET"))
        .and(path_regex(path()))
        .respond_with(move |_: &Request| {
            read.lock().unwrap().clone().map_or_else(
                || {
                    let nothing = json!({ "errcode": "M_NOT_FOUND", "error": "nothing" });
                    ResponseTemplate::new(404).set_body_json(nothing)
                },
                |content| ResponseTemplate::new(200).set_body_json(content),
            )
        })
        .mount(server.server())
        .await;
    server
        .sync_joined_room(&session.client, room_id!("!club:example.org"))
        .await;
    Alice {
        session,
        held,
        server,
        _store: store,
    }
}

impl Alice {
    async fn takes_writes(&self) {
        let write = Arc::clone(&self.held);
        Mock::given(method("PUT"))
            .and(path_regex(path()))
            .respond_with(move |request: &Request| {
                *write.lock().unwrap() = Some(request.body_json().unwrap());
                ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$sent" }))
            })
            .mount(self.server.server())
            .await;
    }
}

fn raiders(members: &[&str]) -> Value {
    json!({ "groups": [{ "name": "Raiders", "members": members }] })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_room_nobody_made_groups_in_has_none() {
    let alice = alice(None).await;
    let found = room_groups(&alice.session, ROOM).await.expect("read");
    assert_eq!(found.groups, []);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_is_made_to_what_the_room_holds_at_that_moment() {
    let alice = alice(None).await;
    alice.takes_writes().await;
    set_in_group(&alice.session, ROOM, BOB, "Raiders", true).await.expect("started");
    assert_eq!(*alice.held.lock().unwrap(), Some(raiders(&[BOB])));

    // Somebody else took Bob out, and put in Amy.
    *alice.held.lock().unwrap() = Some(raiders(&[AMY]));
    let after = set_in_group(&alice.session, ROOM, BOB, "raiders", true).await.expect("added");
    let members = vec![AMY.to_owned(), BOB.to_owned()];
    let name = "Raiders".to_owned();
    assert_eq!(after.groups, [Group { name, members }]);
    assert_eq!(*alice.held.lock().unwrap(), Some(raiders(&[AMY, BOB])));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_the_homeserver_refuses_is_an_error() {
    let alice = alice(Some(raiders(&[AMY]))).await;
    let forbidden = json!({ "errcode": "M_FORBIDDEN", "error": "no" });
    Mock::given(method("PUT"))
        .and(path_regex(path()))
        .respond_with(ResponseTemplate::new(403).set_body_json(forbidden))
        .mount(alice.server.server())
        .await;
    let refused = set_in_group(&alice.session, ROOM, BOB, "Raiders", true).await;
    assert!(matches!(refused, Err(GroupsError::Room(_))), "{refused:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn groups_that_do_not_read_are_nobodys() {
    let alice = alice(Some(json!({ "groups": "all" }))).await;
    let found = room_groups(&alice.session, ROOM).await.expect("read");
    assert_eq!(found.groups, []);
}
