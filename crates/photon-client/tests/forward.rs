//! Forwarding a message, over a mocked homeserver.
#![recursion_limit = "256"]
#![allow(clippy::expect_used)]

mod common;

use matrix_sdk::ruma::event_id;
use matrix_sdk::ruma::events::room::ImageInfo;
use matrix_sdk::ruma::events::sticker::StickerEventContent;
use matrix_sdk::ruma::owned_mxc_uri;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::user_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::CorrelationId;
use photon_client::ItemBody;
use photon_client::TimelineHandle;
use photon_client::apply_diffs;
use wiremock::Mock;
use wiremock::ResponseTemplate;
use wiremock::matchers::body_json;
use wiremock::matchers::method;
use wiremock::matchers::path_regex;

#[tokio::test]
async fn a_sticker_goes_on_as_a_sticker() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let from = room_id!("!from:example.org");
    let to = room_id!("!to:example.org");
    server.mock_room_state_encryption().plain().mount().await;
    server.sync_joined_room(&client, to).await;
    let f = EventFactory::new()
        .room(from)
        .sender(user_id!("@alice:example.org"));
    let url = owned_mxc_uri!("mxc://example.org/wave");
    let sticker = StickerEventContent::new("wave".to_owned(), ImageInfo::new(), url);
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(from)
                .add_timeline_event(f.event(sticker).event_id(event_id!("$sticker"))),
        )
        .await;
    let (arrived, mut sent) = tokio::sync::mpsc::unbounded_channel();
    Mock::given(method("PUT"))
        .and(path_regex(r"/rooms/(!|%21)to:example.org/send/m.sticker/"))
        .and(body_json(serde_json::json!({
            "body": "wave",
            "info": {},
            "url": "mxc://example.org/wave",
        })))
        .respond_with(move |_: &wiremock::Request| {
            let _ = arrived.send(());
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "event_id": "$copy" }))
        })
        .expect(1)
        .mount(server.server())
        .await;

    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut items = Vec::new();
    while !items
        .iter()
        .any(|item: &photon_client::TimelineItem| matches!(item.body, ItemBody::Event(_)))
    {
        // Ends the test when no more updates come.
        let batch = common::next_batch(&mut handle.updates).await;
        apply_diffs(&mut items, batch).expect("diffs fit");
    }
    handle
        .sender()
        .forward("$sticker", to.as_str())
        .await
        .expect("it is queued");
    tokio::time::timeout(std::time::Duration::from_secs(10), sent.recv())
        .await
        .expect("it is sent in time");
}
