//! A poll and its votes, over a mocked homeserver.
#![recursion_limit = "256"]
#![allow(clippy::expect_used)]

mod common;

use matrix_sdk::ruma::event_id;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::user_id;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::CorrelationId;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::TimelineHandle;
use photon_client::apply_diffs;

#[tokio::test]
async fn a_poll_counts_each_persons_last_vote_and_knows_ones_own() {
    let server = MatrixMockServer::new().await;
    let client = server.client_builder().build().await;
    let own = client.user_id().expect("signed in").to_owned();
    let alice = user_id!("@alice:example.org");
    let bob = user_id!("@bob:example.org");
    let room_id = room_id!("!room:example.org");
    let f = EventFactory::new().room(room_id).sender(alice);
    let poll = event_id!("$1");
    let start = f.poll_start("Lunch? 1. Noodles 2. Soup", "Lunch?", vec!["Noodles", "Soup"]);
    let room = server
        .sync_room(
            &client,
            JoinedRoomBuilder::new(room_id)
                .add_timeline_event(start.event_id(poll).server_ts(1000))
                .add_timeline_event(f.poll_response(vec!["1"], poll).sender(bob).server_ts(2000))
                .add_timeline_event(f.poll_response(vec!["0"], poll).sender(bob).server_ts(3000))
                .add_timeline_event(f.poll_response(vec!["0"], poll).sender(&own).server_ts(4000)),
        )
        .await;
    let mut handle = TimelineHandle::open(&room, &CorrelationId::new())
        .await
        .expect("opens");
    let mut items = Vec::new();
    loop {
        // Ends the test when no more updates come.
        let batch = common::next_batch(&mut handle.updates).await;
        apply_diffs(&mut items, batch).expect("diffs fit");
        let counted = items.iter().any(|item| {
            let ItemBody::Event(event) = &item.body else {
                return false;
            };
            let ItemContent::Poll(poll) = &event.content else {
                return false;
            };
            let answers: Vec<_> = poll
                .answers
                .iter()
                .map(|answer| {
                    let others = answer.others.iter().map(|voter| voter.user_id.as_str());
                    (answer.votes, answer.mine, others.collect::<Vec<_>>())
                })
                .collect();
            poll.question == "Lunch?"
                && poll.voters == 2
                && !poll.ended
                && answers == [(2, true, vec![bob.as_str()]), (0, false, vec![])]
        });
        if counted {
            return;
        }
    }
}
