#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::panic, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! The signed-in user's own picture: what this account sends to set it and take it away.

mod homeserver;

use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::{
    OwnPictureError, PasswordCredentials, SignedIn, set_own_picture, sign_in_with_password,
};
use photon_platform::fake::FakeSecretStore;
use serde_json::{Value, json};
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, ResponseTemplate};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";
const UPLOADED: &str = "mxc://example.org/new";

struct Alice {
    session: SignedIn,
    server: MatrixMockServer,
    _store: tempfile::TempDir,
}

async fn alice() -> Alice {
    let store = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_picture", "PICTUREDEV").await;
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
    let alice = Alice {
        session,
        server,
        _store: store,
    };
    let limit = ResponseTemplate::new(200).set_body_json(json!({ "m.upload.size": 1_000_000 }));
    alice.answer("GET", "/media/.*config$", limit).await;
    alice
}

impl Alice {
    async fn answer(&self, verb: &str, path: &str, answer: ResponseTemplate) {
        Mock::given(method(verb))
            .and(path_regex(path))
            .respond_with(answer)
            .mount(self.server.server())
            .await;
    }

    /// The uploads and profile writes asked of the homeserver, in order: the method, whether it
    /// was an upload, and the body.
    async fn asked(&self) -> Vec<(String, bool, Vec<u8>)> {
        self.server
            .server()
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .filter(|asked| asked.method.as_str() != "GET")
            .filter_map(|asked| {
                let path = asked.url.path();
                let upload = path.ends_with("/upload");
                (upload || path.contains("/profile/"))
                    .then(|| (asked.method.to_string(), upload, asked.body))
            })
            .collect()
    }
}

fn avatar_url(body: &[u8]) -> Value {
    serde_json::from_slice::<Value>(body).unwrap()["avatar_url"].clone()
}

#[tokio::test]
async fn a_new_picture_is_uploaded_then_made_ones_own() {
    let alice = alice().await;
    let uploaded = ResponseTemplate::new(200).set_body_json(json!({ "content_uri": UPLOADED }));
    alice.answer("POST", "/upload$", uploaded).await;
    let done = ResponseTemplate::new(200).set_body_json(json!({}));
    alice.answer("PUT", "/profile/.*/avatar_url$", done).await;

    set_own_picture(&alice.session, Some(PNG.to_vec()))
        .await
        .unwrap();

    let asked = alice.asked().await;
    let [(_, true, file), (verb, false, body)] = asked.as_slice() else {
        panic!("an upload, then a profile write, not {}", asked.len());
    };
    assert_eq!(file, PNG);
    assert_eq!(verb, "PUT");
    assert_eq!(avatar_url(body), UPLOADED);
}

#[tokio::test]
async fn removing_the_picture_leaves_the_profile_without_one() {
    let alice = alice().await;
    let done = ResponseTemplate::new(200).set_body_json(json!({}));
    alice
        .answer("PUT", "/profile/.*/avatar_url$", done.clone())
        .await;
    alice
        .answer("DELETE", "/profile/.*/avatar_url$", done)
        .await;

    set_own_picture(&alice.session, None).await.unwrap();

    let asked = alice.asked().await;
    let [(verb, false, body)] = asked.as_slice() else {
        panic!("one profile write, not {}", asked.len());
    };
    // An older homeserver is sent an empty address in place of a removal.
    assert!(verb == "DELETE" || avatar_url(body) == "");
}

#[tokio::test]
async fn a_file_that_is_no_picture_is_never_sent() {
    let alice = alice().await;
    let refused = set_own_picture(&alice.session, Some(b"<svg/>".to_vec())).await;
    assert!(matches!(refused, Err(OwnPictureError::NotAPicture)));
    assert!(alice.asked().await.is_empty());
}

#[tokio::test]
async fn a_refused_upload_leaves_the_profile_alone() {
    let alice = alice().await;
    let refusal = ResponseTemplate::new(403)
        .set_body_json(json!({ "errcode": "M_FORBIDDEN", "error": "no" }));
    alice.answer("POST", "/upload$", refusal).await;

    let refused = set_own_picture(&alice.session, Some(PNG.to_vec())).await;

    assert!(matches!(refused, Err(OwnPictureError::Request(_))));
    assert!(alice.asked().await.iter().all(|(_, upload, _)| *upload));
}
