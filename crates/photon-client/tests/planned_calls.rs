//! Planned calls over a mocked homeserver: reading one, and what is sent for one.
#![recursion_limit = "256"]
#![allow(clippy::expect_used)]

mod common;

use matrix_sdk::ruma::event_id;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use photon_client::CorrelationId;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::PLANNED_CALL_FIELD;
use photon_client::PlannedCall;
use photon_client::TimelineHandle;
use photon_client::apply_diffs;
use photon_client::planned_call_content;
use serde_json::Value;
use serde_json::json;

fn standup() -> PlannedCall {
    PlannedCall {
        title: "Standup".to_owned(),
        starts_ms: 4_102_477_200_000,
        minutes: 15,
    }
}

#[tokio::test]
async fn a_message_that_plans_a_call_is_read_as_one() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let room_id = room_id!("!room:example.org");
    let message: Raw<AnySyncTimelineEvent> = Raw::new(&json!({
        "type": "m.room.message",
        "event_id": "$plan",
        "sender": "@bob:example.org",
        "origin_server_ts": 1000,
        "content": planned_call_content(&standup(), "Standup, soon"),
    }))
    .expect("JSON")
    .cast_unchecked();
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id).add_timeline_event(message),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut items = Vec::new();
    loop {
        // Ends the test when no more updates come.
        apply_diffs(&mut items, common::next_batch(&mut handle.updates).await).expect("diffs fit");
        let plans = items.iter().any(|item| {
            matches!(&item.body, ItemBody::Event(event)
                if event.content == ItemContent::PlannedCall(standup()))
        });
        if plans {
            return;
        }
    }
}

#[tokio::test]
async fn a_plan_is_sent_with_its_field_beside_the_words() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    server.mock_room_state_encryption().plain().mount().await;
    server
        .mock_room_send()
        .ok(event_id!("$sent"))
        .mount()
        .await;
    let room = server
        .sync_joined_room(&client, room_id!("!room:example.org"))
        .await;
    let handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    handle
        .sender()
        .plan_call(&standup(), "Standup, soon")
        .await
        .expect("queued");
    let sent = async {
        loop {
            let asked = server.server().received_requests().await.expect("recorded");
            let body = asked
                .iter()
                .find(|request| request.url.path().contains("/send/m.room.message/"))
                .and_then(|request| request.body_json::<Value>().ok());
            if let Some(body) = body {
                return body;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    let body = tokio::time::timeout(std::time::Duration::from_secs(10), sent)
        .await
        .expect("sent");
    assert_eq!(body.get("body"), Some(&json!("Standup, soon")));
    let plan = body.get(PLANNED_CALL_FIELD).and_then(|plan| plan.get("title"));
    assert_eq!(plan, Some(&json!("Standup")));
}
