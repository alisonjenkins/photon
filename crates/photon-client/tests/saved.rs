#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! Messages saved for later: what this account reads and sends.

mod homeserver;

use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::PasswordCredentials;
use photon_client::SAVED_TYPE;
use photon_client::SavedError;
use photon_client::SavedRef;
use photon_client::SignedIn;
use photon_client::saved_messages;
use photon_client::set_saved;
use photon_client::sign_in_with_password;
use photon_platform::fake::FakeSecretStore;
use serde_json::{Value, json};
use wiremock::ResponseTemplate;
use wiremock::matchers::{method, path_regex};

const LIST: &str = r"/account_data/com\.alisonjenkins\.photon\.saved_messages$";
const ROOM: &str = "!room:example.org";

struct Alice {
    session: SignedIn,
    server: MatrixMockServer,
    _store: tempfile::TempDir,
}

/// Alice signed in, on a homeserver that answers a read of the list with `answer`.
async fn alice(answer: ResponseTemplate) -> Alice {
    let store = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_saved", "SAVEDDEV").await;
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
    let done = ResponseTemplate::new(200).set_body_json(json!({}));
    for (verb, answer) in [("GET", answer), ("PUT", done)] {
        wiremock::Mock::given(method(verb))
            .and(path_regex(LIST))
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

fn entry(event: &str) -> Value {
    json!({ "room_id": ROOM, "event_id": event })
}

fn holding(events: &[&str]) -> ResponseTemplate {
    let messages: Vec<Value> = events.iter().map(|event| entry(event)).collect();
    ResponseTemplate::new(200).set_body_json(json!({ "messages": messages }))
}

fn id(event: &str) -> SavedRef {
    SavedRef {
        room_id: ROOM.to_owned(),
        event_id: event.to_owned(),
    }
}

impl Alice {
    /// The lists put on the homeserver.
    async fn sent(&self) -> Vec<Value> {
        let requests = self.server.server().received_requests().await;
        requests
            .expect("requests are recorded")
            .iter()
            .filter(|request| {
                request.method.as_str() == "PUT"
                    && request.url.path().ends_with(SAVED_TYPE)
            })
            .map(|request| serde_json::from_slice(&request.body).expect("a JSON body"))
            .collect()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn saving_a_message_sends_its_ids_alone_after_those_saved_before() {
    let alice = alice(holding(&["$old"])).await;
    let saved = set_saved(&alice.session, &id("$new"), true).await;
    assert_eq!(saved.expect("saved"), [id("$new"), id("$old")]);
    assert_eq!(
        alice.sent().await,
        [json!({ "messages": [entry("$old"), entry("$new")] })]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_is_taken_off_and_one_that_is_not_there_sends_nothing() {
    let alice = alice(holding(&["$old", "$new"])).await;
    let left = set_saved(&alice.session, &id("$old"), false).await;
    assert_eq!(left.expect("taken off"), [id("$new")]);
    assert_eq!(alice.sent().await, [json!({ "messages": [entry("$new")] })]);
    let same = set_saved(&alice.session, &id("$other"), false).await;
    assert_eq!(same.expect("nothing to do"), [id("$new"), id("$old")]);
    assert_eq!(alice.sent().await.len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_first_message_is_saved_and_one_of_an_unknown_room_is_listed_without_words() {
    let missing = json!({ "errcode": "M_NOT_FOUND", "error": "none yet" });
    let alice = alice(ResponseTemplate::new(404).set_body_json(missing)).await;
    let saved = set_saved(&alice.session, &id("$first"), true).await;
    assert_eq!(saved.expect("saved"), [id("$first")]);

    let alice = self::alice(holding(&["$first"])).await;
    let listed = saved_messages(&alice.session).await.expect("listed");
    let [message] = listed.as_slice() else {
        panic!("one message is saved, not {}", listed.len());
    };
    assert_eq!(message.id, id("$first"));
    assert_eq!((&message.room_name, &message.said), (&None, &None));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_list_that_does_not_read_is_left_alone() {
    let odd = ResponseTemplate::new(200).set_body_json(json!({ "messages": "none" }));
    let alice = alice(odd).await;
    let failed = set_saved(&alice.session, &id("$new"), true).await;
    assert!(matches!(failed, Err(SavedError::Unreadable(_))), "{failed:?}");
    assert!(alice.sent().await.is_empty());
}
