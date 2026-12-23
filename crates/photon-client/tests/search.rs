#![recursion_limit = "256"]
//! Searching messages over the index on this device's disk, against a mock homeserver.

#![allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::Path;
use std::time::Duration;
use std::time::Instant;

use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation;
use matrix_sdk::ruma::{EventId, MilliSecondsSinceUnixEpoch, RoomId, UInt, event_id, room_id, user_id};
use matrix_sdk::search_index::SearchIndexStoreKind;
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::{JoinedRoomBuilder, event_factory::EventFactory};
use photon_client::{
    AccountSession, AuthKind, CorrelationId, Holds, SearchQuery, SearchScope, SearchWords,
    SessionMeta, SessionSecrets, SignedIn, clear_index, index_state, search_messages,
};

const BOB: &str = "@bob:example.org";
const DAY: u64 = 86_400_000;

fn food() -> &'static RoomId {
    room_id!("!food:example.org")
}

fn general() -> &'static RoomId {
    room_id!("!general:example.org")
}

struct Account {
    server: MatrixMockServer,
    signed_in: SignedIn,
    store: tempfile::TempDir,
}

impl Account {
    /// An account in Food and General with its index on disk, as the app keeps it.
    async fn new() -> Self {
        let store = tempfile::tempdir().expect("a directory");
        let server = MatrixMockServer::new().await;
        let kind = SearchIndexStoreKind::EncryptedDirectory(
            store.path().join("search-index"),
            "0f1e2d3c4b5a69788796a5b4c3d2e1f0".to_owned(),
        );
        let client = server
            .client_builder()
            .on_builder(|builder| builder.search_index_store(kind))
            .build()
            .await;
        
        for room in [food(), general()] {
            server.sync_joined_room(&client, room).await;
        }
        Self {
            server,
            signed_in: signed_in(client),
            store,
        }
    }

    async fn receives(&self, room: JoinedRoomBuilder) {
        self.server.sync_room(&self.signed_in.client, room).await;
    }

    async fn search(&self, query: &SearchQuery) -> Vec<String> {
        search_messages(&self.signed_in, query, 0)
            .await
            .expect("a search")
            .hits
            .into_iter()
            .map(|hit| hit.event_id)
            .collect()
    }

    /// The ids `query` finds once there are `count`: messages are indexed just after sync.
    async fn finds(&self, query: &SearchQuery, count: usize) -> Vec<String> {
        for _ in 0..200 {
            let found = self.search(query).await;
            if found.len() == count {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("{count} wanted, found {:?}", self.search(query).await);
    }
}

fn signed_in(client: matrix_sdk::Client) -> SignedIn {
    SignedIn {
        session: AccountSession::new(
            SessionMeta {
                user_id: "@me:example.org".into(),
                device_id: "DEVICE".into(),
                homeserver: "https://example.org".into(),
                auth_kind: AuthKind::Password,
                oauth_client_id: None,
            },
            SessionSecrets {
                access_token: "token".into(),
                refresh_token: None,
                store_passphrase: Vec::new(),
            },
        ),
        client,
        session_id: CorrelationId::new(),
        push_rules: photon_client::PushRules::default(),
    }
}

fn factory(room: &RoomId) -> EventFactory {
    EventFactory::new().room(room).sender(user_id!("@alice:example.org"))
}

fn at(ms: u64) -> MilliSecondsSinceUnixEpoch {
    MilliSecondsSinceUnixEpoch(UInt::new_saturating(ms))
}

fn words(text: &str) -> SearchQuery {
    query(text, false)
}

fn query(text: &str, unfinished: bool) -> SearchQuery {
    SearchQuery {
        words: vec![SearchWords {
            text: text.to_owned(),
            unfinished,
        }],
        ..SearchQuery::default()
    }
}

/// Four messages in Food, a day apart, and one in General after them.
async fn talked() -> Account {
    let account = Account::new().await;
    let f = factory(food());
    let bob = user_id!("@bob:example.org");
    account
        .receives(
            JoinedRoomBuilder::new(food())
                .add_timeline_event(
                    f.text_msg("Lunch at noon?")
                        .event_id(event_id!("$noon"))
                        .server_ts(at(DAY)),
                )
                .add_timeline_event(
                    f.text_msg("a big lunch, see https://example.org/menu")
                        .sender(bob)
                        .event_id(event_id!("$menu"))
                        .server_ts(at(2 * DAY)),
                )
                .add_timeline_event(
                    f.text_msg("the big launch")
                        .event_id(event_id!("$launch"))
                        .in_thread(event_id!("$noon"), event_id!("$noon"))
                        .server_ts(at(3 * DAY)),
                )
                .add_timeline_event(
                    f.text_msg("lunches cost más")
                        .event_id(event_id!("$cost"))
                        .server_ts(at(4 * DAY)),
                ),
        )
        .await;
    account
        .receives(
            JoinedRoomBuilder::new(general()).add_timeline_event(
                factory(general())
                    .text_msg("lunch elsewhere")
                    .event_id(event_id!("$else"))
                    .server_ts(at(5 * DAY)),
            ),
        )
        .await;
    account.finds(&words("elsewhere"), 1).await;
    account.finds(&words("cost"), 1).await;
    account
}

#[tokio::test]
async fn whole_words_are_found_newest_first_in_every_room() {
    let account = talked().await;
    assert_eq!(account.search(&words("lunch")).await, ["$else", "$menu", "$noon"]);
    assert_eq!(account.search(&words("LUNCH")).await.len(), 3);
    assert_eq!(account.search(&words("más")).await, ["$cost"]);
    assert!(account.search(&words("dinner")).await.is_empty());
}

#[tokio::test]
async fn a_word_still_being_typed_finds_those_it_starts() {
    let account = talked().await;
    assert_eq!(
        account.search(&query("lunch", true)).await,
        ["$else", "$cost", "$menu", "$noon"]
    );
    assert_eq!(account.search(&query("big lun", true)).await, ["$menu"]);
}

#[tokio::test]
async fn words_together_are_found_only_together() {
    let account = talked().await;
    assert_eq!(account.search(&words("big lunch")).await, ["$menu"]);
    assert!(account.search(&words("lunch big")).await.is_empty());
}

#[tokio::test]
async fn filters_narrow_what_is_found() {
    let account = talked().await;
    let lunch = words("lunch");
    let in_food = SearchQuery {
        scope: SearchScope::Rooms(vec![food().to_string(), "!gone:example.org".to_owned()]),
        ..lunch.clone()
    };
    assert_eq!(account.search(&in_food).await, ["$menu", "$noon"]);

    let both = SearchQuery {
        scope: SearchScope::Rooms(vec![food().to_string(), general().to_string()]),
        ..lunch.clone()
    };
    assert_eq!(account.search(&both).await, ["$else", "$menu", "$noon"]);

    let from_bob = SearchQuery {
        senders: vec![BOB.to_owned()],
        ..SearchQuery::default()
    };
    assert_eq!(account.search(&from_bob).await, ["$menu"]);

    let link = SearchQuery {
        has: vec![Holds::Link],
        ..SearchQuery::default()
    };
    assert_eq!(account.search(&link).await, ["$menu"]);

    let in_thread = SearchQuery {
        in_thread: true,
        ..SearchQuery::default()
    };
    assert_eq!(account.search(&in_thread).await, ["$launch"]);

    let dated = SearchQuery {
        from_ms: Some(2 * DAY),
        until_ms: Some(4 * DAY),
        ..SearchQuery::default()
    };
    assert_eq!(account.search(&dated).await, ["$launch", "$menu"]);
}

#[tokio::test]
async fn a_result_in_a_thread_names_its_root() {
    let account = talked().await;
    let page = search_messages(&account.signed_in, &words("launch"), 0)
        .await
        .expect("a search");
    assert_eq!(page.hits[0].thread_root.as_deref(), Some("$noon"));
    assert_eq!(page.hits[0].room_id, food().as_str());
    assert_eq!(page.hits[0].sent_ms, 3 * DAY);
    assert_eq!(page.next, None);
}

#[tokio::test]
async fn an_edited_message_is_found_by_what_it_says_now() {
    let account = talked().await;
    let edit = factory(food())
        .text_msg("* Dinner at eight?")
        .edit(
            event_id!("$noon"),
            RoomMessageEventContentWithoutRelation::text_plain("Dinner at eight?"),
        )
        .event_id(event_id!("$edit"))
        .server_ts(at(6 * DAY));
    account
        .receives(JoinedRoomBuilder::new(food()).add_timeline_event(edit))
        .await;

    assert_eq!(account.finds(&words("dinner"), 1).await, ["$noon"]);
    assert!(account.search(&words("noon")).await.is_empty());
    let page = search_messages(&account.signed_in, &words("dinner"), 0)
        .await
        .expect("a search");
    assert_eq!(page.hits[0].text, "Dinner at eight?");
    assert_eq!(page.hits[0].sent_ms, DAY);
}

#[tokio::test]
async fn a_deleted_message_is_not_found() {
    let account = talked().await;
    let gone = factory(food())
        .redaction(event_id!("$noon"))
        .event_id(event_id!("$gone"));
    account
        .receives(JoinedRoomBuilder::new(food()).add_timeline_event(gone))
        .await;
    account.finds(&words("noon"), 0).await;
}

#[tokio::test]
async fn nothing_said_lies_on_the_disk_in_the_clear() {
    let account = talked().await;
    let mut read = 0_usize;
    for file in files(account.store.path()) {
        let bytes = std::fs::read(&file).expect("a file");
        read += bytes.len();
        assert!(
            !bytes.windows(5).any(|part| part.eq_ignore_ascii_case(b"lunch")),
            "{} holds what was said",
            file.display()
        );
    }
    assert!(read > 0, "the index is not on disk");
}

fn files(directory: &Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(directory)
        .expect("a directory")
        .flatten()
        .flat_map(|entry| {
            let path = entry.path();
            if path.is_dir() { files(&path) } else { vec![path] }
        })
        .collect()
}

#[tokio::test]
async fn clearing_the_index_empties_it_and_new_messages_are_found_after() {
    let account = talked().await;
    assert!(index_state(account.store.path()).bytes > 0);

    clear_index(&account.signed_in, account.store.path())
        .await
        .expect("cleared");

    assert!(account.search(&words("lunch")).await.is_empty());
    assert_eq!(index_state(account.store.path()).bytes, 0);
    let after = factory(food())
        .text_msg("lunch again")
        .event_id(event_id!("$again"));
    account
        .receives(JoinedRoomBuilder::new(food()).add_timeline_event(after))
        .await;
    assert_eq!(account.finds(&words("lunch"), 1).await, ["$again"]);
}

/// SC-010: a search over 10,000 messages answers within a second, page after page.
#[tokio::test]
async fn ten_thousand_messages_are_searched_within_a_second() {
    const MESSAGES: u64 = 10_000;
    let account = Account::new().await;
    let f = factory(food());
    for batch in 0..20_u64 {
        let mut room = JoinedRoomBuilder::new(food());
        for index in batch * 500..(batch + 1) * 500 {
            let id = EventId::parse(format!("$e{index}")).expect("an id");
            let say = if index % 100 == 0 { "needle" } else { "hay" };
            room = room.add_timeline_event(
                f.text_msg(format!("message {index} with some {say} in it"))
                    .event_id(&id)
                    .server_ts(at(index * 1000)),
            );
        }
        account.receives(room).await;
    }
    account.finds(&words("9999"), 1).await;

    let started = Instant::now();
    let first = search_messages(&account.signed_in, &words("needle"), 0)
        .await
        .expect("a search");
    let taken = started.elapsed();
    println!("first page in {taken:?}, index {} bytes", index_state(account.store.path()).bytes);
    assert!(taken < Duration::from_secs(1), "took {taken:?}");

    let mut found = first.hits.len();
    let mut next = first.next;
    while let Some(skip) = next {
        let page = search_messages(&account.signed_in, &words("needle"), skip)
            .await
            .expect("a page");
        found += page.hits.len();
        next = page.next;
    }
    assert_eq!(u64::try_from(found), Ok(MESSAGES / 100));
}
