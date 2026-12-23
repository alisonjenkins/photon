//! Choosing how a room notifies: which push rules reach the homeserver, and that waiting on a
//! room's details ends when another client changes them.

#![allow(clippy::expect_used)]
#![cfg(not(target_arch = "wasm32"))]

mod homeserver;

use std::time::Duration;

use matrix_sdk::ruma::push::{
    EventMatchConditionData, NewConditionalPushRule, NewPushRule, NewSimplePushRule, PushCondition,
    Ruleset,
};
use matrix_sdk::ruma::{RoomId, room_id, user_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::event_factory::EventFactory;
use photon_api::room_notify::NotifyMode;
use photon_client::{
    PasswordCredentials, SetRoomNotifyError, SignedIn, room_details, set_room_notify,
    sign_in_with_password,
};
use photon_platform::fake::FakeSecretStore;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, ResponseTemplate};

fn room() -> &'static RoomId {
    room_id!("!room:example.org")
}

async fn in_a_room(store: &std::path::PathBuf) -> (MatrixMockServer, SignedIn) {
    let server = homeserver::password_homeserver("syt_notify_access", "NOTIFYDEV").await;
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
    server.sync_joined_room(&session.client, room()).await;
    (server, session)
}

/// The homeserver tells the client the account's push rules, among them `rule` for the room.
async fn sync_rules(server: &MatrixMockServer, session: &SignedIn, rule: Option<NewPushRule>) {
    let mut rules = Ruleset::server_default(user_id!("@alice:example.org"));
    if let Some(rule) = rule {
        rules.insert(rule, None, None).expect("a valid rule");
    }
    server
        .mock_sync()
        .ok_and_run(&session.client, |builder| {
            builder.add_global_account_data(EventFactory::new().push_rules(rules));
        })
        .await;
}

/// Take one `verb` of the room's rule that mutes it.
async fn take_mute_rule(server: &MatrixMockServer, verb: &str) {
    Mock::given(method(verb))
        .and(path_regex("/pushrules/global/override/.*room.*example.org$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
        .expect(1)
        .mount(server.server())
        .await;
}

async fn chosen(session: &SignedIn) -> Option<NotifyMode> {
    let details = room_details(session, room().as_str(), None).await;
    details.expect("the room is known").notify.chosen
}

#[tokio::test]
async fn a_choice_sets_the_rooms_push_rule_and_the_default_deletes_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = in_a_room(&dir.path().join("store")).await;
    let id = room().as_str();
    assert_eq!(chosen(&session).await, None);

    take_mute_rule(&server, "PUT").await;
    set_room_notify(&session, id, Some(NotifyMode::Mute))
        .await
        .expect("the rule is taken");
    let mute = NewConditionalPushRule::new(
        id.to_owned(),
        vec![PushCondition::EventMatch(EventMatchConditionData::new(
            "room_id".to_owned(),
            id.to_owned(),
        ))],
        Vec::new(),
    );
    sync_rules(&server, &session, Some(NewPushRule::Override(mute))).await;
    assert_eq!(chosen(&session).await, Some(NotifyMode::Mute));

    take_mute_rule(&server, "DELETE").await;
    set_room_notify(&session, id, None)
        .await
        .expect("the rule is deleted");
    sync_rules(&server, &session, None).await;
    assert_eq!(chosen(&session).await, None);
}

#[tokio::test]
async fn a_refused_rule_is_an_error_and_changes_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    // No rule is mounted, so the homeserver answers 404.
    let (_server, session) = in_a_room(&dir.path().join("store")).await;

    let error = set_room_notify(&session, room().as_str(), Some(NotifyMode::Mute))
        .await
        .expect_err("refused");
    assert!(matches!(error, SetRoomNotifyError::Request(_)), "{error:?}");
    assert_eq!(chosen(&session).await, None);

    let error = set_room_notify(&session, "!unknown:example.org", None)
        .await
        .expect_err("no such room");
    assert!(
        matches!(error, SetRoomNotifyError::UnknownRoom { .. }),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_choice_made_on_another_client_ends_the_wait_for_a_change() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = in_a_room(&dir.path().join("store")).await;
    let id = room().as_str();
    let known = room_details(&session, id, None).await.expect("known");
    let next = room_details(&session, id, Some(known));

    let sync = async {
        // Let the wait start first.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let mentions_only = NewSimplePushRule::new(room().to_owned(), Vec::new());
        sync_rules(&server, &session, Some(NewPushRule::Room(mentions_only))).await;
    };
    let (next, ()) = tokio::join!(tokio::time::timeout(Duration::from_secs(10), next), sync);
    let details = next.expect("the wait ends").expect("known");
    assert_eq!(details.notify.chosen, Some(NotifyMode::Mentions));
}
