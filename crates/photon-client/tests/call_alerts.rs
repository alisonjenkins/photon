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
    CallAlert, CallAlerts, CallIntent, DeclineCallError, PasswordCredentials, SignedIn, announce_call,
    decline_call, ring_person, sign_in_with_password, tell_call,
};
use photon_platform::fake::FakeSecretStore;
use serde_json::{Value, json};
use wiremock::matchers::{body_json, body_partial_json, method, path_regex, query_param};
use wiremock::{Mock, MockBuilder, ResponseTemplate};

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
    call_sent(now_ms(), "ring")
}

fn call_sent(at: u64, kind: &str) -> Value {
    json!({
        "sender_ts": at,
        "lifetime": 30_000,
        "notification_type": kind,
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
async fn a_ring_that_comes_too_late_is_a_call_of_the_past() {
    let hour_ago = now_ms() - 3_600_000;
    let late = |kind: &str| {
        let event = json!({
            "type": "org.matrix.msc4075.rtc.notification",
            "sender": "@ana:example.org",
            "event_id": "$late",
            "origin_server_ts": hour_ago,
            "content": call_sent(hour_ago, kind),
        });
        Raw::from_json(serde_json::value::to_raw_value(&event).unwrap())
    };
    let alerts = alerts_of(vec![late("ring")]).await;
    let [CallAlert::Past { call, sent_ms }] = alerts.as_slice() else {
        panic!("{alerts:?}");
    };
    assert_eq!((call.room_id.as_str(), *sent_ms), (ROOM, hour_ago));
    assert!(alerts_of(vec![late("notification")]).await.is_empty());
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

/// Mount an answer to one kind of request, wanted exactly once.
async fn expect_once(server: &MatrixMockServer, mock: MockBuilder, answer: Value) {
    mock.respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .expect(1)
        .mount(server.server())
        .await;
}

/// Alice's session on `device`, with [`ROOM`] joined and not encrypted.
async fn alice(server: &MatrixMockServer, store: &std::path::PathBuf) -> SignedIn {
    let session = sign_in_with_password(
        &PasswordCredentials {
            homeserver: &server.uri(),
            username: "alice",
            password: "hunter2",
        },
        "Photon",
        &FakeSecretStore::default(),
        store,
    )
    .await
    .expect("sign in");
    // The mock server's own answer wants another access token.
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/.*/state/m\.room\.encryption"))
        .respond_with(
            ResponseTemplate::new(404)
                .set_body_json(json!({"errcode": "M_NOT_FOUND", "error": "no such state"})),
        )
        .mount(server.server())
        .await;
    session
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn declining_sends_the_decline_as_a_reference_to_the_notification() {
    let dir = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_decline", "DECLINEDEV").await;
    let session = alice(&server, &dir.path().join("store")).await;
    let unknown = decline_call(&session, ROOM, "$ring:example.org").await;
    assert!(
        matches!(unknown, Err(DeclineCallError::UnknownRoom { .. })),
        "{unknown:?}"
    );

    server
        .sync_joined_room(&session.client, room_id!("!call:example.org"))
        .await;
    let decline = Mock::given(method("PUT"))
        .and(path_regex(
            r"/rooms/.*/send/org\.matrix\.msc4310\.rtc\.decline/",
        ))
        .and(body_json(json!({
            "m.relates_to": {"rel_type": "m.reference", "event_id": "$ring:example.org"},
        })));
    expect_once(&server, decline, json!({"event_id": "$declined"})).await;
    decline_call(&session, ROOM, "$ring:example.org")
        .await
        .expect("declined");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_i_start_is_announced_as_a_reference_to_my_membership() {
    let dir = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_announce", "ANNOUNCEDEV").await;
    let session = alice(&server, &dir.path().join("store")).await;
    server
        .sync_joined_room(&session.client, room_id!("!call:example.org"))
        .await;
    let membership = Mock::given(method("GET"))
        .and(path_regex(
            r"/rooms/.*/state/org\.matrix\.msc3401\.call\.member/.*ANNOUNCEDEV_m\.call",
        ))
        .and(query_param("format", "event"));
    let event = json!({"type": "org.matrix.msc3401.call.member", "event_id": "$member"});
    expect_once(&server, membership, event).await;
    // The room has nobody else in it, so it counts as a chat between two.
    let notification = Mock::given(method("PUT"))
        .and(path_regex(
            r"/rooms/.*/send/org\.matrix\.msc4075\.rtc\.notification/",
        ))
        .and(body_partial_json(json!({
            "lifetime": 30_000,
            "notification_type": "ring",
            "m.call.intent": "video",
            "m.mentions": {"room": true},
            "m.relates_to": {"rel_type": "m.reference", "event_id": "$member"},
        })));
    expect_once(&server, notification, json!({"event_id": "$ring"})).await;
    announce_call(&session, ROOM, CallIntent::Video)
        .await
        .expect("announced");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ringing_someone_into_a_call_names_them_and_not_the_room() {
    let dir = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_ring", "RINGDEV").await;
    let session = alice(&server, &dir.path().join("store")).await;
    server
        .sync_joined_room(&session.client, room_id!("!call:example.org"))
        .await;
    let membership = Mock::given(method("GET")).and(path_regex(
        r"/rooms/.*/state/org\.matrix\.msc3401\.call\.member/.*RINGDEV_m\.call",
    ));
    let event = json!({"type": "org.matrix.msc3401.call.member", "event_id": "$member"});
    expect_once(&server, membership, event).await;
    let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = std::sync::Arc::clone(&sent);
    let notification = Mock::given(method("PUT"))
        .and(path_regex(
            r"/rooms/.*/send/org\.matrix\.msc4075\.rtc\.notification/",
        ))
        .and(move |request: &wiremock::Request| {
            let body: serde_json::Value = request.body_json().unwrap();
            kept.lock().unwrap().push(body);
            true
        });
    expect_once(&server, notification, json!({"event_id": "$ring"})).await;
    ring_person(&session, ROOM, "@bob:example.org", CallIntent::Audio)
        .await
        .expect("rung");
    let body = sent.lock().unwrap().pop().expect("a notification");
    let only_bob = json!({"user_ids": ["@bob:example.org"]});
    assert_eq!(body.get("m.mentions"), Some(&only_bob));
    assert_eq!(body.get("notification_type"), Some(&json!("ring")));
    let wrong = ring_person(&session, ROOM, "bob", CallIntent::Audio).await;
    assert!(wrong.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn words_about_a_call_go_to_its_room_as_a_quiet_message() {
    let dir = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_tell", "TELLDEV").await;
    let session = alice(&server, &dir.path().join("store")).await;
    server
        .sync_joined_room(&session.client, room_id!("!call:example.org"))
        .await;
    server.mock_room_state_encryption().plain().mount().await;
    let words = "I am recording this call.";
    let sent = Mock::given(method("PUT"))
        .and(path_regex(r"/rooms/.*/send/m\.room\.message/"))
        .and(body_partial_json(
            json!({"msgtype": "m.notice", "body": words}),
        ));
    expect_once(&server, sent, json!({"event_id": "$told"})).await;
    tell_call(&session, ROOM, words).await.expect("told");
    assert!(tell_call(&session, "nowhere", words).await.is_err());
}
