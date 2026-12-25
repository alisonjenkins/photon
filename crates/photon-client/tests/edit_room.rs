#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! Changing who gets into a room and what its roles may do: what this account sends.

mod homeserver;

use matrix_sdk::ruma::room_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_api::keeping::KeepFor;
use photon_api::keeping::Keeping;
use photon_api::room_access::{JoinChoice, WhoReads};
use photon_api::room_rules::RoomAction;
use photon_client::{
    EditRoomError, PasswordCredentials, RoomEdit, SignedIn, edit_room, room_details,
    sign_in_with_password,
};
use photon_platform::fake::FakeSecretStore;
use serde_json::{Value, json};
use wiremock::ResponseTemplate;
use wiremock::matchers::{method, path_regex};

type Raw = matrix_sdk::ruma::serde::Raw<matrix_sdk::ruma::events::AnySyncStateEvent>;

const ROOM: &str = "!edits:example.org";

struct Alice {
    session: SignedIn,
    server: MatrixMockServer,
    _store: tempfile::TempDir,
}

/// Alice signed in, an admin of [`ROOM`], where Bob is a moderator and a topic needs 80.
async fn alice() -> Alice {
    let store = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_edits", "EDITSDEV").await;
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
    wiremock::Mock::given(method("PUT"))
        .and(path_regex(r"/rooms/.*/state/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"event_id": "$sent"})))
        .mount(server.server())
        .await;
    let me = session.client.user_id().unwrap().to_owned();
    let levels = json!({
        "type": "m.room.power_levels",
        "state_key": "",
        "sender": me,
        "event_id": "$levels",
        "origin_server_ts": 1,
        "content": {
            "users": { me.as_str(): 100, "@bob:example.org": 50 },
            "events": { "m.room.topic": 80 },
        },
    });
    let factory = EventFactory::new().room(room_id!("!edits:example.org"));
    let room = JoinedRoomBuilder::new(room_id!("!edits:example.org"))
        .add_state_event(factory.create(&me, matrix_sdk::ruma::RoomVersionId::V11))
        .add_state_event(serde_json::from_value::<Raw>(levels).unwrap());
    server.sync_room(&session.client, room).await;
    Alice {
        session,
        server,
        _store: store,
    }
}

impl Alice {
    async fn make(&self, edit: RoomEdit) {
        edit_room(&self.session, ROOM, edit)
            .await
            .expect("it is taken");
    }

    /// The state sent: each event's type and content.
    async fn sent(&self) -> Vec<(String, Value)> {
        self.server
            .server()
            .received_requests()
            .await
            .expect("requests are recorded")
            .iter()
            .filter_map(|request| {
                let (_, state) = request.url.path().split_once("/state/")?;
                let kind = state.trim_end_matches('/').to_owned();
                (request.method.as_str() == "PUT")
                    .then(|| (kind, serde_json::from_slice(&request.body).unwrap()))
            })
            .collect()
    }
}

#[tokio::test]
async fn who_may_join_and_read_is_sent_as_matrixs_own_rules() {
    let alice = alice().await;
    alice.make(RoomEdit::Joins(JoinChoice::Asking)).await;
    alice.make(RoomEdit::Reads(WhoReads::SinceJoined)).await;
    assert_eq!(
        alice.sent().await,
        [
            (
                "m.room.join_rules".to_owned(),
                json!({"join_rule": "knock"})
            ),
            (
                "m.room.history_visibility".to_owned(),
                json!({"history_visibility": "joined"})
            ),
        ]
    );
}

#[tokio::test]
async fn changing_what_a_role_may_do_keeps_everyones_power() {
    let alice = alice().await;
    let before = room_details(&alice.session, ROOM, None)
        .await
        .expect("the room is known");
    assert!(before.may.rules);
    assert_eq!(before.levels.own, 100);
    assert!(before.levels.needed.contains(&(RoomAction::ChangeAbout, 80)));

    alice.make(RoomEdit::Needs(RoomAction::Invite, 50)).await;
    let sent = alice.sent().await;
    let [(kind, content)] = sent.as_slice() else {
        panic!("one event is sent, not {sent:?}");
    };
    assert_eq!(kind, "m.room.power_levels");
    let read = |path| content.pointer(path);
    assert_eq!(read("/invite"), Some(&json!(50)));
    assert_eq!(read("/users/@bob:example.org"), Some(&json!(50)));
    let own = format!("/users/{}", alice.session.client.user_id().unwrap());
    assert_eq!(content.pointer(&own), Some(&json!(100)));
    assert_eq!(read("/events/m.room.topic"), Some(&json!(80)));
}

#[tokio::test]
async fn a_level_matrix_cannot_carry_is_refused_unsent() {
    let alice = alice().await;
    let edit = RoomEdit::Needs(RoomAction::Ban, i64::MAX);
    let refused = edit_room(&alice.session, ROOM, edit).await;
    assert!(matches!(refused, Err(EditRoomError::InvalidLevel { .. })));
    assert!(alice.sent().await.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn how_long_messages_last_is_known_once_the_homeserver_says_it_does_that() {
    let alice = alice().await;
    let month = KeepFor::Month.age().expect("an age");
    wiremock::Mock::given(method("GET"))
        .and(path_regex("/retention/configuration$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "policies": { "*": { "max_lifetime": month.as_millis() } },
            "limits": {},
        })))
        .mount(alice.server.server())
        .await;
    let week = KeepFor::Week.age().expect("an age");
    wiremock::Mock::given(method("GET"))
        .and(path_regex("/state/m.room.retention/$"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "max_lifetime": week.as_millis() })),
        )
        .up_to_n_times(1)
        .mount(alice.server.server())
        .await;
    wiremock::Mock::given(method("GET"))
        .and(path_regex("/state/m.room.retention/$"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({ "errcode": "M_NOT_FOUND" })))
        .mount(alice.server.server())
        .await;
    let first = room_details(&alice.session, ROOM, None).await.expect("known");
    assert_eq!(first.access.keeps, None, "opening waited for the homeserver");
    let next = async |known| {
        let next = room_details(&alice.session, ROOM, Some(known));
        let next = tokio::time::timeout(std::time::Duration::from_secs(20), next).await;
        next.expect("it changes").expect("known")
    };
    let second = next(first).await;
    let keeping = |asked, real| Some(Keeping { asked, real: Some(real) });
    assert_eq!(second.access.keeps, keeping(Some(week), week));
    assert!(second.may.keeps);
    // Without a rule of the room's own, the homeserver's usual one holds.
    let third = next(second).await;
    assert_eq!(third.access.keeps, keeping(None, month));
}

#[tokio::test]
async fn how_long_messages_last_is_sent_as_matrixs_own_rule() {
    let alice = alice().await;
    alice.make(RoomEdit::Keeps(KeepFor::Day)).await;
    alice.make(RoomEdit::Keeps(KeepFor::Always)).await;
    let rule = |content| ("m.room.retention".to_owned(), content);
    assert_eq!(
        alice.sent().await,
        [rule(json!({ "max_lifetime": 86_400_000 })), rule(json!({}))]
    );
}
