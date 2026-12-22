#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! Call notifications and declines as sync delivers them, and the decline this account sends.

mod homeserver;

use std::time::Duration;

use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{MilliSecondsSinceUnixEpoch, room_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use photon_client::{
    CallAlert, CallAlerts, CallIntent, DeclineCallError, PasswordCredentials, decline_call,
    sign_in_with_password,
};
use photon_platform::fake::FakeSecretStore;
use serde_json::{Value, json};
use wiremock::matchers::{body_json, method, path_regex};
use wiremock::{Mock, ResponseTemplate};

const ROOM: &str = "!call:example.org";

fn now_ms() -> u64 {
    MilliSecondsSinceUnixEpoch::now().get().into()
}

fn event(event_type: &str, sender: &str, content: &Value) -> Raw<AnySyncTimelineEvent> {
    let event = json!({
        "type": event_type,
        "sender": sender,
        "event_id": format!("${}", event_type.replace('.', "-")),
        "origin_server_ts": now_ms(),
        "content": content,
    });
    Raw::from_json(serde_json::value::to_raw_value(&event).unwrap())
}

fn ring() -> Value {
    json!({
        "sender_ts": now_ms(),
        "lifetime": 30_000,
        "notification_type": "ring",
        "m.call.intent": "video",
        "m.mentions": {"room": true, "user_ids": []},
        "m.relates_to": {"rel_type": "m.reference", "event_id": "$member"},
    })
}

/// The alerts `events` lead to, delivered in one sync of an open room.
async fn alerts_of(events: Vec<Raw<AnySyncTimelineEvent>>) -> Vec<CallAlert> {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let mut alerts = CallAlerts::start(&client);
    let mut room = JoinedRoomBuilder::new(room_id!("!call:example.org"));
    for event in events {
        room = room.add_timeline_event(event);
    }
    server.sync_room(&client, room).await;
    std::iter::from_fn(|| alerts.try_next()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_ring_from_someone_else_is_an_alert_under_either_name() {
    for name in ["org.matrix.msc4075.rtc.notification", "m.rtc.notification"] {
        let alerts = alerts_of(vec![event(name, "@ana:example.org", &ring())]).await;
        let [CallAlert::Started(call)] = alerts.as_slice() else {
            panic!("{name}: {alerts:?}");
        };
        assert_eq!(call.room_id, ROOM);
        assert_eq!(call.caller.user_id, "@ana:example.org");
        assert!(call.ring);
        assert_eq!(call.intent, CallIntent::Video);
        assert!(call.rings_for > Duration::from_secs(20), "{call:?}");
        assert!(call.rings_for <= Duration::from_secs(30), "{call:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_decline_names_the_notification_and_who_declined() {
    let decline = json!({"m.relates_to": {"rel_type": "m.reference", "event_id": "$ring"}});
    let alerts = alerts_of(vec![
        event(
            "m.room.message",
            "@ana:example.org",
            &json!({"msgtype": "m.text", "body": "hi"}),
        ),
        event(
            "org.matrix.msc4310.rtc.decline",
            "@bo:example.org",
            &decline,
        ),
    ])
    .await;
    assert_eq!(
        alerts,
        [CallAlert::Declined {
            room_id: ROOM.to_owned(),
            notification_id: "$ring".to_owned(),
            user_id: "@bo:example.org".to_owned(),
        }]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn declining_sends_the_decline_as_a_reference_to_the_notification() {
    let dir = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_decline", "DECLINEDEV").await;
    let session = sign_in_with_password(
        &PasswordCredentials {
            homeserver: &server.uri(),
            username: "alice",
            password: "hunter2",
        },
        "Photon",
        &FakeSecretStore::default(),
        &dir.path().join("store"),
    )
    .await
    .expect("sign in");
    let unknown = decline_call(&session, ROOM, "$ring:example.org").await;
    assert!(
        matches!(unknown, Err(DeclineCallError::UnknownRoom { .. })),
        "{unknown:?}"
    );

    server
        .sync_joined_room(&session.client, room_id!("!call:example.org"))
        .await;
    // The room is not encrypted. The mock server's own answer wants another access token.
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/.*/state/m\.room\.encryption"))
        .respond_with(
            ResponseTemplate::new(404)
                .set_body_json(json!({"errcode": "M_NOT_FOUND", "error": "no such state"})),
        )
        .mount(server.server())
        .await;
    Mock::given(method("PUT"))
        .and(path_regex(
            r"/rooms/.*/send/org\.matrix\.msc4310\.rtc\.decline/",
        ))
        .and(body_json(json!({
            "m.relates_to": {"rel_type": "m.reference", "event_id": "$ring:example.org"},
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"event_id": "$declined"})))
        .expect(1)
        .mount(server.server())
        .await;
    decline_call(&session, ROOM, "$ring:example.org")
        .await
        .expect("declined");
}
