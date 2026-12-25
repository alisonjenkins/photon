#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! The friends this account keeps: what it reads and sends.

mod homeserver;

use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::{
    FriendsError, PasswordCredentials, SignedIn, friends, set_friend, sign_in_with_password,
};
use photon_platform::fake::FakeSecretStore;
use serde_json::{Value, json};
use wiremock::ResponseTemplate;
use wiremock::matchers::{method, path_regex};

const LIST: &str = r"/account_data/com\.alisonjenkins\.photon\.friends$";
const BOB: &str = "@bob:example.org";
const EVE: &str = "@eve:example.org";

struct Alice {
    session: SignedIn,
    server: MatrixMockServer,
    _store: tempfile::TempDir,
}

/// Alice signed in, on a homeserver that answers a read of the list with `answer`.
async fn alice(answer: ResponseTemplate) -> Alice {
    let store = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_friends", "FRIENDSDEV").await;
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

fn keeping(user: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "people": { user: {} } }))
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
                    && request.url.path().ends_with("/com.alisonjenkins.photon.friends")
            })
            .map(|request| serde_json::from_slice(&request.body).expect("a JSON body"))
            .collect()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_friend_joins_the_ones_before() {
    let alice = alice(keeping(EVE)).await;
    let people = set_friend(&alice.session, BOB, true).await;
    assert_eq!(people.expect("added"), [BOB, EVE]);
    assert_eq!(
        alice.sent().await,
        [json!({ "people": { BOB: {}, EVE: {} } })]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_friend_can_be_taken_off_the_list() {
    let alice = alice(keeping(EVE)).await;
    let people = set_friend(&alice.session, EVE, false).await;
    assert!(people.expect("taken off").is_empty());
    assert_eq!(alice.sent().await, [json!({ "people": {} })]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_change_that_changes_nothing_sends_nothing() {
    let alice = alice(keeping(EVE)).await;
    assert!(set_friend(&alice.session, EVE, true).await.is_ok());
    assert!(set_friend(&alice.session, BOB, false).await.is_ok());
    assert!(alice.sent().await.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_account_that_never_kept_a_friend_has_an_empty_list() {
    let missing = json!({ "errcode": "M_NOT_FOUND", "error": "no such account data" });
    let alice = alice(ResponseTemplate::new(404).set_body_json(missing)).await;
    let people = friends(&alice.session).await;
    assert!(people.expect("an empty list").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_list_that_cannot_be_read_is_not_written_over() {
    let refused = json!({ "errcode": "M_FORBIDDEN", "error": "no" });
    let alice = alice(ResponseTemplate::new(403).set_body_json(refused)).await;
    let failed = set_friend(&alice.session, BOB, true).await;
    assert!(matches!(failed, Err(FriendsError::Request(_))), "{failed:?}");
    assert!(alice.sent().await.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn oneself_and_a_made_up_id_are_refused_before_anything_is_asked() {
    let alice = alice(keeping(EVE)).await;
    let own = alice.session.client.user_id().expect("signed in").to_string();
    let failed = set_friend(&alice.session, &own, true).await;
    assert!(matches!(failed, Err(FriendsError::OwnUserId)), "{failed:?}");
    let failed = set_friend(&alice.session, "bob", true).await;
    assert!(
        matches!(failed, Err(FriendsError::InvalidUserId { .. })),
        "{failed:?}"
    );
    assert!(alice.sent().await.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_newer_photon_keeps_beside_the_list_stays() {
    let kept = json!({ "people": { EVE: { "note": "met at chess" } }, "groups": ["chess"] });
    let alice = alice(ResponseTemplate::new(200).set_body_json(kept)).await;
    let people = set_friend(&alice.session, BOB, true).await;
    assert_eq!(people.expect("added"), [BOB, EVE]);
    assert_eq!(
        alice.sent().await,
        [json!({
            "people": { BOB: {}, EVE: { "note": "met at chess" } },
            "groups": ["chess"]
        })]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_list_of_another_shape_is_not_written_over() {
    let odd = json!({ "people": [EVE] });
    let alice = alice(ResponseTemplate::new(200).set_body_json(odd)).await;
    let failed = set_friend(&alice.session, BOB, true).await;
    assert!(matches!(failed, Err(FriendsError::Unreadable)), "{failed:?}");
    assert!(alice.sent().await.is_empty());
}
