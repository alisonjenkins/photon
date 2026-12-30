#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! The stage of a call: what this account reads of it from the homeserver, and what it sends.

mod homeserver;

use std::collections::BTreeSet;

use futures_channel::mpsc::unbounded;
use futures_util::StreamExt as _;
use matrix_sdk::ruma::RoomVersionId;
use matrix_sdk::ruma::events::AnySyncStateEvent;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::user_id;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::{
    CallStage, PasswordCredentials, follow_call_stage, set_call_stage, sign_in_with_password,
};
use photon_platform::fake::FakeSecretStore;
use serde_json::{Value, json};
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, ResponseTemplate};

const ROOM: &str = "!stage:example.org";
const STAGE: &str = r"/rooms/.*/state/.*call\.stage";
const HOST: &str = "@host:example.org";
const BOB: &str = "@bob:example.org";

fn state<T>(kind: &str, content: &Value) -> Raw<T> {
    let event = json!({
        "type": kind,
        "state_key": "",
        "event_id": format!("${}", kind.replace('.', "-")),
        "sender": HOST,
        "origin_server_ts": 1,
        "content": content,
    });
    Raw::from_json(serde_json::value::to_raw_value(&event).unwrap())
}

fn people(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[tokio::test]
async fn the_stage_is_read_from_the_homeserver_and_again_after_a_change() {
    let store = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_stage", "STAGEDEV").await;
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
    // No stage at first; then one, as another client set it.
    Mock::given(method("GET"))
        .and(path_regex(STAGE))
        .respond_with(
            ResponseTemplate::new(404)
                .set_body_json(json!({"errcode": "M_NOT_FOUND", "error": "no such state"})),
        )
        .up_to_n_times(1)
        .mount(server.server())
        .await;
    let on = json!({"on": true, "speakers": [BOB]});
    Mock::given(method("GET"))
        .and(path_regex(STAGE))
        .respond_with(ResponseTemplate::new(200).set_body_json(&on))
        .mount(server.server())
        .await;
    Mock::given(method("PUT"))
        .and(path_regex(STAGE))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"event_id": "$sent"})))
        .expect(1)
        .mount(server.server())
        .await;
    let powers = json!({"users": {HOST: 100}});
    let room = || JoinedRoomBuilder::new(room_id!("!stage:example.org"));
    // The levels of a room count only beside the event that made it.
    let factory = EventFactory::new().room(room_id!("!stage:example.org"));
    let made = factory.create(user_id!("@host:example.org"), RoomVersionId::V11);
    let levels = state::<AnySyncStateEvent>("m.room.power_levels", &powers);
    server
        .sync_room(
            &session.client,
            room().add_state_event(made).add_state_event(levels),
        )
        .await;

    let (tell, mut told) = unbounded();
    let follows = follow_call_stage(&session, ROOM, tell);
    let hears = async {
        let first = told.next().await.expect("the stage as it is");
        assert_eq!((first.on, first.hosts), (false, people(&[HOST])));

        let kind = photon_matrixrtc::namespace::extension_name("call.stage");
        let change = state::<AnySyncTimelineEvent>(&kind, &on);
        server
            .sync_room(&session.client, room().add_timeline_event(change))
            .await;
        let changed = told.next().await.expect("the change");
        let stage = CallStage {
            on: true,
            invited: people(&[BOB]),
            hosts: people(&[HOST]),
        };
        assert_eq!(changed, stage);
        drop(told);
    };
    tokio::select! {
        ended = follows => panic!("it stopped following: {ended:?}"),
        () = hears => {}
    }

    set_call_stage(&session, ROOM, Some(people(&[BOB, HOST])))
        .await
        .expect("sent");
    let sent = server.server().received_requests().await.unwrap();
    let body: Value = sent
        .iter()
        .find(|request| {
            request.method.as_str() == "PUT" && request.url.path().ends_with("call.stage/")
        })
        .and_then(|request| request.body_json().ok())
        .expect("the change that was sent");
    assert_eq!(body, json!({"on": true, "speakers": [BOB, HOST]}));
}
