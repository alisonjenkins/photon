#![allow(clippy::expect_used, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! The newest message each room notified about, as sync delivers them.

use matrix_sdk::Client;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::room_id;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::ItemContent;
use photon_client::NoticeWords;
use photon_client::Notified;
use serde_json::Value;
use serde_json::json;

const ROOM: &str = "!talk:example.org";

fn event(id: &str, event_type: &str, content: &Value) -> Raw<AnySyncTimelineEvent> {
    let event = json!({
        "type": event_type,
        "sender": "@ana:example.org",
        "event_id": id,
        "origin_server_ts": 1_000,
        "content": content,
    });
    Raw::from_json(serde_json::value::to_raw_value(&event).unwrap())
}

fn text(id: &str) -> Raw<AnySyncTimelineEvent> {
    event(id, "m.room.message", &json!({"msgtype": "m.text", "body": "hello"}))
}

/// A message that mentions the client's own account.
fn mention(id: &str, client: &Client) -> Raw<AnySyncTimelineEvent> {
    let me = client.user_id().expect("signed in");
    let content = json!({"msgtype": "m.text", "body": "you", "m.mentions": {"user_ids": [me]}});
    event(id, "m.room.message", &content)
}

struct Listening {
    server: MatrixMockServer,
    client: Client,
    notified: Notified,
}

impl Listening {
    async fn start() -> Self {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let notified = Notified::start(&client).await;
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
            notified,
        }
    }

    /// Deliver `events` in one sync.
    async fn hear(&self, events: Vec<Raw<AnySyncTimelineEvent>>) {
        let mut room = JoinedRoomBuilder::new(room_id!("!talk:example.org"));
        for event in events {
            room = room.add_timeline_event(event);
        }
        self.server.sync_room(&self.client, room).await;
    }

    fn message(&self) -> Option<String> {
        self.notified.message(ROOM, false)
    }

    fn mention(&self) -> Option<String> {
        self.notified.message(ROOM, true)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_newest_message_is_kept_across_syncs() {
    let listening = Listening::start().await;
    assert_eq!(listening.message(), None);

    listening.hear(vec![text("$one"), text("$two")]).await;
    assert_eq!(listening.message().as_deref(), Some("$two"));
    assert_eq!(listening.mention(), None, "nobody mentioned this account");

    listening.hear(vec![text("$three")]).await;
    assert_eq!(listening.message().as_deref(), Some("$three"));
    assert_eq!(listening.notified.message("!other:example.org", false), None);
    assert_eq!(listening.notified.message("not a room", false), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mention_is_still_known_after_other_messages() {
    let listening = Listening::start().await;

    listening
        .hear(vec![mention("$you", &listening.client), text("$later")])
        .await;

    assert_eq!(listening.mention().as_deref(), Some("$you"));
    assert_eq!(listening.message().as_deref(), Some("$later"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_edit_that_mentions_leads_to_the_message_it_edits() {
    let listening = Listening::start().await;
    let me = listening.client.user_id().expect("signed in").to_owned();
    let edit = json!({
        "msgtype": "m.text",
        "body": "* you",
        "m.mentions": {"user_ids": [me]},
        "m.new_content": {"msgtype": "m.text", "body": "you", "m.mentions": {"user_ids": [me]}},
        "m.relates_to": {"rel_type": "m.replace", "event_id": "$first"},
    });

    listening
        .hear(vec![event("$edit", "m.room.message", &edit)])
        .await;

    assert_eq!(listening.mention().as_deref(), Some("$first"));
}

/// What the next notification of the room says: "who: what".
fn words(listening: &Listening, mention: bool) -> Option<String> {
    let NoticeWords::Said(said) = listening.notified.take_words(ROOM, mention) else {
        return None;
    };
    let ItemContent::Text { body } = said.content else {
        return None;
    };
    Some(format!("{}: {body}", said.by))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_gives_its_words_once() {
    let listening = Listening::start().await;
    assert_eq!(words(&listening, false), None);

    listening.hear(vec![text("$one")]).await;
    assert_eq!(words(&listening, false).as_deref(), Some("@ana:example.org: hello"));
    assert_eq!(words(&listening, false), None, "it was told");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mention_gives_its_own_words_and_not_those_after_it() {
    let listening = Listening::start().await;
    listening
        .hear(vec![mention("$you", &listening.client), text("$later")])
        .await;

    assert_eq!(words(&listening, true).as_deref(), Some("@ana:example.org: you"));
    assert_eq!(words(&listening, false), None, "one notification tells of all");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_answer_and_an_edit_give_only_the_new_words() {
    let listening = Listening::start().await;
    let answer = json!({
        "msgtype": "m.text",
        "body": "> <@bob:example.org> lunch?\n\nyes",
        "format": "org.matrix.custom.html",
        "formatted_body": "<mx-reply><blockquote>lunch?</blockquote></mx-reply>yes",
        "m.relates_to": {"m.in_reply_to": {"event_id": "$lunch"}},
    });
    listening
        .hear(vec![event("$answer", "m.room.message", &answer)])
        .await;
    assert_eq!(words(&listening, false).as_deref(), Some("@ana:example.org: yes"));

    let me = listening.client.user_id().expect("signed in").to_owned();
    let edit = json!({
        "msgtype": "m.text",
        "body": "* you",
        "m.mentions": {"user_ids": [me]},
        "m.new_content": {"msgtype": "m.text", "body": "you", "m.mentions": {"user_ids": [me]}},
        "m.relates_to": {"rel_type": "m.replace", "event_id": "$first"},
    });
    listening
        .hear(vec![event("$edit", "m.room.message", &edit)])
        .await;
    assert_eq!(words(&listening, true).as_deref(), Some("@ana:example.org: you"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_that_cannot_be_read_hides_the_words_of_the_one_before() {
    let listening = Listening::start().await;
    let encrypted = json!({
        "algorithm": "m.megolm.v1.aes-sha2",
        "ciphertext": "AwgAEnACgAkLmt6qF84IK++J7UDH2Za1YVchHyprqTqsg2yyOwAtHaZTwyNg37afzg",
        "device_id": "ANADEVICE",
        "sender_key": "IlRMeOPX2e0MurIyfWEucYBRVOEEUMrOHqn/8mLqMjA",
        "session_id": "X3lUlvLELLYxeTx4yOVu6UDpasGEVO0Jbu+QFnm0cKQ",
    });

    listening
        .hear(vec![text("$one"), event("$two", "m.room.encrypted", &encrypted)])
        .await;

    assert_eq!(words(&listening, false), None);
}
