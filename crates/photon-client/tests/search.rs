#![recursion_limit = "256"]
//! Searching messages over the index on this device's disk, against a mock homeserver.

#![allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::Path;
use std::time::Duration;
use std::time::Instant;

use matrix_sdk::media::{MediaFormat, MediaRequestParameters};
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation;
use matrix_sdk::ruma::{EventId, MilliSecondsSinceUnixEpoch, RoomId, UInt, event_id, room_id, user_id};
use matrix_sdk::search_index::SearchIndexStoreKind;
use matrix_sdk::test_utils::mocks::{MatrixMockServer, RoomMessagesResponseTemplate};
use matrix_sdk_test::{JoinedRoomBuilder, event_factory::EventFactory};
use matrix_sdk_base::RoomInfoNotableUpdateReasons;
use matrix_sdk_base::latest_event::LatestEventValue;
use matrix_sdk_base::media::store::IgnoreMediaRetentionPolicy;
use photon_client::{
    AccountSession, AuthKind, CorrelationId, Decryption, Holds, KeepBack, SearchQuery, SearchScope, SearchWords,
    SessionMeta, SessionSecrets, SignedIn, clear_index, forget_expired, index_state, read_older, search_messages,
    search_kept,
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
        missed_keys: photon_client::MissedKeys::default(),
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

/// What a browser does, which has no index.
#[tokio::test]
async fn a_search_without_the_index_finds_the_same() {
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
    account.finds(&words("dinner"), 1).await;

    let queries = [
        words("LUNCH"),
        words("noon"),
        words("dinner"),
        words("big lunch"),
        words("lunch big"),
        query("lun", true),
        query("big lun", true),
        SearchQuery {
            scope: SearchScope::Rooms(vec![food().to_string()]),
            ..words("lunch")
        },
        SearchQuery {
            senders: vec![BOB.to_owned()],
            ..SearchQuery::default()
        },
        SearchQuery {
            has: vec![Holds::Link],
            ..SearchQuery::default()
        },
        SearchQuery {
            in_thread: true,
            ..SearchQuery::default()
        },
        SearchQuery {
            from_ms: Some(2 * DAY),
            until_ms: Some(4 * DAY),
            ..SearchQuery::default()
        },
    ];
    for query in queries {
        let kept = search_kept(&account.signed_in, &query, 0).await;
        let indexed = search_messages(&account.signed_in, &query, 0).await;
        assert_eq!(kept.expect("a search"), indexed.expect("a search"), "{query:?}");
    }
}

#[tokio::test]
async fn a_search_without_the_index_goes_on_where_a_page_ended() {
    let account = Account::new().await;
    let f = factory(food());
    let mut room = JoinedRoomBuilder::new(food());
    for day in 1..=25 {
        let id = EventId::parse(format!("$day{day}")).expect("an id");
        let said = f.text_msg("lunch").event_id(&id).server_ts(at(day * DAY));
        room = room.add_timeline_event(said);
    }
    account.receives(room).await;

    let first = search_kept(&account.signed_in, &words("lunch"), 0).await.expect("a search");
    assert_eq!(first.hits.len(), 20);
    assert_eq!(first.hits[0].event_id, "$day25");
    let next = first.next.expect("more");
    let rest = search_kept(&account.signed_in, &words("lunch"), next).await.expect("a search");
    assert_eq!(rest.hits.len(), 5);
    assert_eq!(rest.hits[4].event_id, "$day1");
    assert_eq!(rest.next, None);
}

#[tokio::test]
async fn a_result_says_when_it_was_not_encrypted_though_the_room_is() {
    let account = talked().await;
    account
        .server
        .mock_room_state_encryption()
        .plain()
        .mount()
        .await;
    let marks = async |text: &str| {
        let page = search_messages(&account.signed_in, &words(text), 0).await;
        let hits = page.expect("a search").hits;
        hits.into_iter().map(|hit| hit.decryption).collect::<Vec<_>>()
    };
    assert_eq!(marks("noon").await, [Decryption::Plain]);
    let encryption = factory(food()).room_encryption();
    account
        .receives(JoinedRoomBuilder::new(food()).add_state_event(encryption))
        .await;

    assert_eq!(marks("noon").await, [Decryption::SentInClear]);
    let elsewhere = marks("elsewhere").await;
    assert_eq!(elsewhere, [Decryption::Plain], "that room is not encrypted");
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

/// The account's own message and one by Alice in Food, with reactions to both, and one in
/// General.
async fn reacted() -> Account {
    let account = Account::new().await;
    let me = user_id!("@me:example.org");
    let bob = user_id!("@bob:example.org");
    let f = factory(food());
    let g = factory(general());
    let mine = f.text_msg("Lunch at noon?").sender(me).event_id(event_id!("$mine"));
    let hers = f.text_msg("Dinner?").event_id(event_id!("$hers"));
    let food_events = JoinedRoomBuilder::new(food())
        .add_timeline_event(mine.server_ts(at(DAY)))
        .add_timeline_event(hers.server_ts(at(DAY)))
        .add_timeline_event(f.reaction(event_id!("$mine"), "👍").event_id(event_id!("$r1")).server_ts(at(2 * DAY)))
        .add_timeline_event(f.reaction(event_id!("$hers"), "👎").sender(bob).event_id(event_id!("$r2")).server_ts(at(3 * DAY)))
        .add_timeline_event(f.reaction(event_id!("$mine"), "🎉").sender(bob).event_id(event_id!("$r3")).server_ts(at(5 * DAY)))
        .add_timeline_event(f.reaction(event_id!("$mine"), "🙂").sender(me).event_id(event_id!("$r4")).server_ts(at(6 * DAY)))
        .add_timeline_event(f.reaction(event_id!("$unknown"), "❓").event_id(event_id!("$r5")).server_ts(at(7 * DAY)));
    account.receives(food_events).await;
    let mine = g.text_msg("Anyone?").sender(me).event_id(event_id!("$also"));
    let general_events = JoinedRoomBuilder::new(general())
        .add_timeline_event(mine.server_ts(at(DAY)))
        .add_timeline_event(g.reaction(event_id!("$also"), "👋").event_id(event_id!("$r6")).server_ts(at(4 * DAY)));
    account.receives(general_events).await;
    account
}

fn to_me() -> SearchQuery {
    SearchQuery {
        reacted_to: vec!["@me:example.org".to_owned()],
        ..SearchQuery::default()
    }
}

impl Account {
    /// What was reacted with, once there are `count` reactions.
    async fn reactions(&self, query: &SearchQuery, count: usize) -> Vec<String> {
        self.finds(query, count).await;
        let page = search_messages(&self.signed_in, query, 0).await;
        let hits = page.expect("a search").hits.into_iter();
        hits.filter_map(|hit| hit.reaction).collect()
    }
}

#[tokio::test]
async fn reactions_by_others_to_my_messages_are_found_newest_first() {
    let account = reacted().await;
    assert_eq!(account.reactions(&to_me(), 3).await, ["🎉", "👋", "👍"]);
    let page = search_messages(&account.signed_in, &to_me(), 0)
        .await
        .expect("a search");
    let newest = &page.hits[0];
    assert_eq!(newest.event_id, "$mine");
    assert_eq!(newest.sender.user_id, BOB);
    assert_eq!(newest.sent_ms, 5 * DAY);
    assert_eq!(newest.text, "Lunch at noon?");
    assert_eq!(page.next, None);
}

#[tokio::test]
async fn filters_narrow_reactions_too() {
    let account = reacted().await;
    account.finds(&to_me(), 3).await;
    let by_bob = SearchQuery {
        senders: vec![BOB.to_owned()],
        ..to_me()
    };
    assert_eq!(account.reactions(&by_bob, 1).await, ["🎉"]);
    let in_general = SearchQuery {
        scope: SearchScope::Rooms(vec![general().to_string()]),
        ..to_me()
    };
    assert_eq!(account.reactions(&in_general, 1).await, ["👋"]);
    let dated = SearchQuery {
        until_ms: Some(4 * DAY),
        ..to_me()
    };
    assert_eq!(account.reactions(&dated, 1).await, ["👍"]);
    let said = SearchQuery {
        reacted_to: to_me().reacted_to,
        ..words("lunch")
    };
    assert_eq!(account.reactions(&said, 2).await, ["🎉", "👍"]);
}

#[tokio::test]
async fn a_reaction_taken_back_is_not_found() {
    let account = reacted().await;
    account.finds(&to_me(), 3).await;
    let gone = factory(food())
        .redaction(event_id!("$r1"))
        .event_id(event_id!("$gone"));
    account
        .receives(JoinedRoomBuilder::new(food()).add_timeline_event(gone))
        .await;
    assert_eq!(account.reactions(&to_me(), 2).await, ["🎉", "👋"]);
}

#[tokio::test]
async fn a_reaction_shows_what_the_message_says_now() {
    let account = reacted().await;
    let edit = factory(food())
        .text_msg("* Lunch at one?")
        .sender(user_id!("@me:example.org"))
        .edit(
            event_id!("$mine"),
            RoomMessageEventContentWithoutRelation::text_plain("Lunch at one?"),
        )
        .event_id(event_id!("$edit"))
        .server_ts(at(6 * DAY));
    account
        .receives(JoinedRoomBuilder::new(food()).add_timeline_event(edit))
        .await;
    let now = SearchQuery {
        reacted_to: to_me().reacted_to,
        ..words("one")
    };
    assert_eq!(account.reactions(&now, 2).await, ["🎉", "👍"]);
}

/// A message of the account's and one by Alice in Food, and what was said to each. None of it
/// mentions anyone.
async fn answered() -> Account {
    let account = Account::new().await;
    let me = user_id!("@me:example.org");
    let bob = user_id!("@bob:example.org");
    let f = factory(food());
    let (mine, hers) = (event_id!("$mine"), event_id!("$hers"));
    let events = [
        f.text_msg("Lunch?").sender(me).event_id(mine),
        f.text_msg("Dinner?").event_id(hers),
        f.text_msg("Yes!").reply_to(mine).event_id(event_id!("$yes")),
        f.text_msg("No.").sender(bob).reply_to(hers).event_id(event_id!("$no")),
        f.text_msg("I mean today").sender(me).reply_to(mine).event_id(event_id!("$self")),
        f.text_msg("Where?").sender(bob).in_thread(mine, mine).event_id(event_id!("$where")),
        f.text_msg("Here").sender(me).in_thread(hers, hers).event_id(event_id!("$here")),
        // It names the message before it only for apps without threads.
        f.text_msg("There").sender(bob).in_thread(hers, event_id!("$here")).event_id(event_id!("$there")),
        f.text_msg("Why here?").sender(bob).in_thread_reply(hers, event_id!("$here")).event_id(event_id!("$why")),
        f.text_msg("Who?").reply_to(event_id!("$unknown")).event_id(event_id!("$who")),
    ];
    let mut room = JoinedRoomBuilder::new(food());
    for (day, event) in (1_u64..).zip(events) {
        room = room.add_timeline_event(event.server_ts(at(day.saturating_mul(DAY))));
    }
    account.receives(room).await;
    account
}

fn answers_to_me() -> SearchQuery {
    SearchQuery {
        replied_to: vec!["@me:example.org".to_owned()],
        ..SearchQuery::default()
    }
}

#[tokio::test]
async fn answers_by_others_to_my_messages_and_threads_are_found() {
    let account = answered().await;
    assert_eq!(account.finds(&answers_to_me(), 3).await, ["$why", "$where", "$yes"]);
    let by_bob_there = SearchQuery {
        senders: vec![BOB.to_owned()],
        replied_to: answers_to_me().replied_to,
        ..words("here")
    };
    assert_eq!(account.search(&by_bob_there).await, ["$why"]);
}

#[tokio::test]
async fn an_answer_counts_after_what_it_answers_was_deleted() {
    let account = answered().await;
    account.finds(&answers_to_me(), 3).await;
    let gone = factory(food())
        .redaction(event_id!("$mine"))
        .sender(user_id!("@me:example.org"))
        .event_id(event_id!("$gone"));
    account
        .receives(JoinedRoomBuilder::new(food()).add_timeline_event(gone))
        .await;
    assert_eq!(account.finds(&answers_to_me(), 3).await, ["$why", "$where", "$yes"]);
}

fn days_ago(days: u64) -> MilliSecondsSinceUnixEpoch {
    let ago = std::time::SystemTime::now().checked_sub(Duration::from_hours(days.saturating_mul(24)));
    ago.and_then(MilliSecondsSinceUnixEpoch::from_system_time).expect("a time")
}

/// Food with a message of today, and older ones 200, 400 and 600 days old a page each.
async fn with_a_long_past() -> Account {
    let account = Account::new().await;
    let bob = EventFactory::new().room(food()).sender(user_id!("@bob:example.org"));
    for (token, next, event, days) in [
        ("p1", Some("p2"), event_id!("$200"), 200),
        ("p2", Some("p3"), event_id!("$400"), 400),
        ("p3", None, event_id!("$600"), 600),
    ] {
        let sent = bob.text_msg("cheese").event_id(event).server_ts(days_ago(days));
        let page = RoomMessagesResponseTemplate::default().events(vec![sent]);
        let page = match next {
            Some(next) => page.end_token(next),
            None => page,
        };
        account
            .server
            .mock_room_messages()
            .match_from(token)
            .ok(page)
            .mount()
            .await;
    }
    account
        .receives(
            JoinedRoomBuilder::new(food())
                .add_timeline_event(
                    bob.text_msg("cheese").event_id(event_id!("$0")).server_ts(days_ago(0)),
                )
                .set_timeline_limited()
                .set_timeline_prev_batch("p1"),
        )
        .await;
    account
}

#[tokio::test(flavor = "multi_thread")]
async fn a_year_is_read_back_and_no_further() {
    let account = with_a_long_past().await;
    read_older(&account.signed_in, account.store.path(), KeepBack::Year, |_| false).await;
    // The page that is a year old is read, as only its messages tell how old it is.
    assert_eq!(account.finds(&words("cheese"), 3).await, ["$0", "$200", "$400"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn everything_is_read_back_to_the_start_also_after_a_year_was() {
    let account = with_a_long_past().await;
    let store = account.store.path();
    read_older(&account.signed_in, store, KeepBack::Year, |_| false).await;
    read_older(&account.signed_in, store, KeepBack::Everything, |_| false).await;
    let all = ["$0", "$200", "$400", "$600"];
    assert_eq!(account.finds(&words("cheese"), 4).await, all);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_older_is_read_for_three_months_or_into_an_open_room() {
    let account = with_a_long_past().await;
    let store = account.store.path();
    read_older(&account.signed_in, store, KeepBack::Quarter, |_| false).await;
    read_older(&account.signed_in, store, KeepBack::Year, |room| room == food()).await;
    assert_eq!(account.finds(&words("cheese"), 1).await, ["$0"]);
}

/// An account whose homeserver deletes messages of Food after a week. Food holds an old message
/// that was changed, an old picture and a new message; General holds an old message.
async fn with_expired_messages() -> Account {
    let account = Account::new().await;
    let answers = |path: &str, body: serde_json::Value| {
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path_regex(path))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(body))
            .mount(account.server.server())
    };
    answers("/retention/configuration$", serde_json::json!({ "policies": {}, "limits": {} })).await;
    let week = serde_json::json!({ "max_lifetime": 7 * DAY });
    answers("/rooms/!food:example.org/state/m.room.retention/$", week).await;
    let bob = factory(food()).sender(user_id!("@bob:example.org"));
    let new = bob.text_msg("cheese today").event_id(event_id!("$new")).server_ts(days_ago(1));
    // The homeserver no longer gives out the old ones.
    account
        .server
        .mock_room_messages()
        .ok(RoomMessagesResponseTemplate::default().events(vec![new]))
        .mount()
        .await;
    let new = bob.text_msg("cheese today").event_id(event_id!("$new")).server_ts(days_ago(1));
    let edit = RoomMessageEventContentWithoutRelation::text_plain("old cheese");
    account
        .receives(
            JoinedRoomBuilder::new(food())
                .add_timeline_event(
                    bob.text_msg("old chese").event_id(event_id!("$old")).server_ts(days_ago(10)),
                )
                .add_timeline_event(
                    bob.text_msg("* old cheese")
                        .edit(event_id!("$old"), edit)
                        .event_id(event_id!("$edit"))
                        .server_ts(days_ago(9)),
                )
                .add_timeline_event(
                    bob.image("cheese.png".to_owned(), PICTURE.into())
                        .event_id(event_id!("$picture"))
                        .server_ts(days_ago(8)),
                )
                .add_timeline_event(new),
        )
        .await;
    let elsewhere = factory(general())
        .text_msg("cheese elsewhere")
        .event_id(event_id!("$else"))
        .server_ts(days_ago(20));
    account.receives(JoinedRoomBuilder::new(general()).add_timeline_event(elsewhere)).await;
    let store = account.signed_in.client.media_store().lock().await.expect("a store");
    store
        .add_media_content(&picture(), b"pixels".to_vec(), IgnoreMediaRetentionPolicy::No)
        .await
        .expect("kept");
    drop(store);
    assert!(account.has_picture().await);
    account.finds(&words("cheese"), 4).await;
    account
}

const PICTURE: &str = "mxc://example.org/cheese";

fn picture() -> MediaRequestParameters {
    MediaRequestParameters {
        source: MediaSource::Plain(PICTURE.into()),
        format: MediaFormat::File,
    }
}

impl Account {
    /// The ids of the messages of `room` kept on this device.
    async fn kept(&self, room: &RoomId) -> Vec<String> {
        let events = self.signed_in.client.event_cache().expect("a cache");
        let (cache, _running) = events.room(room).await.expect("the room");
        let kept = cache.events().await.expect("its messages");
        kept.iter().filter_map(|event| Some(event.event_id()?.to_string())).collect()
    }

    /// How many entries for `word` the index itself has in `room`.
    async fn index_holds(&self, room: &RoomId, word: &str) -> usize {
        let room = self.signed_in.client.get_room(room).expect("the room");
        room.search(word, 10, None).await.expect("a search").total_count
    }

    async fn has_picture(&self) -> bool {
        let store = self.signed_in.client.media_store().lock().await.expect("a store");
        store.get_media_content(&picture()).await.expect("read").is_some()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn messages_older_than_their_room_keeps_them_leave_this_device() {
    let account = with_expired_messages().await;
    let open = forget_expired(&account.signed_in, None, |_| false).await;
    assert!(open.is_empty(), "{open:?} were left out");
    assert_eq!(account.kept(food()).await, ["$new"]);
    assert!(!account.has_picture().await, "the old picture is still here");
    assert_eq!(account.finds(&words("cheese"), 2).await, ["$new", "$else"]);
    assert_eq!(account.index_holds(food(), "cheese").await, 1);
    assert_eq!(account.kept(general()).await, ["$else"], "that room keeps its messages");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_open_room_is_named_and_left_until_it_is_closed() {
    let account = with_expired_messages().await;
    let open = forget_expired(&account.signed_in, None, |room| room == food()).await;
    assert_eq!(open, [food().as_str()]);
    assert_eq!(account.kept(food()).await.len(), 4);
    assert!(forget_expired(&account.signed_in, Some(&open), |_| false).await.is_empty());
    assert_eq!(account.kept(food()).await, ["$new"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_deleted_when_the_homeserver_does_not_say_it_deletes() {
    let account = talked().await;
    assert!(forget_expired(&account.signed_in, None, |_| false).await.is_empty());
    assert_eq!(account.kept(food()).await.len(), 4);
}

/// The room's own record holds its newest message as well.
#[tokio::test(flavor = "multi_thread")]
async fn the_newest_message_of_a_quiet_room_goes_too_but_not_its_time() {
    let account = with_expired_messages().await;
    let client = &account.signed_in.client;
    let room = client.get_room(food()).expect("the room");
    let sent = days_ago(30);
    let old = factory(food())
        .sender(user_id!("@bob:example.org"))
        .text_msg("cheese of old")
        .event_id(event_id!("$last"))
        .server_ts(sent)
        .into_event();
    room.update_and_save_room_info(|mut info| {
        info.set_latest_event(LatestEventValue::Remote(old));
        (info, RoomInfoNotableUpdateReasons::empty())
    })
    .await
    .expect("saved");
    forget_expired(&account.signed_in, None, |_| false).await;
    let left = room.latest_event();
    assert_eq!(left.timestamp(), Some(sent));
    assert!(!format!("{:?}", room.clone_info()).contains("cheese of old"));
    let LatestEventValue::Remote(left) = left else {
        panic!("another newest message");
    };
    assert!(!left.raw().json().get().contains("cheese"));
}
