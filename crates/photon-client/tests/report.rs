//! Reporting a message, over a mocked homeserver.
#![recursion_limit = "256"]
#![allow(clippy::expect_used)]

use matrix_sdk::ruma::room_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use photon_client::CorrelationId;
use photon_client::TimelineError;
use photon_client::TimelineHandle;
use wiremock::Mock;
use wiremock::ResponseTemplate;
use wiremock::matchers::body_json;
use wiremock::matchers::method;
use wiremock::matchers::path_regex;

#[tokio::test]
async fn a_report_names_the_message_and_says_why() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room = server
        .sync_joined_room(&client, room_id!("!room:example.org"))
        .await;
    let sender = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens")
        .sender();
    Mock::given(method("POST"))
        .and(path_regex(r"/rooms/(!|%21)room:example.org/report/\$spam$"))
        .and(body_json(serde_json::json!({ "reason": "spam" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
        .expect(1)
        .mount(server.server())
        .await;

    sender
        .report("$spam", Some("spam".to_owned()))
        .await
        .expect("the homeserver takes it");
    // Nothing answers one without a reason here, as a homeserver that refuses it.
    let refused = sender.report("$spam", None).await;
    assert!(matches!(refused, Err(TimelineError::Report { .. })));
    let malformed = sender.report("spam", None).await;
    assert!(matches!(malformed, Err(TimelineError::InvalidEventId { .. })));
}
