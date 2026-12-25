#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! A room's addresses: what this account asks the homeserver, and what it sends.

mod homeserver;

use matrix_sdk::ruma::room_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use photon_client::{
    AddressChange, AddressEdit, PasswordCredentials, RoomAddresses, SignedIn, change_addresses,
    room_addresses, sign_in_with_password,
};
use photon_platform::fake::FakeSecretStore;
use serde_json::{Value, json};
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, ResponseTemplate};

const ROOM: &str = "!names:example.org";

struct Alice {
    session: SignedIn,
    server: MatrixMockServer,
    _store: tempfile::TempDir,
}

/// Alice signed in, in [`ROOM`], which names `named` as its addresses.
async fn alice(named: ResponseTemplate) -> Alice {
    let store = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_names", "NAMESDEV").await;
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
    let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
    for (verb, path, answer) in [
        ("GET", r"/state/m\.room\.canonical_alias", named),
        (
            "PUT",
            r"/state/m\.room\.canonical_alias",
            ok(json!({"event_id": "$sent"})),
        ),
        (
            "GET",
            r"/rooms/.*/aliases$",
            ok(json!({"aliases": ["#main:example.org", "#local:example.org"]})),
        ),
        ("GET", r"/directory/list/room/", ok(json!({"visibility": "public"}))),
        ("PUT", r"/directory/list/room/", ok(json!({}))),
        (
            "PUT",
            r"/directory/room/%23taken",
            ResponseTemplate::new(409)
                .set_body_json(json!({"errcode": "M_UNKNOWN", "error": "it exists"})),
        ),
        (
            "PUT",
            r"/directory/room/%23reserved",
            ResponseTemplate::new(403)
                .set_body_json(json!({"errcode": "M_FORBIDDEN", "error": "not that one"})),
        ),
        ("PUT", r"/directory/room/", ok(json!({}))),
        ("DELETE", r"/directory/room/", ok(json!({}))),
    ] {
        Mock::given(method(verb))
            .and(path_regex(path))
            .respond_with(answer)
            .mount(server.server())
            .await;
    }
    let room = JoinedRoomBuilder::new(room_id!("!names:example.org"));
    server.sync_room(&session.client, room).await;
    Alice {
        session,
        server,
        _store: store,
    }
}

fn names() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "alias": "#main:example.org",
        "alt_aliases": ["#other:elsewhere.org"],
    }))
}

fn names_nothing() -> ResponseTemplate {
    ResponseTemplate::new(404)
        .set_body_json(json!({"errcode": "M_NOT_FOUND", "error": "no such state"}))
}

impl Alice {
    async fn change(&self, edit: AddressEdit) -> AddressChange {
        change_addresses(&self.session, ROOM, edit)
            .await
            .expect("the homeserver answers")
    }

    /// What was changed on the server, in order: the method, the end of the path, the body.
    async fn sent(&self) -> Vec<(String, String, Value)> {
        let requests = self.server.server().received_requests().await;
        requests
            .expect("requests are recorded")
            .iter()
            .filter(|request| {
                let path = request.url.path();
                request.method.as_str() != "GET"
                    && (path.contains("/directory/") || path.contains("/state/"))
            })
            .map(|request| {
                let path = request.url.path().trim_end_matches('/');
                (
                    request.method.to_string(),
                    path.rsplit('/').next().unwrap_or_default().to_owned(),
                    serde_json::from_slice(&request.body).unwrap_or_default(),
                )
            })
            .collect()
    }
}

#[tokio::test]
async fn the_rooms_and_the_servers_addresses_are_read_together() {
    let alice = alice(names()).await;
    let read = room_addresses(&alice.session, ROOM).await.expect("they are read");
    assert_eq!(
        read,
        RoomAddresses {
            main: Some("#main:example.org".to_owned()),
            others: vec![
                "#local:example.org".to_owned(),
                "#other:elsewhere.org".to_owned()
            ],
            listed: true,
        }
    );
}

#[tokio::test]
async fn a_room_that_names_no_address_still_has_the_servers() {
    let alice = alice(names_nothing()).await;
    let read = room_addresses(&alice.session, ROOM).await.expect("they are read");
    assert_eq!((read.main, read.others.len()), (None, 2));
}

#[tokio::test]
async fn the_first_address_becomes_the_main_one() {
    let alice = alice(names_nothing()).await;
    let added = alice.change(AddressEdit::Add("#new:example.org".to_owned()));
    assert_eq!(added.await, AddressChange::Made);
    assert_eq!(
        alice.sent().await,
        [
            (
                "PUT".to_owned(),
                "%23new:example.org".to_owned(),
                json!({"room_id": ROOM})
            ),
            (
                "PUT".to_owned(),
                "m.room.canonical_alias".to_owned(),
                json!({"alias": "#new:example.org"})
            ),
        ]
    );
}

#[tokio::test]
async fn a_taken_address_is_not_named_by_the_room() {
    let alice = alice(names()).await;
    let added = alice.change(AddressEdit::Add("#taken:example.org".to_owned()));
    assert_eq!(added.await, AddressChange::Taken);
    assert_eq!(alice.sent().await.len(), 1, "the room names it all the same");
}

#[tokio::test]
async fn what_the_homeserver_does_not_allow_is_told_from_a_failure() {
    let alice = alice(names()).await;
    let added = alice.change(AddressEdit::Add("#reserved:example.org".to_owned()));
    assert_eq!(added.await, AddressChange::Refused);
    assert_eq!(alice.sent().await.len(), 1, "the room names it all the same");
}

#[tokio::test]
async fn removing_the_main_address_keeps_the_others_and_frees_it() {
    let alice = alice(names()).await;
    alice
        .change(AddressEdit::Remove("#main:example.org".to_owned()))
        .await;
    let sent = alice.sent().await;
    assert_eq!(
        sent.first().map(|(_, _, body)| body.clone()),
        Some(json!({"alt_aliases": ["#other:elsewhere.org"]}))
    );
    assert_eq!(sent.last().map(|(verb, ..)| verb.as_str()), Some("DELETE"));
}

#[tokio::test]
async fn an_address_on_another_server_is_only_no_longer_named() {
    let alice = alice(names()).await;
    alice
        .change(AddressEdit::Remove("#other:elsewhere.org".to_owned()))
        .await;
    let sent = alice.sent().await;
    let verbs: Vec<_> = sent.iter().map(|(verb, ..)| verb.as_str()).collect();
    assert_eq!(verbs, ["PUT"]);
}

#[tokio::test]
async fn the_room_is_taken_out_of_the_directory() {
    let alice = alice(names()).await;
    alice.change(AddressEdit::List(false)).await;
    let sent = alice.sent().await;
    assert_eq!(
        sent.first().map(|(_, _, body)| body.clone()),
        Some(json!({"visibility": "private"}))
    );
}
