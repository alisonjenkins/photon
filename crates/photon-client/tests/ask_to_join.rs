#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! Asking to join a room and taking the request back: what this account sends.

mod homeserver;

use matrix_sdk::RoomState;
use matrix_sdk::ruma::room_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use photon_client::{
    JoinError, PasswordCredentials, SignedIn, ask_to_join, sign_in_with_password,
    take_back_request,
};
use photon_platform::fake::FakeSecretStore;
use serde_json::{Value, json};
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, ResponseTemplate};

const ROOM: &str = "!club:example.org";
const ALIAS: &str = "#club:example.org";

struct Alice {
    session: SignedIn,
    server: MatrixMockServer,
    _store: tempfile::TempDir,
}

/// Alice signed in, on a homeserver that answers a request to join with `answer`.
async fn alice(answer: ResponseTemplate) -> Alice {
    let store = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_knock", "KNOCKDEV").await;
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
    for (path, answer) in [
        (r"/knock/", answer),
        (
            r"/rooms/.*/leave$",
            ResponseTemplate::new(200).set_body_json(json!({})),
        ),
    ] {
        Mock::given(method("POST"))
            .and(path_regex(path))
            .respond_with(answer)
            .mount(server.server())
            .await;
    }
    Alice {
        session,
        server,
        _store: store,
    }
}

fn taken() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"room_id": ROOM}))
}

impl Alice {
    /// The bodies of what was posted to a path with `part` in it.
    async fn sent(&self, part: &str) -> Vec<Value> {
        let requests = self.server.server().received_requests().await;
        requests
            .expect("requests are recorded")
            .iter()
            .filter(|request| request.url.path().contains(part))
            .map(|request| serde_json::from_slice(&request.body).unwrap_or_default())
            .collect()
    }

    fn state(&self) -> Option<RoomState> {
        let room = self.session.client.get_room(room_id!("!club:example.org"));
        room.map(|room| room.state())
    }
}

#[tokio::test]
async fn a_request_carries_its_reason_and_is_taken_back() {
    let alice = alice(taken()).await;
    let via = ["other.org".to_owned()];
    ask_to_join(&alice.session, ALIAS, &via, Some("I play chess".to_owned()))
        .await
        .expect("it is sent");
    assert_eq!(alice.sent("/knock/").await, [json!({"reason": "I play chess"})]);
    assert_eq!(alice.state(), Some(RoomState::Knocked));

    take_back_request(&alice.session, ROOM)
        .await
        .expect("it is taken back");
    assert_eq!(alice.sent("/leave").await.len(), 1);
}

#[tokio::test]
async fn a_room_joined_meanwhile_is_not_left_by_taking_the_request_back() {
    let alice = alice(taken()).await;
    let joined = JoinedRoomBuilder::new(room_id!("!club:example.org"));
    alice.server.sync_room(&alice.session.client, joined).await;
    take_back_request(&alice.session, ROOM)
        .await
        .expect("there is nothing to take back");
    assert!(alice.sent("/leave").await.is_empty());
    assert_eq!(alice.state(), Some(RoomState::Joined));
}

#[tokio::test]
async fn a_room_that_takes_no_requests_says_so() {
    let refused = ResponseTemplate::new(403)
        .set_body_json(json!({"errcode": "M_FORBIDDEN", "error": "not here"}));
    let alice = alice(refused).await;
    let asked = ask_to_join(&alice.session, ALIAS, &[], None).await;
    assert!(matches!(asked, Err(JoinError::NotInvited)));
}
