#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! The rooms a space holds: their order, their names, and what each change sends.

mod homeserver;

use matrix_sdk::ruma::events::AnySyncStateEvent;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use photon_client::{
    PasswordCredentials, SignedIn, SpaceChildEdit, SpaceChildrenError, edit_space_child,
    sign_in_with_password, space_children,
};
use photon_platform::fake::FakeSecretStore;
use serde_json::{Value, json};
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, ResponseTemplate};

const WORK: &str = "!work:example.org";
const TEAM: &str = "!team:example.org";

struct Alice {
    session: SignedIn,
    server: MatrixMockServer,
    _store: tempfile::TempDir,
}

fn state(kind: &str, key: &str, at: u64, content: &Value) -> Raw<AnySyncStateEvent> {
    serde_json::from_value(json!({
        "type": kind,
        "state_key": key,
        "sender": "@alice:example.org",
        "event_id": format!("${kind}-{key}"),
        "origin_server_ts": at,
        "content": content,
    }))
    .unwrap()
}

/// Alice signed in, running the space Work and in Team, which Work holds with others.
async fn alice() -> Alice {
    let store = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_space", "SPACEDEV").await;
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
    let hierarchy = json!({"rooms": [{
        "room_id": "!other:example.org",
        "name": "Other",
        "num_joined_members": 2,
        "world_readable": false,
        "guest_can_join": false,
        "join_rule": "public",
        "children_state": [],
    }]});
    for (verb, path, answer) in [
        ("GET", r"/hierarchy$", hierarchy),
        ("PUT", r"/state/m\.space\.child/", json!({"event_id": "$sent"})),
        ("GET", r"/members$", json!({"chunk": []})),
    ] {
        Mock::given(method(verb))
            .and(path_regex(path))
            .respond_with(ResponseTemplate::new(200).set_body_json(answer))
            .mount(server.server())
            .await;
    }
    let via = json!({"via": ["example.org"]});
    let placed = |order: &str| json!({"via": ["example.org"], "order": order, "suggested": true});
    let me = json!({"membership": "join"});
    let levels = json!({"users": {"@alice:example.org": 100}});
    let work = JoinedRoomBuilder::new(room_id!("!work:example.org"))
        .add_state_event(state(
            "m.room.create",
            "",
            1,
            &json!({"type": "m.space", "room_version": "11"}),
        ))
        .add_state_event(state("m.room.member", "@alice:example.org", 1, &me))
        .add_state_event(state("m.room.power_levels", "", 1, &levels))
        .add_state_event(state("m.space.child", "!other:example.org", 9, &via))
        .add_state_event(state("m.space.child", "!older:example.org", 3, &via))
        .add_state_event(state("m.space.child", TEAM, 5, &placed("b")))
        .add_state_event(state("m.space.child", "!first:example.org", 7, &placed("a")))
        .add_state_event(state("m.space.child", "!gone:example.org", 2, &json!({})));
    let team = JoinedRoomBuilder::new(room_id!("!team:example.org"))
        .add_state_event(state("m.room.member", "@alice:example.org", 1, &me))
        .add_state_event(state("m.room.name", "", 1, &json!({"name": "Team"})));
    server.sync_room(&session.client, work).await;
    server.sync_room(&session.client, team).await;
    Alice {
        session,
        server,
        _store: store,
    }
}

impl Alice {
    /// The children written, as (state key, content).
    async fn written(&self) -> Vec<(String, Value)> {
        let requests = self.server.server().received_requests().await;
        requests
            .expect("requests are recorded")
            .iter()
            .filter(|request| request.method.as_str() == "PUT")
            .filter_map(|request| {
                let (_, key) = request.url.path().split_once("/m.space.child/")?;
                let key = key.replace("%21", "!").replace("%3A", ":");
                Some((key, serde_json::from_slice(&request.body).unwrap()))
            })
            .collect()
    }
}

#[tokio::test]
async fn children_come_in_the_spaces_order_with_the_names_there_are() {
    let alice = alice().await;
    let read = space_children(&alice.session, WORK).await.expect("read");
    let rooms: Vec<_> = read
        .children
        .iter()
        .map(|child| (child.room_id.as_str(), child.name.as_deref(), child.joined))
        .collect();
    assert_eq!(
        rooms,
        [
            ("!first:example.org", None, false),
            (TEAM, Some("Team"), true),
            ("!older:example.org", None, false),
            ("!other:example.org", Some("Other"), false),
        ]
    );
    assert!(read.may_change);
}

#[tokio::test]
async fn a_change_writes_the_child_and_keeps_what_else_it_says() {
    let alice = alice().await;
    let edits = [
        SpaceChildEdit::Order(TEAM.to_owned(), "c".to_owned()),
        SpaceChildEdit::Remove("!older:example.org".to_owned()),
        SpaceChildEdit::Add(TEAM.to_owned()),
    ];
    for edit in &edits {
        let made = edit_space_child(&alice.session, WORK, edit).await;
        made.expect("it is made");
    }
    let written = alice.written().await;
    let [ordered, removed, added] = written.as_slice() else {
        panic!("three writes, not {written:?}");
    };
    let content = json!({"via": ["example.org"], "order": "c", "suggested": true});
    assert_eq!(*ordered, (TEAM.to_owned(), content));
    assert_eq!(removed.1, json!({"via": []}));
    assert_eq!(*added, (TEAM.to_owned(), json!({"via": ["example.org"]})));
}

#[tokio::test]
async fn a_place_no_server_takes_or_for_a_room_not_there_is_not_sent() {
    let alice = alice().await;
    let order = |room: &str, order: &str| SpaceChildEdit::Order(room.to_owned(), order.to_owned());
    let long = "x".repeat(51);
    let refused = edit_space_child(&alice.session, WORK, &order(TEAM, &long)).await;
    assert!(matches!(refused, Err(SpaceChildrenError::InvalidOrder { .. })));
    let refused = edit_space_child(&alice.session, WORK, &order("!gone:example.org", "a")).await;
    assert!(matches!(refused, Err(SpaceChildrenError::NotInSpace { .. })));
    assert!(alice.written().await.is_empty());
}
