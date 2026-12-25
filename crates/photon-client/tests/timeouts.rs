#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! Timing someone out of a room: what this account writes to the room and to its own data.

mod homeserver;

use std::sync::Arc;
use std::sync::Mutex;

use matrix_sdk::ruma::room_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::Moderation;
use photon_client::PasswordCredentials;
use photon_client::SignedIn;
use photon_client::end_due_timeouts;
use photon_client::moderate;
use photon_client::sign_in_with_password;
use photon_client::timeouts;
use photon_platform::fake::FakeSecretStore;
use serde_json::Value;
use serde_json::json;
use wiremock::Mock;
use wiremock::Request;
use wiremock::ResponseTemplate;
use wiremock::matchers::method;
use wiremock::matchers::path_regex;

const ROOM: &str = "!club:example.org";
const BOB: &str = "@bob:example.org";
const LEVELS: &str = "/rooms/.*/state/m.room.power_levels";
const KEPT: &str = "/account_data/com.alisonjenkins.photon.timeouts";

/// What the homeserver holds under one path.
type Held = Arc<Mutex<Option<Value>>>;

struct Alice {
    session: SignedIn,
    levels: Held,
    kept: Held,
    server: MatrixMockServer,
    _store: tempfile::TempDir,
}

/// Answer reads of `path` with what was last written to it.
async fn holds(server: &MatrixMockServer, path: &str, start: Option<Value>) -> Held {
    let held: Held = Arc::new(Mutex::new(start));
    let read = Arc::clone(&held);
    Mock::given(method("GET"))
        .and(path_regex(path))
        .respond_with(move |_: &Request| {
            let value = read.lock().unwrap().clone();
            let nothing = json!({ "errcode": "M_NOT_FOUND", "error": "nothing" });
            let status = if value.is_some() { 200 } else { 404 };
            ResponseTemplate::new(status).set_body_json(value.unwrap_or(nothing))
        })
        .mount(server.server())
        .await;
    let write = Arc::clone(&held);
    Mock::given(method("PUT"))
        .and(path_regex(path))
        .respond_with(move |request: &Request| {
            *write.lock().unwrap() = Some(request.body_json().unwrap());
            ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$sent" }))
        })
        .mount(server.server())
        .await;
    held
}

fn start() -> Value {
    json!({
        "users": { "@alice:example.org": 100, BOB: 50 },
        "events": { "m.reaction": -3 },
        "org.example.new": true,
    })
}

async fn alice() -> Alice {
    let store = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_timeouts", "TIMEOUTDEV").await;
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
    let levels = holds(&server, LEVELS, Some(start())).await;
    let kept = holds(&server, KEPT, None).await;
    server.sync_joined_room(&session.client, room_id!("!club:example.org")).await;
    Alice {
        session,
        levels,
        kept,
        server,
        _store: store,
    }
}

impl Alice {
    fn level(&self) -> Value {
        let levels = self.levels.lock().unwrap();
        levels.as_ref().unwrap().pointer("/users/@bob:example.org").unwrap().clone()
    }

    async fn time_out(&self, until: u64) {
        moderate(&self.session, ROOM, BOB, Moderation::TimeOut { until })
            .await
            .expect("timed out");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_level_goes_below_all_and_comes_back_with_nothing_else_changed() {
    let alice = alice().await;
    alice.time_out(1000).await;
    assert_eq!(alice.level(), json!(-4));

    // A new length keeps what to give back.
    alice.time_out(2000).await;
    let left = end_due_timeouts(&alice.session, 1999).await.expect("asked");
    assert_eq!((left.len(), alice.level()), (1, json!(-4)));

    let left = end_due_timeouts(&alice.session, 2000).await.expect("asked");
    assert!(left.is_empty());
    assert_eq!(*alice.levels.lock().unwrap(), Some(start()));
    assert!(timeouts(&alice.session).await.expect("read").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_level_someone_changed_meanwhile_is_left_alone() {
    let alice = alice().await;
    alice.time_out(1000).await;
    let mut changed = start();
    *changed.pointer_mut("/users/@bob:example.org").unwrap() = json!(10);
    *alice.levels.lock().unwrap() = Some(changed);
    let left = end_due_timeouts(&alice.session, 5000).await.expect("asked");
    assert!(left.is_empty());
    assert_eq!(alice.level(), json!(10));
}

/// Refuse to change the room's levels with `status`.
async fn refuse(alice: &Alice, status: u16) {
    Mock::given(method("PUT"))
        .and(path_regex(LEVELS))
        .respond_with(
            ResponseTemplate::new(status)
                .set_body_json(json!({ "errcode": "M_FORBIDDEN", "error": "no" })),
        )
        .with_priority(1)
        .mount(alice.server.server())
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_timeout_the_room_refuses_leaves_nothing_to_end() {
    let alice = alice().await;
    refuse(&alice, 403).await;
    moderate(&alice.session, ROOM, BOB, Moderation::TimeOut { until: 1000 })
        .await
        .expect_err("refused");
    assert_eq!(*alice.kept.lock().unwrap(), Some(json!({ "people": [] })));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_may_not_be_ended_any_more_is_forgotten() {
    let alice = alice().await;
    alice.time_out(1000).await;
    refuse(&alice, 403).await;
    assert!(end_due_timeouts(&alice.session, 1000).await.expect("asked").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_the_homeserver_fails_on_stays_to_be_ended() {
    let alice = alice().await;
    alice.time_out(1000).await;
    refuse(&alice, 400).await;
    let left = end_due_timeouts(&alice.session, 1000).await.expect("asked");
    assert_eq!(left.len(), 1);
}
