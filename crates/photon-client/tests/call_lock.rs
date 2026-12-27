#![allow(clippy::expect_used, clippy::unwrap_used)]
//! The lock on a room's call, over a mock homeserver: it is read at the start and again when
//! sync tells of somebody joining, and what this device writes counts at once.

use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use photon_client::CallMemberWatch;
use photon_matrixrtc::call_lock;
use serde_json::Value;
use serde_json::json;
use wiremock::Mock;
use wiremock::ResponseTemplate;
use wiremock::matchers::method;
use wiremock::matchers::path_regex;

const ROOM: &str = "!call:example.org";
const SOON: Duration = Duration::from_secs(5);

fn lock(admitted: &str) -> Value {
    json!({ "admitted": [admitted], "joins": [7] })
}

/// Answers a request for the lock (`GET`) or one that writes it (`PUT`).
async fn answer(server: &MatrixMockServer, verb: &str, status: u16, body: &Value) {
    Mock::given(method(verb))
        .and(path_regex(format!("/state/{}/?$", call_lock::event_type())))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server.server())
        .await;
}

async fn in_the_room(server: &MatrixMockServer) -> Client {
    let client = server.client_builder().build().await;
    server
        .sync_room(&client, JoinedRoomBuilder::new(room_id!("!call:example.org")))
        .await;
    client
}

/// The content of the lock among what the watch reports.
async fn lock_in(watch: &CallMemberWatch) -> Option<Value> {
    let events = tokio::time::timeout(SOON, watch.events()).await.unwrap();
    let mut events = events.unwrap().into_iter();
    let event = events.find(|event| event.get("type") == Some(&json!(call_lock::event_type())))?;
    event.get("content").cloned()
}

fn joiner() -> Raw<AnySyncTimelineEvent> {
    let event = json!({
        "type": "org.matrix.msc3401.call.member",
        "state_key": "_@bob:example.org_BOB",
        "sender": "@bob:example.org",
        "event_id": "$bob",
        "origin_server_ts": 1_700_000_000_000_u64,
        "content": {},
    });
    Raw::from_json(serde_json::value::to_raw_value(&event).unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_first_reading_has_the_lock() {
    let server = MatrixMockServer::new().await;
    answer(&server, "GET", 200, &lock("@amy:example.org")).await;
    let client = in_the_room(&server).await;
    let watch = CallMemberWatch::start(&client, ROOM).with_lock();
    assert_eq!(lock_in(&watch).await, Some(lock("@amy:example.org")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_that_was_never_locked_has_none_and_a_joiner_makes_it_ask_again() {
    let server = MatrixMockServer::new().await;
    let missing = json!({ "errcode": "M_NOT_FOUND", "error": "none" });
    answer(&server, "GET", 404, &missing).await;
    let client = in_the_room(&server).await;
    let watch = CallMemberWatch::start(&client, ROOM).with_lock();
    assert_eq!(lock_in(&watch).await, None);

    server.server().reset().await;
    answer(&server, "GET", 200, &lock("@amy:example.org")).await;
    let joined = JoinedRoomBuilder::new(room_id!("!call:example.org"));
    server
        .sync_room(&client, joined.add_timeline_event(joiner()))
        .await;
    let locked = async {
        while lock_in(&watch).await.is_none() {
            assert!(watch.changed().await);
        }
    };
    tokio::time::timeout(SOON, locked).await.expect("the lock is heard of");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lock_this_device_wrote_counts_at_once() {
    let server = MatrixMockServer::new().await;
    let missing = json!({ "errcode": "M_NOT_FOUND", "error": "none" });
    answer(&server, "GET", 404, &missing).await;
    answer(&server, "PUT", 200, &json!({ "event_id": "$lock" })).await;
    let client = in_the_room(&server).await;
    let watch = CallMemberWatch::start(&client, ROOM).with_lock();
    assert_eq!(lock_in(&watch).await, None);
    watch.write_lock(lock("@amy:example.org")).await.unwrap();
    assert_eq!(lock_in(&watch).await, Some(lock("@amy:example.org")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lock_the_homeserver_refuses_is_an_error_and_changes_nothing() {
    let server = MatrixMockServer::new().await;
    let missing = json!({ "errcode": "M_NOT_FOUND", "error": "none" });
    answer(&server, "GET", 404, &missing).await;
    let forbidden = json!({ "errcode": "M_FORBIDDEN", "error": "no" });
    answer(&server, "PUT", 403, &forbidden).await;
    let client = in_the_room(&server).await;
    let watch = CallMemberWatch::start(&client, ROOM).with_lock();
    assert_eq!(lock_in(&watch).await, None);
    watch
        .write_lock(lock("@amy:example.org"))
        .await
        .expect_err("the homeserver said no");
    assert_eq!(lock_in(&watch).await, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_joined_before_the_room_is_known_has_the_lock_once_it_is() {
    let server = MatrixMockServer::new().await;
    answer(&server, "GET", 200, &lock("@amy:example.org")).await;
    answer(&server, "PUT", 200, &json!({ "event_id": "$lock" })).await;
    let client = server.client_builder().build().await;
    let watch = CallMemberWatch::start(&client, ROOM).with_lock();
    assert_eq!(lock_in(&watch).await, None);

    let joined = JoinedRoomBuilder::new(room_id!("!call:example.org"));
    server.sync_room(&client, joined).await;
    assert_eq!(lock_in(&watch).await, Some(lock("@amy:example.org")));
    watch.write_lock(lock("@bob:example.org")).await.unwrap();
    assert_eq!(lock_in(&watch).await, Some(lock("@bob:example.org")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn many_who_join_together_are_one_question() {
    let server = MatrixMockServer::new().await;
    let missing = json!({ "errcode": "M_NOT_FOUND", "error": "none" });
    answer(&server, "GET", 404, &missing).await;
    let client = in_the_room(&server).await;
    let watch = CallMemberWatch::start(&client, ROOM).with_lock();
    assert_eq!(lock_in(&watch).await, None);

    for _ in 0..5 {
        let joined = JoinedRoomBuilder::new(room_id!("!call:example.org"));
        server
            .sync_room(&client, joined.add_timeline_event(joiner()))
            .await;
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let questions = async || {
        let requests = server.server().received_requests().await.unwrap();
        let lock = format!("/state/{}", call_lock::event_type());
        requests
            .iter()
            .filter(|request| request.url.path().contains(&lock))
            .count()
    };
    assert_eq!(questions().await, 1, "asked again at once");
    let again = async {
        while questions().await < 2 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(SOON, again).await.expect("asked again");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(questions().await, 2);
}
