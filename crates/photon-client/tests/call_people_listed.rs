#![allow(clippy::expect_used)]
//! The people the room list shows in a call go once they are not in it, whether or not an event
//! says so.

use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::SlidingSyncList;
use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;
use matrix_sdk::ruma::api::client::sync::sync_events::msc4186::Response;
use matrix_sdk::ruma::api::client::sync::sync_events::msc4186::response::Room;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::CorrelationId;
use photon_client::ListMirror;
use photon_client::RoomListUpdates;
use photon_client::RoomSummary;
use photon_client::SyncHandle;
use serde_json::Value;
use serde_json::json;

const AMY: &str = "@amy:example.org";
const BEN: &str = "@ben:example.org";
const FOUR_HOURS_MS: u64 = 14_400_000;

fn now_ms() -> u64 {
    MilliSecondsSinceUnixEpoch::now().get().into()
}

fn raw<T>(event: &Value) -> Raw<T> {
    Raw::from_json(serde_json::value::to_raw_value(event).expect("it is JSON"))
}

fn in_room(user: &str, membership: &str) -> Value {
    json!({
        "type": "m.room.member",
        "state_key": user,
        "sender": user,
        "event_id": format!("$room-{user}-{membership}"),
        "origin_server_ts": 1,
        "content": {"membership": membership},
    })
}

/// `user` joined the call now, for `expires_ms`.
fn in_call(user: &str, expires_ms: u64) -> Value {
    json!({
        "type": "org.matrix.msc3401.call.member",
        "state_key": format!("_{user}_DEVICE_m.call"),
        "sender": user,
        "event_id": format!("$call-{user}"),
        "origin_server_ts": now_ms(),
        "content": {
            "application": "m.call",
            "call_id": "",
            "scope": "m.room",
            "device_id": "DEVICE",
            "expires": expires_ms,
            "focus_active": {"type": "livekit", "focus_selection": "oldest_membership"},
            "foci_preferred": [
                {"type": "livekit", "livekit_service_url": "https://sfu.test", "livekit_alias": "a"},
            ],
        },
    })
}

/// A Matrix 2.0 membership of `user`, sticky for `ttl_ms` more.
fn sticky(user: &str, membership: &str, sent: u64, ttl_ms: u64) -> Value {
    json!({
        "type": "m.rtc.member",
        "sender": user,
        "event_id": format!("$sticky-{membership}"),
        "origin_server_ts": sent,
        "content": {
            "slot_id": "m.call#ROOM",
            "application": {"type": "m.call"},
            "member": {"id": "uuid", "device_id": "DEVICE", "membership": membership},
            "transports": {
                "published": [{"type": "m.livekit", "livekit_service_url": "https://sfu.test"}],
            },
            "msc4354_sticky_key": "uuid",
        },
        "msc4354_sticky": {"duration_ms": ttl_ms},
        "unsigned": {"msc4354_sticky_duration_ttl_ms": ttl_ms},
    })
}

/// A signed-in client and its room list, as the app reads it.
struct Listed {
    server: MatrixMockServer,
    client: Client,
    _handle: SyncHandle,
    list: RoomListUpdates,
    mirror: ListMirror<RoomSummary>,
}

impl Listed {
    /// One room, with `state` in it.
    async fn with(state: &[Value]) -> Self {
        let server = MatrixMockServer::new().await;
        let versions = server.mock_versions();
        versions.with_simplified_sliding_sync().ok().mount().await;
        let client = server.client_builder().build().await;
        sync(&server, &client, state, &[]).await;
        let handle = SyncHandle::new(client.clone(), &CorrelationId::new())
            .await
            .expect("builds");
        let list = handle.room_list().await.expect("opens");
        Self {
            server,
            client,
            _handle: handle,
            list,
            mirror: ListMirror::default(),
        }
    }

    /// Whether the list comes to show just `people` in the room's call.
    async fn shows(&mut self, people: &[&str]) -> bool {
        for _ in 0..500 {
            self.mirror.sync(&mut self.list.updates).expect("fits");
            if let Some(room) = self.mirror.items().first() {
                let shown = room.call.iter().map(|member| member.user_id.as_str());
                if shown.eq(people.iter().copied()) {
                    return true;
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        false
    }
}

async fn sync(server: &MatrixMockServer, client: &Client, state: &[Value], timeline: &[Value]) {
    let mut room = Room::new();
    room.required_state = state.iter().map(raw).collect();
    room.timeline = timeline.iter().map(raw).collect();
    let mut response = Response::new("1".to_owned());
    let id = room_id!("!call:example.org").to_owned();
    response.rooms.insert(id, room);
    let sync = server.mock_sliding_sync();
    // Without a list the SDK leaves the rooms of an answer alone.
    let list = SlidingSyncList::builder("all");
    sync.ok_and_run(client, |builder| builder.add_list(list), response)
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn somebody_whose_membership_ran_out_goes_without_another_sync() {
    let state = [
        in_room(AMY, "join"),
        in_room(BEN, "join"),
        in_call(AMY, FOUR_HOURS_MS),
        in_call(BEN, 2_000),
    ];
    let mut listed = Listed::with(&state).await;
    assert!(listed.shows(&[AMY, BEN]).await, "both are in the call");
    assert!(listed.shows(&[AMY]).await, "Ben's membership ran out");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn somebody_in_a_call_by_a_sticky_event_comes_and_goes() {
    let mut listed = Listed::with(&[in_room(AMY, "join")]).await;
    assert!(listed.shows(&[]).await);

    let joins = sticky(AMY, "join", 1, 600_000);
    sync(&listed.server, &listed.client, &[], &[joins]).await;
    assert!(listed.shows(&[AMY]).await, "Amy joined");

    let leaves = sticky(AMY, "leave", 2, 600_000);
    sync(&listed.server, &listed.client, &[], &[leaves]).await;
    assert!(listed.shows(&[]).await, "Amy left");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn somebody_whose_sticky_membership_ran_out_goes_without_another_sync() {
    let mut listed = Listed::with(&[in_room(AMY, "join")]).await;
    let joins = sticky(AMY, "join", now_ms(), 2_000);
    sync(&listed.server, &listed.client, &[], &[joins]).await;
    assert!(listed.shows(&[AMY]).await, "Amy joined");
    assert!(listed.shows(&[]).await, "Amy's membership ran out");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn somebody_who_left_the_room_is_not_in_its_call() {
    let state = [
        in_room(AMY, "join"),
        in_room(BEN, "join"),
        in_call(AMY, FOUR_HOURS_MS),
        in_call(BEN, FOUR_HOURS_MS),
    ];
    let mut listed = Listed::with(&state).await;
    assert!(listed.shows(&[AMY, BEN]).await, "both are in the call");

    let gone = [in_room(BEN, "leave")];
    sync(&listed.server, &listed.client, &gone, &[]).await;
    assert!(listed.shows(&[AMY]).await, "Ben left the room");
}
