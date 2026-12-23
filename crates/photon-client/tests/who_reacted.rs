//! Who reacted to a message, over a mocked homeserver.
#![recursion_limit = "256"]
#![allow(clippy::expect_used)]

mod common;

use matrix_sdk::ruma::event_id;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::user_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::CorrelationId;
use photon_client::ItemBody;
use photon_client::Reaction;
use photon_client::Reactor;
use photon_client::TimelineHandle;
use photon_client::apply_diffs;

#[tokio::test]
async fn a_reaction_names_the_others_who_used_it() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let own = client.user_id().expect("signed in").to_owned();
    let bob = user_id!("@bob:example.org");
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new()
        .room(room_id)
        .sender(user_id!("@alice:example.org"));
    let message = event_id!("$1");
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_state_event(
                    f.member(bob)
                        .membership(MembershipState::Join)
                        .display_name("Bob"),
                )
                .add_timeline_event(f.text_msg("one").event_id(message))
                .add_timeline_event(f.reaction(message, "👍").sender(&own))
                .add_timeline_event(f.reaction(message, "👍").sender(bob)),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let expected = [Reaction {
        key: "👍".to_owned(),
        count: 2,
        mine: true,
        others: vec![Reactor {
            user_id: bob.to_string(),
            display_name: Some("Bob".to_owned()),
        }],
    }];
    let mut items = Vec::new();
    loop {
        // Ends the test when no more updates come.
        let batch = common::next_batch(&mut handle.updates).await;
        apply_diffs(&mut items, batch).expect("diffs fit");
        let named = items.iter().any(|item| {
            matches!(&item.body, ItemBody::Event(event) if event.reactions == expected)
        });
        if named {
            return;
        }
    }
}
