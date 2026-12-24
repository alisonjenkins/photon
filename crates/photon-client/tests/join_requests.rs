#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! People who ask to join a room: what an open panel reads, and that it follows them. And
//! those who were invited and have not answered.

mod homeserver;

use std::time::Duration;

use matrix_sdk::ruma::events::AnySyncStateEvent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{RoomVersionId, room_id, user_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::{
    JoinRequest, PasswordCredentials, SignedIn, invited_members, room_details,
    sign_in_with_password,
};
use photon_platform::fake::FakeSecretStore;
use serde_json::{Value, json};
use tokio::time::timeout;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, ResponseTemplate};

const ROOM: &str = "!club:example.org";

struct Alice {
    session: SignedIn,
    server: MatrixMockServer,
    _store: tempfile::TempDir,
}

fn state(kind: &str, key: &str, sender: &str, content: &Value) -> Raw<AnySyncStateEvent> {
    serde_json::from_value(json!({
        "type": kind,
        "state_key": key,
        "sender": sender,
        "event_id": format!("${kind}-{}", key.trim_start_matches('@')),
        "origin_server_ts": 1,
        "content": content,
    }))
    .unwrap()
}

/// Alice signed in, in [`ROOM`], which takes requests, with this power there.
async fn alice(level: i64) -> Alice {
    let store = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_asked", "ASKEDDEV").await;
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
    Mock::given(method("GET"))
        .and(path_regex(r"/rooms/.*/members$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"chunk": []})))
        .mount(server.server())
        .await;
    let creator = user_id!("@bob:example.org");
    let factory = EventFactory::new().room(room_id!("!club:example.org"));
    let levels = json!({
        "users": {"@alice:example.org": level, "@bob:example.org": 100},
        "invite": 50,
    });
    let rule = json!({"join_rule": "knock"});
    let room = JoinedRoomBuilder::new(room_id!("!club:example.org"))
        .add_state_event(factory.create(creator, RoomVersionId::V11))
        .add_state_event(state("m.room.power_levels", "", creator.as_str(), &levels))
        .add_state_event(state("m.room.join_rules", "", creator.as_str(), &rule));
    server.sync_room(&session.client, room).await;
    Alice {
        session,
        server,
        _store: store,
    }
}

impl Alice {
    /// Carol's membership is `membership` now.
    async fn carol_is(&self, membership: &str) {
        let content = json!({
            "membership": membership,
            "displayname": "Carol",
            "reason": "I play chess",
        });
        let carol = "@carol:example.org";
        let event = state("m.room.member", carol, carol, &content);
        let room = JoinedRoomBuilder::new(room_id!("!club:example.org")).add_state_event(event);
        self.server.sync_room(&self.session.client, room).await;
    }
}

#[tokio::test]
async fn an_open_panel_follows_who_asks() {
    let alice = alice(50).await;
    let before = room_details(&alice.session, ROOM, None).await.unwrap();
    assert!(before.requests.is_empty() && before.may_refuse && before.may_invite);

    let follow = room_details(&alice.session, ROOM, Some(before));
    let (now, ()) = tokio::join!(timeout(Duration::from_secs(10), follow), async {
        tokio::task::yield_now().await;
        alice.carol_is("knock").await;
    });
    let now = now.expect("the request reaches the panel").unwrap();
    let carol = JoinRequest {
        user_id: "@carol:example.org".to_owned(),
        display_name: Some("Carol".to_owned()),
        avatar: None,
        reason: Some("I play chess".to_owned()),
    };
    assert_eq!(now.requests, [carol]);

    alice.carol_is("leave").await;
    let after = room_details(&alice.session, ROOM, None).await.unwrap();
    assert!(after.requests.is_empty());
}

#[tokio::test]
async fn an_account_that_cannot_answer_is_shown_nobody() {
    let alice = alice(0).await;
    alice.carol_is("knock").await;
    let read = room_details(&alice.session, ROOM, None).await.unwrap();
    assert!(read.requests.is_empty() && !read.may_refuse && !read.may_invite);
}

#[tokio::test]
async fn the_invited_are_read_until_they_answer() {
    let alice = alice(0).await;
    for (membership, listed) in [
        ("knock", false),
        ("invite", true),
        ("join", false),
        ("invite", true),
        ("leave", false),
    ] {
        alice.carol_is(membership).await;
        let invited = invited_members(&alice.session, ROOM).await.unwrap();
        let names: Vec<_> = invited
            .iter()
            .filter_map(|person| person.display_name.as_deref())
            .collect();
        let expected: &[&str] = if listed { &["Carol"] } else { &[] };
        assert_eq!(names, expected, "after {membership}");
    }
}
