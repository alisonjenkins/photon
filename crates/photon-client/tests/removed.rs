#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! Being removed from a room by someone else, as sync delivers it.

use matrix_sdk::Client;
use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::LeftRoomBuilder;
use photon_client::Removed;
use photon_client::RemovedWatch;
use serde_json::json;

const ANA: &str = "@ana:example.org";
const ROOM: &str = "!talk:example.org";

struct Listening {
    server: MatrixMockServer,
    client: Client,
    watch: RemovedWatch,
}

impl Listening {
    /// In a room that Ana is in too.
    async fn start() -> Self {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let watch = RemovedWatch::start(&client);
        let mut listening = Self {
            server,
            client,
            watch,
        };
        let me = listening.me();
        let room = JoinedRoomBuilder::new(room_id!("!talk:example.org"))
            .add_timeline_event(member(&me, &me, "join", None, None))
            .add_timeline_event(member(ANA, ANA, "join", None, None));
        listening.server.sync_room(&listening.client, room).await;
        assert_eq!(listening.watch.try_next(), None, "joining removes nobody");
        listening
    }

    fn me(&self) -> String {
        self.client.user_id().expect("signed in").to_string()
    }

    /// The account is out of the room, by `event`.
    async fn out(&mut self, event: Raw<AnySyncTimelineEvent>) -> Option<Removed> {
        let room = LeftRoomBuilder::new(room_id!("!talk:example.org")).add_timeline_event(event);
        self.server.sync_room(&self.client, room).await;
        self.watch.try_next()
    }
}

fn member(
    who: &str,
    by: &str,
    membership: &str,
    before: Option<&str>,
    reason: Option<&str>,
) -> Raw<AnySyncTimelineEvent> {
    let now: u64 = MilliSecondsSinceUnixEpoch::now().get().into();
    let name = if who == ANA { "Ana" } else { "Me" };
    let unsigned = before.map_or_else(
        || json!({}),
        |before| json!({ "prev_content": { "membership": before } }),
    );
    let event = json!({
        "type": "m.room.member",
        "state_key": who,
        "sender": by,
        "event_id": format!("${membership}{name}"),
        "origin_server_ts": now,
        "content": { "membership": membership, "displayname": name, "reason": reason },
        "unsigned": unsigned,
    });
    Raw::from_json(serde_json::value::to_raw_value(&event).unwrap())
}

#[tokio::test]
async fn a_removal_says_who_did_it_and_why() {
    let mut listening = Listening::start().await;
    let me = listening.me();
    let removed = listening
        .out(member(&me, ANA, "leave", Some("join"), Some("spam")))
        .await
        .expect("it is told");
    assert_eq!(removed.room_id, ROOM);
    assert_eq!(removed.by, "Ana");
    assert_eq!(removed.reason.as_deref(), Some("spam"));
    assert!(!removed.banned);
}

#[tokio::test]
async fn a_ban_is_told_as_one() {
    let mut listening = Listening::start().await;
    let me = listening.me();
    let removed = listening.out(member(&me, ANA, "ban", Some("join"), None));
    let removed = removed.await.expect("it is told");
    assert!(removed.banned);
    assert_eq!(removed.reason, None);
}

#[tokio::test]
async fn leaving_or_an_invite_taken_back_or_a_lifted_ban_is_not_told() {
    let mut listening = Listening::start().await;
    let me = listening.me();
    for (by, before) in [(me.as_str(), "join"), (ANA, "invite"), (ANA, "ban")] {
        let out = member(&me, by, "leave", Some(before), None);
        assert_eq!(listening.out(out).await, None, "{by} after {before}");
    }
}
