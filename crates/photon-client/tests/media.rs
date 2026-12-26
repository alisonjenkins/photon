//! Fetching media: a homeserver that has no such file is an error, never empty bytes.

#![allow(clippy::expect_used)]
#![cfg(not(target_arch = "wasm32"))]

mod homeserver;

use std::sync::Arc;
use std::sync::Mutex;

use photon_client::SignedIn;
use photon_client::fetch_media_watched;
use photon_client::{
    Media, MediaError, MediaSize, PasswordCredentials, fetch_media, sign_in_with_password,
};
use photon_platform::fake::FakeSecretStore;
use serde_json::json;
use wiremock::matchers::method;
use wiremock::{Mock, ResponseTemplate};

async fn signed_in(
    server: &matrix_sdk::test_utils::mocks::MatrixMockServer,
    dir: &std::path::Path,
) -> SignedIn {
    sign_in_with_password(
        &PasswordCredentials {
            homeserver: &server.uri(),
            username: "alice",
            password: "hunter2",
        },
        "Photon",
        &FakeSecretStore::default(),
        &dir.join("store"),
    )
    .await
    .expect("sign in")
}

#[tokio::test]
async fn missing_media_is_an_error_naming_the_file() {
    let server = homeserver::password_homeserver("syt_media_access", "MEDIADEV").await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "errcode": "M_NOT_FOUND",
            "error": "Not found",
        })))
        .mount(server.server())
        .await;
    let dir = tempfile::tempdir().expect("tempdir");
    let session = signed_in(&server, dir.path()).await;

    let error = fetch_media(
        &session,
        &Media::plain("mxc://example.org/missing"),
        MediaSize::Full,
    )
    .await
    .expect_err("not found");

    assert!(
        matches!(&error, MediaError::Fetch { key, .. } if key == "mxc://example.org/missing"),
        "{error}"
    );
}

#[tokio::test]
async fn a_watched_download_says_how_much_has_arrived_until_all_of_it_has() {
    let server = homeserver::password_homeserver("syt_media_access", "MEDIADEV").await;
    let file = vec![7; 300_000];
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(file.clone()))
        .mount(server.server())
        .await;
    let dir = tempfile::tempdir().expect("tempdir");
    let session = signed_in(&server, dir.path()).await;
    let heard = Arc::new(Mutex::new(Vec::new()));
    let watch = Arc::clone(&heard);

    let bytes = fetch_media_watched(
        &session,
        &Media::plain("mxc://example.org/large"),
        Arc::new(move |read, size| watch.lock().expect("heard").push((read, size))),
    )
    .await
    .expect("fetched");

    assert_eq!(bytes, file);
    let heard = heard.lock().expect("heard").clone();
    assert!(!heard.is_empty(), "nothing was said while it arrived");
    assert!(
        heard.is_sorted_by_key(|(read, _)| *read),
        "the count went back: {heard:?}"
    );
    assert!(
        heard.iter().all(|(_, size)| *size == Some(300_000)),
        "the size is wrong: {heard:?}"
    );
}

#[tokio::test]
async fn a_file_over_what_is_wanted_is_refused_and_one_at_it_comes() {
    let server = homeserver::password_homeserver("syt_media_access", "MEDIADEV").await;
    let file = vec![7; 300_000];
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(file.clone()))
        .mount(server.server())
        .await;
    let dir = tempfile::tempdir().expect("tempdir");
    let session = signed_in(&server, dir.path()).await;
    let media = Media::plain("mxc://example.org/large");

    let refused = fetch_media(&session, &media, MediaSize::UpTo { bytes: 299_999 }).await;
    assert!(
        matches!(refused, Err(MediaError::TooLarge { most: 299_999, .. })),
        "{refused:?}"
    );

    let whole = fetch_media(&session, &media, MediaSize::UpTo { bytes: 300_000 }).await;
    assert_eq!(whole.expect("fetched"), file);

    // It is in the store now, which says nothing of its size beforehand.
    let refused = fetch_media(&session, &media, MediaSize::UpTo { bytes: 299_999 }).await;
    assert!(matches!(refused, Err(MediaError::TooLarge { .. })), "{refused:?}");
}
