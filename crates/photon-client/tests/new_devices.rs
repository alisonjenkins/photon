//! Which sessions of the account are new, over the SDK's mock homeserver.
#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::panic)]
#![cfg(not(target_arch = "wasm32"))]

use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::ruma::OwnedDeviceId;
use matrix_sdk::ruma::device_id;
use matrix_sdk::ruma::owned_user_id;
use matrix_sdk::ruma::user_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::CorrelationId;
use photon_client::NewDevice;
use photon_client::NewDevicesWatch;
use serde_json::json;
use wiremock::Mock;
use wiremock::ResponseTemplate;
use wiremock::matchers::method;
use wiremock::matchers::path;

/// Alice's sessions: the one Photon runs in, and one from before.
async fn account() -> (MatrixMockServer, Client, Client) {
    let server = MatrixMockServer::new().await;
    server.mock_crypto_endpoints_preset().await;
    Mock::given(method("GET"))
        .and(path("/_matrix/client/v3/devices"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "devices": [
                { "device_id": "HERE" },
                { "device_id": "OLD" },
            ]})),
        )
        .expect(1)
        .mount(server.server())
        .await;
    let here = session(&server, "HERE").await;
    let old = session(&server, "OLD").await;
    (server, here, old)
}

/// Another session of Alice's signs in and uploads its keys.
async fn session(server: &MatrixMockServer, device: &str) -> Client {
    let client = server
        .client_builder_for_crypto_end_to_end(&owned_user_id!("@alice:example.org"), &OwnedDeviceId::from(device))
        .build()
        .await;
    server.mock_sync().ok_and_run(&client, |_| {}).await;
    client
}

fn watch(client: &Client) -> NewDevicesWatch {
    NewDevicesWatch::start(client, &CorrelationId::new())
}

/// Read Alice's keys again, as a client does when the homeserver says they changed.
async fn hears_of_itself(client: &Client) {
    client
        .encryption()
        .request_user_identity(user_id!("@alice:example.org"))
        .await
        .expect("the keys");
}

async fn next(watch: &mut NewDevicesWatch) -> Vec<String> {
    for _ in 0..500 {
        if let Some(list) = watch.try_latest() {
            return list
                .into_iter()
                .map(|device: NewDevice| device.device_id)
                .collect();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no list came");
}

#[tokio::test]
async fn only_a_session_from_after_the_first_look_is_new_until_it_is_accepted() {
    let (server, here, _old) = account().await;
    let mut first = watch(&here);
    assert!(next(&mut first).await.is_empty());

    session(&server, "NEW").await;
    hears_of_itself(&here).await;
    assert_eq!(next(&mut first).await, ["NEW"]);
    drop(first);

    // It is told again on the next launch, which does not take today's sessions as known.
    let mut second = watch(&here);
    assert_eq!(next(&mut second).await, ["NEW"]);
    second.accept(vec!["NEW".to_owned()]);
    assert!(next(&mut second).await.is_empty());
    drop(second);

    assert!(next(&mut watch(&here)).await.is_empty(), "it was forgotten");
}

#[tokio::test]
async fn a_verified_session_is_not_new() {
    let (server, here, _old) = account().await;
    here.encryption()
        .bootstrap_cross_signing(None)
        .await
        .expect("an identity");
    let mut watch = watch(&here);
    assert!(next(&mut watch).await.is_empty());

    session(&server, "NEW").await;
    hears_of_itself(&here).await;
    assert_eq!(next(&mut watch).await, ["NEW"]);

    let new = here
        .encryption()
        .get_device(user_id!("@alice:example.org"), device_id!("NEW"))
        .await
        .expect("the store")
        .expect("the session");
    new.verify().await.expect("verified");
    hears_of_itself(&here).await;
    assert!(next(&mut watch).await.is_empty());
}
