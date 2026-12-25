#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! What is new for an account that is not in use, as sync delivers it.

use matrix_sdk::Client;
use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::InvitedRoomBuilder;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::AccountNews;
use photon_client::AccountNewsWatch;
use photon_client::NewsKind;
use serde_json::Value;
use serde_json::json;

const ROOM: &str = "!talk:example.org";

struct Listening {
    server: MatrixMockServer,
    client: Client,
    watch: AccountNewsWatch,
}

impl Listening {
    async fn start() -> Self {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let watch = AccountNewsWatch::start(&client).await;
        // Push rules are only looked at once the account's own membership is known.
        let me = client.user_id().expect("signed in");
        let joined = EventFactory::new()
            .room(room_id!("!talk:example.org"))
            .member(me)
            .membership(MembershipState::Join);
        let room = JoinedRoomBuilder::new(room_id!("!talk:example.org")).add_state_event(joined);
        server.sync_room(&client, room).await;
        Self {
            server,
            client,
            watch,
        }
    }

    async fn hear(&mut self, content: &Value, age_ms: u64) -> Option<AccountNews> {
        self.hear_as("m.room.message", content, age_ms).await
    }

    async fn hear_as(&mut self, kind: &str, content: &Value, age_ms: u64) -> Option<AccountNews> {
        let now: u64 = MilliSecondsSinceUnixEpoch::now().get().into();
        let event = json!({
            "type": kind,
            "sender": "@ana:example.org",
            "event_id": "$one",
            "origin_server_ts": now.saturating_sub(age_ms),
            "content": content,
        });
        let event: Raw<AnySyncTimelineEvent> =
            Raw::from_json(serde_json::value::to_raw_value(&event).unwrap());
        let room = JoinedRoomBuilder::new(room_id!("!talk:example.org")).add_timeline_event(event);
        self.server.sync_room(&self.client, room).await;
        self.watch.try_next()
    }

    async fn invite(&mut self) -> Option<AccountNews> {
        let me = self.client.user_id().expect("signed in");
        let event = json!({
            "type": "m.room.member",
            "state_key": me,
            "sender": "@ana:example.org",
            "content": { "membership": "invite" },
        });
        let event = Raw::from_json(serde_json::value::to_raw_value(&event).unwrap());
        let room = InvitedRoomBuilder::new(room_id!("!new:example.org")).add_state_event(event);
        self.server.sync_room(&self.client, room).await;
        self.watch.try_next()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_says_its_room_and_age_and_none_of_its_words() {
    let mut listening = Listening::start().await;
    let content = json!({ "msgtype": "m.text", "body": "a secret" });

    let news = listening.hear(&content, 60_000).await.expect("it is told");

    assert_eq!(news.room_id, ROOM);
    assert_eq!(news.kind, NewsKind::Message);
    assert!(news.age_ms.is_some_and(|age| age >= 60_000));
    assert!(!format!("{news:?}").contains("secret"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mention_is_told_as_one() {
    let mut listening = Listening::start().await;
    let me = listening.client.user_id().expect("signed in").to_owned();
    let mentions = json!({ "user_ids": [me] });
    let content = json!({ "msgtype": "m.text", "body": "you", "m.mentions": mentions });

    let news = listening.hear(&content, 0).await.expect("it is told");

    assert_eq!(news.kind, NewsKind::Mention);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_invite_is_told_once_however_often_it_comes() {
    let mut listening = Listening::start().await;
    let news = listening.invite().await.expect("it is told");
    assert_eq!(news.kind, NewsKind::Invite);
    assert_eq!(listening.invite().await, None);

    let mut later = AccountNewsWatch::start(&listening.client).await;
    listening.invite().await;
    assert_eq!(later.try_next(), None, "it was there before");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_that_asks_for_the_account_is_told_as_one() {
    let mut listening = Listening::start().await;
    let me = listening.client.user_id().expect("signed in").to_owned();
    let content = json!({
        "notification_type": "ring",
        "lifetime": 30_000,
        "m.mentions": { "user_ids": [me] },
    });

    let news = listening
        .hear_as("org.matrix.msc4075.rtc.notification", &content, 0)
        .await
        .expect("it is told");

    assert_eq!(news.room_id, ROOM);
    assert_eq!(news.kind, NewsKind::Call { ring: true });
    assert_eq!(listening.watch.try_next(), None, "told twice");
}
