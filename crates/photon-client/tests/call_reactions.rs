#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! Raised hands and emoji in a call: as sync delivers them, as the homeserver lists them, and as
//! this account sends them, in the events Element Call uses.

mod homeserver;

use std::time::Duration;

use matrix_sdk::ruma::events::AnySyncStateEvent;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use photon_client::CallReaction;
use photon_client::CallReactionWatch;
use photon_client::PasswordCredentials;
use photon_client::SignedIn;
use photon_client::lower_hand;
use photon_client::raise_hand;
use photon_client::raised_hands;
use photon_client::react_in_call;
use photon_client::sign_in_with_password;
use photon_platform::fake::FakeSecretStore;
use serde_json::{Value, json};
use wiremock::matchers::{body_json, method, path_regex};
use wiremock::{Mock, MockBuilder, ResponseTemplate};

const ROOM: &str = "!call:example.org";
const ANA: &str = "@ana:example.org";
const BOB: &str = "@bob:example.org";
const HAND: &str = "\u{1f590}\u{fe0f}";

fn now_ms() -> u64 {
    matrix_sdk::ruma::MilliSecondsSinceUnixEpoch::now()
        .get()
        .into()
}

fn raw<T>(event: &Value) -> Raw<T> {
    Raw::from_json(serde_json::value::to_raw_value(event).unwrap())
}

/// `sender`'s call membership, whose event id is `event_id`.
fn membership(sender: &str, event_id: &str) -> Value {
    json!({
        "type": "org.matrix.msc3401.call.member",
        "state_key": format!("_{sender}_DEVICE_m.call"),
        "sender": sender,
        "event_id": event_id,
        "origin_server_ts": now_ms(),
        "content": {
            "application": "m.call",
            "call_id": "",
            "scope": "m.room",
            "device_id": "DEVICE",
            "expires": 14_400_000,
            "focus_active": {"type": "livekit", "focus_selection": "oldest_membership"},
            "foci_preferred": [],
        },
    })
}

/// `user` being joined to the room itself.
fn in_room(user: &str) -> Raw<AnySyncStateEvent> {
    raw(&json!({
        "type": "m.room.member",
        "state_key": user,
        "sender": user,
        "event_id": format!("$join-{user}"),
        "origin_server_ts": 1,
        "content": {"membership": "join"},
    }))
}

fn hand(sender: &str, on: &str) -> Value {
    json!({
        "type": "m.reaction",
        "sender": sender,
        "event_id": "$hand",
        "origin_server_ts": 5,
        "content": {"m.relates_to": {
            "rel_type": "m.annotation", "event_id": on, "key": HAND,
        }},
    })
}

fn emoji(sender: &str, on: &str, sent: u64) -> Value {
    json!({
        "type": "io.element.call.reaction",
        "sender": sender,
        "event_id": "$emoji",
        "origin_server_ts": sent,
        "content": {
            "m.relates_to": {"rel_type": "m.reference", "event_id": on},
            "emoji": "\u{1f389}\u{1f44d}",
            "name": "party",
        },
    })
}

/// What one sync of `events` leads to in a room where Ana (`$ana`) and Bob (`$bob`) are in the
/// call, without the memberships it reports.
async fn heard(events: &[Value]) -> Vec<CallReaction> {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let mut watch = CallReactionWatch::start(&client);
    let mut room = JoinedRoomBuilder::new(room_id!("!call:example.org"))
        .add_state_event(in_room(ANA))
        .add_state_event(in_room(BOB))
        .add_state_event(raw::<AnySyncStateEvent>(&membership(ANA, "$ana")))
        .add_state_event(raw::<AnySyncStateEvent>(&membership(BOB, "$bob")));
    for event in events {
        room = room.add_timeline_event(raw::<AnySyncTimelineEvent>(event));
    }
    server.sync_room(&client, room).await;
    std::iter::from_fn(|| watch.try_next())
        .filter(|heard| !matches!(heard, CallReaction::Memberships { .. }))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hand_on_ones_own_membership_goes_up() {
    let up = heard(&[hand(ANA, "$ana")]).await;
    let [CallReaction::Hand { room_id, hand }] = up.as_slice() else {
        panic!("{up:?}");
    };
    assert_eq!(room_id, ROOM);
    assert_eq!((hand.user_id.as_str(), hand.raised_ms), (ANA, 5));
    assert_eq!((hand.event_id.as_str(), hand.membership.as_str()), ("$hand", "$ana"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nobody_raises_another_persons_hand_or_reacts_as_them() {
    let sent = now_ms();
    let events = [
        hand(ANA, "$bob"),
        hand(ANA, "$message"),
        emoji(ANA, "$bob", sent),
    ];
    assert_eq!(heard(&events).await, []);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fresh_emoji_is_heard_and_an_old_one_is_not() {
    let fresh = heard(&[emoji(BOB, "$bob", now_ms())]).await;
    assert_eq!(
        fresh,
        [CallReaction::Emoji {
            room_id: ROOM.to_owned(),
            user_id: BOB.to_owned(),
            emoji: "\u{1f389}".to_owned(),
        }]
    );
    let old = now_ms().saturating_sub(120_000);
    assert_eq!(heard(&[emoji(BOB, "$bob", old)]).await, []);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_redaction_is_heard_from_old_rooms_and_new_ones() {
    for redaction in [
        json!({"redacts": "$hand", "content": {}}),
        json!({"content": {"redacts": "$hand"}}),
    ] {
        let mut event = json!({
            "type": "m.room.redaction",
            "sender": ANA,
            "event_id": "$redaction",
            "origin_server_ts": now_ms(),
        });
        let fields = redaction.as_object().unwrap().clone();
        event.as_object_mut().unwrap().extend(fields);
        assert_eq!(
            heard(&[event]).await,
            [CallReaction::Redacted {
                room_id: ROOM.to_owned(),
                event_id: "$hand".to_owned(),
            }]
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn someone_who_leaves_is_gone_from_the_memberships() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let mut watch = CallReactionWatch::start(&client);
    let room = || JoinedRoomBuilder::new(room_id!("!call:example.org"))
        .add_state_event(in_room(ANA))
        .add_state_event(in_room(BOB));
    // Read beside the sync, so not there yet when that is over.
    let mut until = async |wanted: CallReaction| {
        let told = async {
            while watch.try_next().as_ref() != Some(&wanted) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(5), told)
            .await
            .expect("the memberships are told");
    };
    let memberships = |ids: &[&str]| CallReaction::Memberships {
        room_id: ROOM.to_owned(),
        memberships: ids.iter().map(|id| (*id).to_owned()).collect(),
    };
    let ana = room().add_timeline_event(raw::<AnySyncTimelineEvent>(&membership(ANA, "$ana")));
    server.sync_room(&client, ana).await;
    until(memberships(&["$ana"])).await;

    let mut left = membership(ANA, "$left");
    let fields = left.as_object_mut().expect("an event has fields");
    fields.insert("content".to_owned(), json!({}));
    let left = room().add_timeline_event(raw::<AnySyncTimelineEvent>(&left));
    server.sync_room(&client, left).await;
    until(memberships(&[])).await;
}

/// Mount an answer to one kind of request, wanted exactly once.
async fn expect_once(server: &MatrixMockServer, mock: MockBuilder, answer: Value) {
    mock.respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .expect(1)
        .mount(server.server())
        .await;
}

/// Alice's session, with [`ROOM`] joined, not encrypted, and her membership `$member` in it.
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
    Mock::given(method("GET"))
        .and(path_regex(
            r"/rooms/.*/state/org\.matrix\.msc3401\.call\.member/",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"type": "org.matrix.msc3401.call.member", "event_id": "$member"}),
        ))
        .mount(server.server())
        .await;
    server
        .sync_joined_room(&session.client, room_id!("!call:example.org"))
        .await;
    session
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn my_hand_is_a_reaction_to_my_membership_and_lowering_it_takes_that_back() {
    let dir = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_hand", "HANDDEV").await;
    let session = alice(&server, &dir.path().join("store")).await;
    let reaction = Mock::given(method("PUT"))
        .and(path_regex(r"/rooms/.*/send/m\.reaction/"))
        .and(body_json(json!({"m.relates_to": {
            "rel_type": "m.annotation", "event_id": "$member", "key": HAND,
        }})));
    expect_once(&server, reaction, json!({"event_id": "$hand"})).await;
    let hand = raise_hand(&session, ROOM).await.expect("raised");
    assert_eq!((hand.event_id.as_str(), hand.membership.as_str()), ("$hand", "$member"));

    let taken_back = Mock::given(method("PUT")).and(path_regex(r"/rooms/.*/redact/.*hand/"));
    expect_once(&server, taken_back, json!({"event_id": "$redaction"})).await;
    lower_hand(&session, ROOM, "$hand").await.expect("lowered");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn my_emoji_refers_to_my_membership_and_names_itself() {
    let dir = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_emoji", "EMOJIDEV").await;
    let session = alice(&server, &dir.path().join("store")).await;
    let sent = Mock::given(method("PUT"))
        .and(path_regex(r"/rooms/.*/send/io\.element\.call\.reaction/"))
        .and(body_json(json!({
            "m.relates_to": {"rel_type": "m.reference", "event_id": "$member"},
            "emoji": "\u{1f389}",
            "name": "party",
        })));
    expect_once(&server, sent, json!({"event_id": "$emoji"})).await;
    react_in_call(&session, ROOM, "\u{1f389}", "party")
        .await
        .expect("sent");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_hands_already_up_are_those_their_owners_raised() {
    let dir = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_hands", "HANDSDEV").await;
    let session = alice(&server, &dir.path().join("store")).await;
    let room = JoinedRoomBuilder::new(room_id!("!call:example.org"))
        .add_state_event(in_room(ANA))
        .add_state_event(in_room(BOB))
        .add_state_event(raw::<AnySyncStateEvent>(&membership(ANA, "$ana")))
        .add_state_event(raw::<AnySyncStateEvent>(&membership(BOB, "$bob")));
    server.sync_room(&session.client, room).await;
    for (on, related) in [("ana", hand(ANA, "$ana")), ("bob", hand(ANA, "$bob"))] {
        let asked = Mock::given(method("GET")).and(path_regex(format!(
            r"/rooms/.*/relations/.*{on}/m\.annotation/m\.reaction"
        )));
        expect_once(&server, asked, json!({"chunk": [related]})).await;
    }
    let up = raised_hands(&session, ROOM).await.expect("looked up");
    let users: Vec<_> = up.iter().map(|hand| hand.user_id.as_str()).collect();
    assert_eq!(users, [ANA], "Bob did not raise his own");
}
