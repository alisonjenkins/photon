#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! Whether a room is a forum: what is read, written and waited for.

mod homeserver;

use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use matrix_sdk::ruma::event_id;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::user_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::PasswordCredentials;
use photon_client::SignedIn;
use photon_client::forum_event_type;
use photon_client::room_forum;
use photon_client::set_forum;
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

struct Alice {
    session: SignedIn,
    /// The room's state event, as last written.
    held: Arc<Mutex<Option<Value>>>,
    /// The page of threads the homeserver lists.
    threads: Arc<Mutex<Value>>,
    server: MatrixMockServer,
    _store: tempfile::TempDir,
}

async fn alice() -> Alice {
    let store = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_forum", "FORUMDEV").await;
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
    let state = format!("/rooms/.*/state/{}", forum_event_type());
    let held = Arc::new(Mutex::new(None::<Value>));
    let read = Arc::clone(&held);
    Mock::given(method("GET"))
        .and(path_regex(&state))
        .respond_with(move |_: &Request| {
            let value = read.lock().unwrap().clone();
            let status = if value.is_some() { 200 } else { 404 };
            let nothing = json!({ "errcode": "M_NOT_FOUND", "error": "nothing" });
            ResponseTemplate::new(status).set_body_json(value.unwrap_or(nothing))
        })
        .mount(server.server())
        .await;
    let write = Arc::clone(&held);
    Mock::given(method("PUT"))
        .and(path_regex(&state))
        .respond_with(move |request: &Request| {
            *write.lock().unwrap() = Some(request.body_json().unwrap());
            ResponseTemplate::new(200).set_body_json(json!({ "event_id": "$sent" }))
        })
        .mount(server.server())
        .await;
    let threads = Arc::new(Mutex::new(json!({ "chunk": [] })));
    let listed = Arc::clone(&threads);
    Mock::given(method("GET"))
        .and(path_regex("/rooms/.*/threads"))
        .respond_with(move |_: &Request| {
            ResponseTemplate::new(200).set_body_json(listed.lock().unwrap().clone())
        })
        .mount(server.server())
        .await;
    server
        .sync_joined_room(&session.client, room_id!("!club:example.org"))
        .await;
    Alice {
        session,
        held,
        threads,
        server,
        _store: store,
    }
}

/// A post by Bob that Bob answered with `answer`.
fn thread(answer: &str) -> Value {
    let message = |id: &str, body: &str, at: u32| {
        json!({
            "type": "m.room.message",
            "event_id": id,
            "room_id": ROOM,
            "sender": "@bob:example.org",
            "origin_server_ts": at,
            "content": { "msgtype": "m.text", "body": body },
        })
    };
    let mut post = message("$post", "Raid on Friday", 1);
    let unsigned = json!({
        "m.relations": {
            "m.thread": {
                "latest_event": message("$answer", answer, 2),
                "count": 1,
                "current_user_participated": false,
            },
        },
    });
    post.as_object_mut()
        .unwrap()
        .insert("unsigned".to_owned(), unsigned);
    json!({ "chunk": [post] })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_room_is_a_chat_until_it_is_made_a_forum() {
    let alice = alice().await;
    let chat = room_forum(&alice.session, ROOM, None).await.unwrap();
    assert!(!chat.on);

    set_forum(&alice.session, ROOM, true).await.unwrap();
    assert_eq!(*alice.held.lock().unwrap(), Some(json!({ "on": true })));
    *alice.threads.lock().unwrap() = thread("me");
    let forum = room_forum(&alice.session, ROOM, None).await.unwrap();
    assert!(forum.on);
    assert_eq!(forum.threads.threads.len(), 1);

    set_forum(&alice.session, ROOM, false).await.unwrap();
    assert!(!room_forum(&alice.session, ROOM, None).await.unwrap().on);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_an_answer_ends_the_wait_for_news() {
    let alice = alice().await;
    *alice.held.lock().unwrap() = Some(json!({ "on": true }));
    *alice.threads.lock().unwrap() = thread("me");
    let known = room_forum(&alice.session, ROOM, None).await.unwrap();
    let waiting = room_forum(&alice.session, ROOM, Some(known.clone()));
    tokio::pin!(waiting);
    let quiet = Duration::from_millis(300);
    assert!(tokio::time::timeout(quiet, &mut waiting).await.is_err());

    let bob = EventFactory::new().sender(user_id!("@bob:example.org"));
    let room = JoinedRoomBuilder::new(room_id!("!club:example.org"));
    let reply = bob
        .text_msg("me too")
        .in_thread(event_id!("$post"), event_id!("$answer"))
        .event_id(event_id!("$second"));
    *alice.threads.lock().unwrap() = thread("me too");
    alice
        .server
        .sync_room(&alice.session.client, room.add_timeline_event(reply))
        .await;
    let news = tokio::time::timeout(Duration::from_secs(5), waiting).await;
    let news = news.expect("the answer is news").unwrap();
    assert_ne!(news, known);
}
