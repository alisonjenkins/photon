#![allow(clippy::expect_used, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! The threads with replies not read yet, as sync and receipts change them.

use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::deserialized_responses::TimelineEvent;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::event_id;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::events::receipt::ReceiptThread;
use matrix_sdk::ruma::events::receipt::ReceiptType;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::UnreadThreadsWatch;
use serde_json::Value;
use serde_json::json;

const ANA: &str = "@ana:example.org";

fn talk() -> &'static RoomId {
    room_id!("!talk:example.org")
}

fn raw(event: &Value) -> Raw<AnySyncTimelineEvent> {
    Raw::from_json(serde_json::value::to_raw_value(event).unwrap())
}

/// A message of `sender`, sent at `at`: in the thread of `root`, or else in the room.
fn message(id: &str, sender: &str, root: Option<&str>, at: u64) -> Raw<AnySyncTimelineEvent> {
    let relation = root.map(|root| json!({"rel_type": "m.thread", "event_id": root}));
    raw(&json!({
        "type": "m.room.message",
        "sender": sender,
        "event_id": id,
        "origin_server_ts": at,
        "content": {"msgtype": "m.text", "body": "hello", "m.relates_to": relation},
    }))
}

struct Listening {
    server: MatrixMockServer,
    client: Client,
    watch: UnreadThreadsWatch,
}

impl Listening {
    async fn start() -> Self {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let watch = UnreadThreadsWatch::start(&client);
        Self {
            server,
            client,
            watch,
        }
    }

    fn me(&self) -> String {
        self.client.user_id().expect("signed in").to_string()
    }

    /// The homeserver has the first message of a thread, `$root` by `sender`, in which this
    /// account `answered` or not. It may be asked for it `times` times.
    async fn has_root(&self, sender: &str, answered: bool, times: u64) {
        let root = json!({
            "type": "m.room.message",
            "sender": sender,
            "event_id": "$root",
            "room_id": talk(),
            "origin_server_ts": 1,
            "content": {"msgtype": "m.text", "body": "plans?"},
            "unsigned": {"m.relations": {"m.thread": {
                "count": 1,
                "current_user_participated": answered,
                "latest_event": {},
            }}},
        });
        self.server
            .mock_room_event()
            .match_event_id()
            .ok(TimelineEvent::from_plaintext(raw(&root)))
            .expect(times)
            .mount()
            .await;
    }

    async fn hear(&self, events: Vec<Raw<AnySyncTimelineEvent>>) {
        let mut room = JoinedRoomBuilder::new(talk());
        for event in events {
            room = room.add_timeline_event(event);
        }
        self.server.sync_room(&self.client, room).await;
    }

    async fn hear_reply(&self, id: &str, at: u64) {
        self.hear(vec![message(id, ANA, Some("$root"), at)]).await;
    }

    /// This account read up to `$r1` at `at`, on another device.
    async fn read(&self, thread: ReceiptThread, at: u32) {
        let user = self.client.user_id().unwrap();
        let receipts = EventFactory::new()
            .read_receipts()
            .add_with_timestamp(
                event_id!("$r1"),
                user,
                ReceiptType::ReadPrivate,
                thread,
                Some(matrix_sdk::ruma::MilliSecondsSinceUnixEpoch(at.into())),
            )
            .into_event();
        let room = JoinedRoomBuilder::new(talk()).add_receipt(receipts);
        self.server.sync_room(&self.client, room).await;
    }

    /// The unread threads told next, as the room's; `None` when nothing is told in time.
    async fn told(&self) -> Option<Vec<String>> {
        for _ in 0..30 {
            if let Some(threads) = self.watch.try_next() {
                let room = threads.get(talk().as_str());
                return Some(room.into_iter().flatten().cloned().collect());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        None
    }
}

fn thread() -> ReceiptThread {
    ReceiptThread::Thread(event_id!("$root").to_owned())
}

fn unread() -> Vec<String> {
    vec!["$root".to_owned()]
}

#[tokio::test]
async fn a_reply_in_a_thread_of_this_account_marks_it() {
    let listening = Listening::start().await;
    listening.has_root(&listening.me(), false, 1).await;

    listening.hear_reply("$r1", 100).await;
    assert_eq!(listening.told().await, Some(unread()));

    // The next one changes nothing, and the homeserver is not asked again.
    listening.hear_reply("$r2", 200).await;
    assert_eq!(listening.told().await, None);
}

#[tokio::test]
async fn a_thread_this_account_answered_in_counts_and_others_do_not() {
    let listening = Listening::start().await;
    listening.has_root(ANA, true, 1).await;
    listening.hear_reply("$r1", 100).await;
    assert_eq!(listening.told().await, Some(unread()));

    let listening = Listening::start().await;
    listening.has_root(ANA, false, 1).await;
    listening.hear_reply("$r1", 100).await;
    listening.hear(vec![message("$m", ANA, None, 150)]).await;
    assert_eq!(listening.told().await, None);

    // Once it answers, the next reply is news to it.
    let own = message("$own", &listening.me(), Some("$root"), 200);
    listening.hear(vec![own]).await;
    listening.hear_reply("$r2", 300).await;
    assert_eq!(listening.told().await, Some(unread()));
}

#[tokio::test]
async fn reading_the_thread_elsewhere_or_answering_clears_it() {
    let listening = Listening::start().await;
    listening.has_root(ANA, true, 1).await;
    listening.hear_reply("$r1", 100).await;
    assert_eq!(listening.told().await, Some(unread()));

    listening.read(ReceiptThread::Unthreaded, 150).await;
    assert_eq!(listening.told().await, None, "only the room was read");
    listening.read(thread(), 160).await;
    assert_eq!(listening.told().await, Some(vec![]));

    listening.hear_reply("$r2", 200).await;
    assert_eq!(listening.told().await, Some(unread()));
    let own = message("$own", &listening.me(), Some("$root"), 300);
    listening.hear(vec![own]).await;
    assert_eq!(listening.told().await, Some(vec![]));
}

#[tokio::test]
async fn what_was_read_before_it_came_is_not_news() {
    let listening = Listening::start().await;
    listening.has_root(ANA, true, 1).await;
    listening.read(thread(), 150).await;
    listening.hear_reply("$r1", 100).await;
    assert_eq!(listening.told().await, None);
}

#[tokio::test]
async fn opening_it_here_clears_it_and_a_new_start_brings_back_the_rest() {
    let mut listening = Listening::start().await;
    listening.has_root(ANA, true, 1).await;
    listening.hear_reply("$r1", 100).await;
    assert_eq!(listening.told().await, Some(unread()));

    // The marks are written after they are told.
    tokio::time::sleep(Duration::from_millis(100)).await;
    listening.watch = UnreadThreadsWatch::start(&listening.client);
    assert_eq!(listening.told().await, Some(unread()));

    listening.watch.opened(talk().as_str(), "$root");
    assert_eq!(listening.told().await, Some(vec![]));
    tokio::time::sleep(Duration::from_millis(100)).await;
    listening.watch = UnreadThreadsWatch::start(&listening.client);
    assert_eq!(listening.told().await, None);
}

#[tokio::test]
async fn marking_a_room_read_sends_a_receipt_for_each_thread() {
    let listening = Listening::start().await;
    listening.has_root(ANA, true, 1).await;
    listening.hear_reply("$r1", 100).await;
    assert_eq!(listening.told().await, Some(unread()));
    listening
        .server
        .mock_send_receipt(
            matrix_sdk::ruma::api::client::receipt::create_receipt::v3::ReceiptType::ReadPrivate,
        )
        .match_thread(thread())
        .match_event_id(event_id!("$r1"))
        .ok()
        .expect(1)
        .mount()
        .await;

    listening
        .watch
        .read_all(talk().as_str(), true)
        .await
        .expect("sent");

    assert_eq!(listening.told().await, Some(vec![]));
}
