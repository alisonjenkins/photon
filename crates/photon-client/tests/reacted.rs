#![allow(clippy::expect_used, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! Reactions to the account's own messages, as sync delivers them.

use std::time::Duration;

use matrix_sdk::Client;
use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::push::{ConditionalPushRule, Ruleset};
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_base::event_cache::store::EventCacheStoreLockState;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::PushRules;
use photon_client::Reacted;
use photon_client::ReactedWatch;
use serde_json::Value;
use serde_json::json;

const ANA: &str = "@ana:example.org";

fn talk() -> &'static RoomId {
    room_id!("!talk:example.org")
}

fn event(id: &str, sender: &str, event_type: &str, content: &Value) -> Raw<AnySyncTimelineEvent> {
    let now: u64 = MilliSecondsSinceUnixEpoch::now().get().into();
    sent(id, sender, event_type, content, now)
}

fn sent(
    id: &str,
    sender: &str,
    event_type: &str,
    content: &Value,
    at: u64,
) -> Raw<AnySyncTimelineEvent> {
    let event = json!({
        "type": event_type,
        "sender": sender,
        "event_id": id,
        "origin_server_ts": at,
        "content": content,
    });
    Raw::from_json(serde_json::value::to_raw_value(&event).unwrap())
}

fn to(message: &str, key: &str) -> Value {
    json!({"m.relates_to": {"rel_type": "m.annotation", "event_id": message, "key": key}})
}

struct Listening {
    server: MatrixMockServer,
    client: Client,
    watch: ReactedWatch,
    _rules: PushRules,
}

impl Listening {
    /// In a room with a message of the account's own, `$mine`, and one of Ana's, `$hers`.
    async fn start() -> Self {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let rules = PushRules::default();
        let watch = ReactedWatch::start(&client, &rules);
        let listening = Self {
            server,
            client,
            watch,
            _rules: rules,
        };
        let me = listening.me();
        let text = json!({"msgtype": "m.text", "body": "hello"});
        listening
            .hear(vec![
                event("$mine", &me, "m.room.message", &text),
                event("$member", &me, "org.example.other", &json!({})),
                event("$hers", ANA, "m.room.message", &text),
            ])
            .await;
        assert!(listening.kept("$hers").await, "the messages are kept");
        listening
    }

    fn me(&self) -> String {
        self.client.user_id().expect("signed in").to_string()
    }

    /// The homeserver says that Ana is muted, or no longer.
    async fn mute_ana(&self, muted: bool) {
        let rule: ConditionalPushRule = serde_json::from_value(json!({
            "rule_id": ANA,
            "default": false,
            "enabled": muted,
            "actions": [],
            "conditions": [{"kind": "event_match", "key": "sender", "pattern": ANA}],
        }))
        .unwrap();
        let mut rules = Ruleset::server_default(self.client.user_id().unwrap());
        rules.override_.insert(rule);
        self.server
            .mock_sync()
            .ok_and_run(&self.client, |builder| {
                builder.add_global_account_data(EventFactory::new().push_rules(rules));
            })
            .await;
    }

    async fn hear(&self, events: Vec<Raw<AnySyncTimelineEvent>>) {
        let mut room = JoinedRoomBuilder::new(talk());
        for event in events {
            room = room.add_timeline_event(event);
        }
        self.server.sync_room(&self.client, room).await;
    }

    /// Wait until `event_id` is among the events kept, which happens beside sync;
    /// false if it takes too long.
    async fn kept(&self, event_id: &str) -> bool {
        let event_id = matrix_sdk::ruma::EventId::parse(event_id).unwrap();
        for _ in 0..500 {
            let store = self.client.event_cache_store().lock().await.unwrap();
            let (EventCacheStoreLockState::Clean(store) | EventCacheStoreLockState::Dirty(store)) =
                store;
            if store.find_event(talk(), &event_id).await.unwrap().is_some() {
                return true;
            }
            drop(store);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        false
    }

    fn heard(&mut self) -> Vec<Reacted> {
        std::iter::from_fn(|| self.watch.try_next()).collect()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn someone_elses_reaction_to_my_message_is_heard() {
    let mut listening = Listening::start().await;

    listening
        .hear(vec![event("$r", ANA, "m.reaction", &to("$mine", "👍"))])
        .await;

    assert_eq!(
        listening.heard(),
        [Reacted {
            room_id: talk().to_string(),
            event_id: "$mine".to_owned(),
            by: ANA.to_owned(),
            emoji: Some("👍".to_owned()),
        }]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reactions_that_are_no_news_to_me_are_not() {
    let mut listening = Listening::start().await;
    let me = listening.me();

    listening
        .hear(vec![
            event("$own", &me, "m.reaction", &to("$mine", "👍")),
            event("$other", ANA, "m.reaction", &to("$hers", "👍")),
            event("$unknown", ANA, "m.reaction", &to("$gone", "👍")),
            event("$hand", ANA, "m.reaction", &to("$member", "👍")),
            sent("$old", ANA, "m.reaction", &to("$mine", "👍"), 1_000),
        ])
        .await;

    assert_eq!(listening.heard(), []);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_muted_persons_reaction_is_not_heard_until_they_are_unmuted() {
    let mut listening = Listening::start().await;

    listening.mute_ana(true).await;
    listening
        .hear(vec![event("$r", ANA, "m.reaction", &to("$mine", "👍"))])
        .await;
    assert_eq!(listening.heard(), []);

    listening.mute_ana(false).await;
    listening
        .hear(vec![event("$s", ANA, "m.reaction", &to("$mine", "🎉"))])
        .await;
    let heard = listening.heard();
    let emoji: Vec<_> = heard.iter().map(|one| one.emoji.as_deref()).collect();
    assert_eq!(emoji, [Some("🎉")]);
}
