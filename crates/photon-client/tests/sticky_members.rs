#![allow(clippy::expect_used, clippy::unwrap_used, clippy::indexing_slicing)]
//! People who join a call by a sticky event (Matrix 2.0 calls) are in it like the others.

use std::time::Duration;

use futures_util::FutureExt as _;
use matrix_sdk::Client;
use matrix_sdk::SlidingSyncList;
use matrix_sdk::ruma::api::client::sync::sync_events::msc4186::Response;
use matrix_sdk::ruma::api::client::sync::sync_events::msc4186::response::Room;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::CallMemberWatch;
use photon_client::RoomSummary;
use serde_json::{Value, json};

const ROOM: &str = "!call:example.org";
const AMY: &str = "@amy:example.org";
const WAKE_WITHIN: Duration = Duration::from_secs(5);

fn sticky(event_id: &str, event_type: &str, sent: u64, content: &Value) -> Value {
    json!({
        "type": event_type,
        "sender": AMY,
        "event_id": event_id,
        "origin_server_ts": sent,
        "content": content,
        "msc4354_sticky": {"duration_ms": 600_000},
        "unsigned": {"msc4354_sticky_duration_ttl_ms": 600_000},
    })
}

fn joins() -> Value {
    let content = json!({
        "slot_id": "m.call#ROOM",
        "application": {"type": "m.call"},
        "member": {"id": "uuid", "user_id": AMY, "device_id": "AMYDEV", "membership": "join"},
        "transports": {
            "published": [{"type": "m.livekit", "livekit_service_url": "https://sfu.test"}],
            "can_subscribe": ["m.livekit"],
        },
        "msc4354_sticky_key": "uuid",
    });
    sticky("$join", "m.rtc.member", 1, &content)
}

fn leaves() -> Value {
    let content = json!({
        "slot_id": "m.call#ROOM",
        "member": {"id": "uuid", "membership": "leave"},
        "msc4354_sticky_key": "uuid",
    });
    sticky("$leave", "m.rtc.member", 2, &content)
}

fn raw<T>(event: &Value) -> Raw<T> {
    Raw::from_json(serde_json::value::to_raw_value(event).unwrap())
}

/// One sync that brings `timeline`, and Amy as somebody in the room if `amy_joined`.
async fn sync(server: &MatrixMockServer, client: &Client, amy_joined: bool, timeline: &[Value]) {
    let mut room = Room::new();
    if amy_joined {
        room.required_state = vec![raw(&json!({
            "type": "m.room.member",
            "state_key": AMY,
            "sender": AMY,
            "event_id": "$amy",
            "origin_server_ts": 1,
            "content": {"membership": "join"},
        }))];
    }
    room.timeline = timeline.iter().map(raw).collect();
    let mut response = Response::new("1".to_owned());
    response
        .rooms
        .insert(room_id!("!call:example.org").to_owned(), room);
    server
        .mock_sliding_sync()
        .ok_and_run(
            client,
            // Without a list the SDK leaves the rooms of an answer alone.
            |builder| builder.add_list(SlidingSyncList::builder("all")),
            response,
        )
        .await;
}

async fn client(server: &MatrixMockServer) -> Client {
    server
        .mock_versions()
        .with_simplified_sliding_sync()
        .ok()
        .mount()
        .await;
    server.client_builder().build().await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn joining_and_leaving_by_sticky_events_wakes_the_watch() {
    let server = MatrixMockServer::new().await;
    let client = client(&server).await;
    sync(&server, &client, true, &[]).await;
    let watch = CallMemberWatch::start(&client, ROOM);
    assert!(watch.events().await.unwrap().is_empty());

    sync(&server, &client, false, &[joins()]).await;
    let woke = tokio::time::timeout(WAKE_WITHIN, watch.changed()).await;
    assert_eq!(woke, Ok(true));
    let events = watch.events().await.unwrap();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["sender"], AMY);
    assert_eq!(events[0]["state_key"], "uuid");
    assert_eq!(events[0]["content"]["member"]["device_id"], "AMYDEV");
    let room = client.get_room(room_id!("!call:example.org")).unwrap();
    let call = RoomSummary::from_room(&room).await.call;
    assert_eq!(call.len(), 1);
    assert_eq!(call[0].user_id, AMY);

    sync(&server, &client, false, &[leaves()]).await;
    let woke = tokio::time::timeout(WAKE_WITHIN, watch.changed()).await;
    assert_eq!(woke, Ok(true));
    assert!(watch.events().await.unwrap().is_empty());
    assert!(RoomSummary::from_room(&room).await.call.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_sticky_event_wakes_nothing_and_a_dropped_wait_misses_nothing() {
    let server = MatrixMockServer::new().await;
    let client = client(&server).await;
    sync(&server, &client, true, &[]).await;
    let watch = CallMemberWatch::start(&client, ROOM);
    while watch.changed().now_or_never().is_some() {}

    let other = json!({"msc4354_sticky_key": "m.call#ROOM", "lifetime": 1});
    let other = sticky("$ring", "org.matrix.msc4075.rtc.notification", 1, &other);
    sync(&server, &client, false, &[other]).await;
    assert_eq!(watch.changed().now_or_never(), None);

    sync(&server, &client, false, &[joins()]).await;
    let woke = tokio::time::timeout(WAKE_WITHIN, watch.changed()).await;
    assert_eq!(woke, Ok(true));
}
