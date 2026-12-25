//! Answering an invite: rooms the account does not know are refused before anything is sent.

#![allow(clippy::expect_used)]
#![cfg(not(target_arch = "wasm32"))]

mod homeserver;

use photon_client::{
    InviteError, Invited, Inviter, PasswordCredentials, SignedIn, accept_invite, decline_invite,
    invite_user, inviter, invites_from, sign_in_with_password,
};
use photon_platform::fake::FakeSecretStore;

async fn signed_in(
    store: &std::path::PathBuf,
) -> (matrix_sdk::test_utils::mocks::MatrixMockServer, SignedIn) {
    let server = homeserver::password_homeserver("syt_invite_access", "INVITEDEV").await;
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
    (server, session)
}

#[tokio::test]
async fn accepting_an_unknown_room_is_refused() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (_server, session) = signed_in(&dir.path().join("store")).await;

    let error = accept_invite(&session, "!unknown:example.org")
        .await
        .expect_err("no such room");

    assert!(
        matches!(error, InviteError::UnknownRoom { .. }),
        "{error:?}"
    );
}

#[tokio::test]
async fn declining_a_malformed_room_id_is_refused() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (_server, session) = signed_in(&dir.path().join("store")).await;

    let error = decline_invite(&session, "not a room")
        .await
        .expect_err("bad id");

    assert!(
        matches!(error, InviteError::InvalidRoomId { .. }),
        "{error:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_invite_says_who_sent_it_and_which_rooms_are_shared() {
    use matrix_sdk::ruma::serde::Raw;
    use matrix_sdk::ruma::{room_id, user_id};
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::{InvitedRoomBuilder, JoinedRoomBuilder};
    use serde_json::json;

    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = signed_in(&dir.path().join("store")).await;
    let client = &session.client;
    let bob = user_id!("@bob:example.org");
    let me = client.user_id().expect("signed in").to_owned();
    let shared = room_id!("!shared:example.org");
    let factory = EventFactory::new().room(shared).sender(bob);
    let joined = JoinedRoomBuilder::new(shared).add_state_event(factory.member(bob));
    server.sync_room(client, joined).await;
    let member = |who: &str, content: serde_json::Value| {
        let event = json!({
            "type": "m.room.member",
            "state_key": who,
            "sender": bob,
            "content": content,
        });
        Raw::from_json(serde_json::value::to_raw_value(&event).expect("json"))
    };
    let invite = InvitedRoomBuilder::new(room_id!("!party:example.org"))
        .add_state_event(member(me.as_str(), json!({ "membership": "invite", "reason": "Bring\n cake" })))
        .add_state_event(member(
            bob.as_str(),
            json!({ "membership": "join", "displayname": "Bob" }),
        ));
    server.sync_room(client, invite).await;

    let from = inviter(&session, "!party:example.org")
        .await
        .expect("the invite is read");

    let expected = Inviter {
        user_id: "@bob:example.org".to_owned(),
        name: Some("Bob".to_owned()),
        message: Some("Bring cake".to_owned()),
        shared: vec!["!shared:example.org".to_owned()],
    };
    assert_eq!(from, Some(expected));
    let waiting = invites_from(&session, "@bob:example.org").await;
    assert_eq!(waiting, ["!party:example.org"]);
    let eves = invites_from(&session, "@eve:example.org").await;
    assert!(eves.is_empty());
    let joined = inviter(&session, "!shared:example.org").await;
    assert_eq!(joined.expect("the room is known"), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_is_sent_with_the_invite_and_only_then() {
    use matrix_sdk::ruma::room_id;
    use serde_json::json;
    use wiremock::matchers::{body_json, method, path_regex};
    use wiremock::{Mock, ResponseTemplate};

    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = signed_in(&dir.path().join("store")).await;
    let room = room_id!("!games:example.org");
    server.sync_joined_room(&session.client, room).await;
    let bodies = [
        json!({ "user_id": "@bob:example.org" }),
        json!({ "user_id": "@eve:example.org", "reason": "Join us" }),
    ];
    for body in bodies {
        Mock::given(method("POST"))
            .and(path_regex("/rooms/.*/invite$"))
            .and(body_json(body))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(server.server())
            .await;
    }

    for (who, message) in [("@bob:example.org", None), ("@eve:example.org", Some("Join us"))] {
        let sent = invite_user(&session, room.as_str(), who, message).await;
        assert_eq!(sent.expect("it is taken"), Invited::Sent);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_invite_opened_before_it_is_stored_still_says_who_sent_it() {
    use matrix_sdk::ruma::room_id;
    use matrix_sdk::ruma::serde::Raw;
    use matrix_sdk_test::InvitedRoomBuilder;
    use serde_json::json;

    let dir = tempfile::tempdir().expect("tempdir");
    let (server, session) = signed_in(&dir.path().join("store")).await;
    let party = room_id!("!party:example.org");
    server
        .sync_room(&session.client, InvitedRoomBuilder::new(party))
        .await;

    let invite = json!({
        "type": "m.room.member",
        "state_key": session.client.user_id(),
        "sender": "@bob:example.org",
        "content": { "membership": "invite" },
    });
    let invite = Raw::from_json(serde_json::value::to_raw_value(&invite).expect("json"));
    let stored = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let room = InvitedRoomBuilder::new(party).add_state_event(invite);
        server.sync_room(&session.client, room).await;
    };
    let (from, ()) = tokio::join!(inviter(&session, party.as_str()), stored);
    let from = from.expect("the room is known").expect("someone sent it");
    assert_eq!(from.user_id, "@bob:example.org");
}
