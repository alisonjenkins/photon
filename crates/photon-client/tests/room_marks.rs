#![recursion_limit = "256"]
#![allow(clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::unwrap_used)]
#![cfg(not(target_arch = "wasm32"))]
//! Favourite, low priority, and read or unread marks: what this account sends for each, and
//! how the room list reads them back.

mod homeserver;

use matrix_sdk::ruma::events::AnyRoomAccountDataEvent;
use matrix_sdk::ruma::events::AnySyncStateEvent;
use matrix_sdk::ruma::events::tag::{TagInfo, TagName, Tags};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{RoomVersionId, event_id, room_id, user_id};
use matrix_sdk::test_utils::mocks::MatrixMockServer;
use matrix_sdk_test::JoinedRoomBuilder;
use matrix_sdk_test::event_factory::EventFactory;
use photon_client::{
    PasswordCredentials, RoomMarkError, RoomMarks, RoomSummary, RoomTag, RoomVersions, SignedIn,
    TimelineHandle, mark_room_read, mark_room_unread, mark_unread_from, order_space, place_room,
    set_own_section,
    set_room_archived, set_room_tag, sign_in_with_password,
};
use photon_api::room_menu::Place;
use photon_platform::fake::FakeSecretStore;
use serde_json::json;
use wiremock::ResponseTemplate;
use wiremock::matchers::{method, path_regex};

const ROOM: &str = "!marks:example.org";
const UNREAD_FROM: &str = "com.alisonjenkins.photon.unread_from";

struct Alice {
    session: SignedIn,
    server: MatrixMockServer,
    _store: tempfile::TempDir,
}

/// Alice signed in, in [`ROOM`] as `room` builds it, on a homeserver that takes every mark.
async fn alice(build: impl FnOnce(JoinedRoomBuilder) -> JoinedRoomBuilder) -> Alice {
    let store = tempfile::tempdir().unwrap();
    let server = homeserver::password_homeserver("syt_marks", "MARKSDEV").await;
    let session = sign_in_with_password(
        &PasswordCredentials {
            homeserver: &server.uri(),
            username: "alice",
            password: "hunter2",
        },
        "Photon",
        &FakeSecretStore::default(),
        &store.path().join("store"),
    )
    .await
    .expect("sign in");
    for (verb, path) in [
        ("PUT", r"/rooms/.*/tags/"),
        ("DELETE", r"/rooms/.*/tags/"),
        ("PUT", r"/rooms/.*/account_data/"),
        ("POST", r"/rooms/.*/read_markers"),
    ] {
        wiremock::Mock::given(method(verb))
            .and(path_regex(path))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(server.server())
            .await;
    }
    let room = build(JoinedRoomBuilder::new(room_id!("!marks:example.org")));
    server.sync_room(&session.client, room).await;
    Alice {
        session,
        server,
        _store: store,
    }
}

impl Alice {
    /// What was asked about the room's marks since signing in: the method, the end of the path
    /// and the body.
    async fn asked(&self) -> Vec<(String, String, serde_json::Value)> {
        self.server
            .server()
            .received_requests()
            .await
            .expect("requests are recorded")
            .iter()
            .filter(|request| {
                ["/tags/", "/account_data/", "/read_markers"]
                    .iter()
                    .any(|part| request.url.path().contains(part))
                    && request.url.path().contains("/rooms/")
            })
            .map(|request| {
                let path = request.url.path();
                (
                    request.method.to_string(),
                    path.rsplit('/').next().unwrap_or_default().to_owned(),
                    serde_json::from_slice(&request.body).unwrap_or_default(),
                )
            })
            .collect()
    }

    async fn marks(&self) -> RoomMarks {
        self.summary().await.marks
    }

    async fn summary(&self) -> RoomSummary {
        let room = self
            .session
            .client
            .get_room(room_id!("!marks:example.org"))
            .expect("alice is in the room");
        RoomSummary::from_room(&room).await
    }
}

fn tags(names: &[TagName]) -> Tags {
    names
        .iter()
        .map(|name| (name.clone(), TagInfo::new()))
        .collect()
}

fn steps(asked: &[(String, String, serde_json::Value)]) -> Vec<(&str, &str)> {
    asked
        .iter()
        .map(|(verb, end, _)| (verb.as_str(), end.as_str()))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_favourite_made_low_priority_is_a_favourite_no_more() {
    let f = EventFactory::new();
    let alice = alice(|room| room.add_account_data(f.tag(tags(&[TagName::Favorite])))).await;
    assert_eq!(alice.marks().await.tag, RoomTag::Favourite);

    set_room_tag(&alice.session, ROOM, RoomTag::LowPriority)
        .await
        .expect("tagged");
    assert_eq!(
        steps(&alice.asked().await),
        [("PUT", "m.lowpriority"), ("DELETE", "m.favourite")]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_tag_takes_away_each_tag_the_room_has() {
    let f = EventFactory::new();
    let both = tags(&[TagName::Favorite, TagName::LowPriority]);
    let alice = alice(|room| room.add_account_data(f.tag(both))).await;
    assert_eq!(alice.marks().await.tag, RoomTag::Favourite);

    set_room_tag(&alice.session, ROOM, RoomTag::None)
        .await
        .expect("untagged");
    assert_eq!(
        steps(&alice.asked().await),
        [("DELETE", "m.favourite"), ("DELETE", "m.lowpriority")]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_room_is_marked_unread() {
    let alice = alice(|room| room).await;
    assert!(!alice.marks().await.unread);
    mark_room_unread(&alice.session, ROOM)
        .await
        .expect("marked");
    let asked = alice.asked().await;
    let [(verb, _, body)] = asked.as_slice() else {
        panic!("{asked:?}");
    };
    assert_eq!(verb, "PUT");
    assert_eq!(body["unread"], true, "{body}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reading_a_room_never_opened_moves_its_receipt_to_the_newest_message() {
    let f = EventFactory::new()
        .room(room_id!("!marks:example.org"))
        .sender(user_id!("@bob:example.org"));
    let alice = alice(|room| {
        room.add_timeline_event(f.text_msg("one").event_id(event_id!("$1")))
            .add_timeline_event(f.text_msg("two").event_id(event_id!("$2")))
            .add_account_data(f.marked_unread(true))
    })
    .await;
    assert!(alice.marks().await.unread);

    mark_room_read(&alice.session, ROOM, false).await.expect("read");
    let asked = alice.asked().await;
    let markers = asked
        .iter()
        .find(|(_, end, _)| end == "read_markers")
        .expect("a receipt went out");
    assert_eq!(markers.2["m.read"], "$2", "{asked:?}");
    assert_eq!(markers.2["m.fully_read"], "$2", "{asked:?}");
    assert!(
        asked
            .iter()
            .any(|(verb, _, body)| verb == "PUT" && body["unread"] == false),
        "the unread mark stayed: {asked:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_room_marked_unread_after_it_was_read_loses_the_mark_when_read_again() {
    let f = EventFactory::new().room(room_id!("!marks:example.org"));
    let me = user_id!("@alice:example.org");
    let alice = alice(|room| {
        room.add_timeline_event(
            f.text_msg("one")
                .sender(user_id!("@bob:example.org"))
                .event_id(event_id!("$1")),
        )
        .add_receipt(
            f.read_receipts()
                .add(
                    event_id!("$1"),
                    me,
                    matrix_sdk::ruma::events::receipt::ReceiptType::Read,
                    matrix_sdk::ruma::events::receipt::ReceiptThread::Unthreaded,
                )
                .into_event(),
        )
        .add_account_data(f.fully_read(event_id!("$1")))
        .add_account_data(f.marked_unread(true))
    })
    .await;

    mark_room_read(&alice.session, ROOM, false).await.expect("read");
    let asked = alice.asked().await;
    assert!(
        asked
            .iter()
            .any(|(verb, _, body)| verb == "PUT" && body["unread"] == false),
        "the unread mark stayed: {asked:?}"
    );
}

/// [`ROOM`]'s own data saying it is unread from `$1`, as a sync brings it.
fn unread_from_one() -> Raw<AnyRoomAccountDataEvent> {
    Raw::new(&json!({ "type": UNREAD_FROM, "content": { "event_id": "$1" } }))
        .expect("json")
        .cast_unchecked()
}

async fn opened_unread_from(alice: &Alice) -> Option<String> {
    TimelineHandle::open_by_id(&alice.session, ROOM, &alice.session.session_id)
        .await
        .expect("opened")
        .unread_from
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_room_marked_unread_from_a_message_says_so_when_it_is_opened() {
    let f = EventFactory::new();
    let alice = alice(|room| {
        room.add_account_data(unread_from_one())
            .add_account_data(f.marked_unread(true))
    })
    .await;
    assert_eq!(opened_unread_from(&alice).await.as_deref(), Some("$1"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_room_is_marked_unread_from_a_message() {
    let alice = alice(|room| room).await;
    mark_unread_from(&alice.session, ROOM, "$2")
        .await
        .expect("marked");
    let asked = alice.asked().await;
    let [(_, first, from), (_, second, unread)] = asked.as_slice() else {
        panic!("{asked:?}");
    };
    assert_eq!((first.as_str(), &from["event_id"]), (UNREAD_FROM, &json!("$2")));
    assert_eq!(unread["unread"], true, "{second}: {unread}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_room_another_client_read_since_is_not_unread_from_anywhere() {
    let f = EventFactory::new();
    let alice = alice(|room| {
        room.add_account_data(unread_from_one())
            .add_account_data(f.marked_unread(false))
    })
    .await;
    assert_eq!(opened_unread_from(&alice).await, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reading_a_room_or_marking_all_of_it_unread_forgets_from_where() {
    let alice = alice(|room| room.add_account_data(unread_from_one())).await;
    let forgotten = |asked: &[(String, String, serde_json::Value)]| {
        asked
            .iter()
            .filter(|(_, end, body)| end == UNREAD_FROM && *body == json!({}))
            .count()
    };
    mark_room_read(&alice.session, ROOM, false).await.expect("read");
    assert_eq!(forgotten(&alice.asked().await), 1);
    mark_room_unread(&alice.session, ROOM).await.expect("marked");
    assert_eq!(forgotten(&alice.asked().await), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_room_the_account_does_not_know_is_refused_before_anything_is_sent() {
    let alice = alice(|room| room).await;
    for room in ["!nowhere:example.org", "not a room"] {
        for result in [
            set_room_tag(&alice.session, room, RoomTag::Favourite).await,
            mark_room_read(&alice.session, room, false).await,
            mark_room_unread(&alice.session, room).await,
            mark_unread_from(&alice.session, room, "$1").await,
        ] {
            assert!(
                matches!(&result, Err(RoomMarkError::UnknownRoom { room_id }) if room_id == room),
                "{result:?}"
            );
        }
    }
    assert!(alice.asked().await.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_room_read_in_private_tells_nobody_else() {
    let f = EventFactory::new()
        .room(room_id!("!marks:example.org"))
        .sender(user_id!("@bob:example.org"));
    let alice =
        alice(|room| room.add_timeline_event(f.text_msg("one").event_id(event_id!("$1")))).await;

    mark_room_read(&alice.session, ROOM, true).await.expect("read");
    let asked = alice.asked().await;
    let markers = asked
        .iter()
        .find(|(_, end, _)| end == "read_markers")
        .expect("a receipt went out");
    assert_eq!(markers.2["m.read.private"], "$1", "{asked:?}");
    assert!(markers.2.get("m.read").is_none(), "{asked:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_upgraded_room_names_the_rooms_before_and_after_it() {
    let f = EventFactory::new().sender(user_id!("@bob:example.org"));
    let plain = alice(|room| room).await;
    assert_eq!(plain.summary().await.versions, RoomVersions::default());

    let create = f
        .create(user_id!("@bob:example.org"), RoomVersionId::V11)
        .predecessor(room_id!("!before:example.org"));
    let upgraded = alice(|room| {
        room.add_state_event(create)
            .add_state_event(f.room_tombstone("Moved", room_id!("!after:example.org")))
    })
    .await;
    assert_eq!(
        upgraded.summary().await.versions,
        RoomVersions {
            before: Some("!before:example.org".to_owned()),
            after: Some("!after:example.org".to_owned()),
        }
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_archived_room_is_tagged_with_a_time_and_brought_back_without_it() {
    let f = EventFactory::new();
    let far = "u.com.alisonjenkins.photon.archived.99999999999999";
    let alice = alice(|room| room.add_account_data(f.tag(tags(&[TagName::from(far)])))).await;
    assert!(alice.marks().await.archived);

    set_room_archived(&alice.session, ROOM, false)
        .await
        .expect("brought back");
    assert_eq!(steps(&alice.asked().await), [("DELETE", far)]);

    set_room_archived(&alice.session, ROOM, true)
        .await
        .expect("archived");
    let asked = alice.asked().await;
    let [_, (put, tag, _), (delete, old, _)] = asked.as_slice() else {
        panic!("{asked:?}");
    };
    assert_eq!((put.as_str(), delete.as_str(), old.as_str()), ("PUT", "DELETE", far));
    let at = tag.strip_prefix("u.com.alisonjenkins.photon.archived.");
    assert!(at.is_some_and(|at| at.parse::<u64>().is_ok()), "{tag}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_room_whose_archive_tag_is_not_a_time_is_not_archived() {
    let f = EventFactory::new();
    let odd = tags(&[
        TagName::from("u.com.alisonjenkins.photon.archived.soon"),
        TagName::from("u.work"),
    ]);
    let alice = alice(|room| room.add_account_data(f.tag(odd))).await;
    assert!(!alice.marks().await.archived);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_room_moves_from_one_heading_to_another() {
    let f = EventFactory::new();
    let names = ["u.Work", "u.com.alisonjenkins.photon.other", "u."].map(TagName::from);
    let alice = alice(|room| room.add_account_data(f.tag(tags(&names)))).await;
    assert_eq!(alice.marks().await.own_section.as_deref(), Some("Work"));

    set_own_section(&alice.session, ROOM, Some("Work"))
        .await
        .expect("already there");
    assert!(alice.asked().await.is_empty(), "it asked for nothing new");
    set_own_section(&alice.session, ROOM, Some("Home"))
        .await
        .expect("moved");
    assert_eq!(
        steps(&alice.asked().await),
        [("PUT", "u.Home"), ("DELETE", "u.Work")]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_room_is_placed_on_the_tag_it_is_listed_by() {
    let f = EventFactory::new();
    let mut both = tags(&[TagName::Favorite, TagName::from("u.Work")]);
    for info in both.values_mut() {
        info.order = Some(0.25);
    }
    let alice = alice(|room| room.add_account_data(f.tag(both))).await;
    assert_eq!(alice.marks().await.place, Some(Place::new(0.25)));

    place_room(&alice.session, ROOM, Place::new(0.5))
        .await
        .expect("placed");
    let asked = alice.asked().await;
    assert_eq!(steps(&asked), [("PUT", "m.favourite")]);
    assert_eq!(asked[0].2, json!({ "order": 0.5 }));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_room_under_no_heading_has_no_place() {
    let alice = alice(|room| room).await;
    assert_eq!(alice.marks().await.place, None);
    let refused = place_room(&alice.session, ROOM, Place::new(0.5)).await;
    assert!(matches!(refused, Err(RoomMarkError::NoHeading)));
    assert!(alice.asked().await.is_empty());
}

/// A space whose order is `order`, as its account data has it.
async fn space_with_order(order: serde_json::Value) -> Alice {
    let made = json!({
        "type": "m.room.create",
        "event_id": "$made",
        "sender": "@alice:example.org",
        "origin_server_ts": 1,
        "state_key": "",
        "content": { "type": "m.space", "room_version": "11" },
    });
    let kept = json!({
        "type": "org.matrix.msc3230.space_order",
        "content": { "order": order },
    });
    let raw = |value: &serde_json::Value| {
        let value = serde_json::value::to_raw_value(value).expect("it is JSON");
        Raw::from_json(value)
    };
    alice(|room| {
        room.add_state_event(raw(&made).cast_unchecked::<AnySyncStateEvent>())
            .add_account_data(raw(&kept).cast_unchecked::<AnyRoomAccountDataEvent>())
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_space_is_ordered_where_element_keeps_it() {
    let alice = space_with_order(json!("b")).await;
    assert_eq!(alice.marks().await.space_order.as_deref(), Some("b"));

    order_space(&alice.session, ROOM, "a").await.expect("moved");
    let asked = alice.asked().await;
    assert_eq!(steps(&asked), [("PUT", "org.matrix.msc3230.space_order")]);
    assert_eq!(asked[0].2, json!({ "order": "a" }));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_order_that_is_no_order_does_not_count() {
    for order in [json!(3), json!("\u{e9}"), json!("a".repeat(51))] {
        let alice = space_with_order(order.clone()).await;
        assert_eq!(alice.marks().await.space_order, None, "{order}");
    }
}
