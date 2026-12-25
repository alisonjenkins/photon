//! Searching messages through `SearchApi`: what is asked of the port and when, and what ends a
//! search.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::time::Duration;

use photon_api::RoomId;
use photon_api::rooms::RoomsApi;
use photon_api::search::HitRow;
use photon_api::search::REACTIONS_TO_ME;
use photon_api::search::REPLIES_TO_ME;
use photon_api::search::SearchApi;
use photon_api::search::SearchScope;
use photon_api::search::SearchVm;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_api::timeline::TimelineApi;
use photon_client::ItemBody;
use photon_client::Mention;
use photon_client::MentionTarget;
use photon_client::QuotedEvent;
use photon_client::Reaction;
use photon_client::Reactor;
use photon_client::ReplyQuote;
use photon_client::TimelineItem;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use support::USER;
use support::block_on;
use support::fake_client;
use support::fake_core;
use support::fresh_signed_in;
use support::message_from_other;
use support::room_summary;

const ROOM: &str = "!room:example.org";
const OTHER: &str = "!other:example.org";

/// `ROOM`, which is open, with four messages about tea, and `OTHER` with one.
fn subject() -> (FakeCore, Session<SignedIn>) {
    let tea = (0..4)
        .map(|at| message_from_other(&format!("t{at}"), &format!("tea {at}")))
        .collect();
    let client: FakeClient = fake_client()
        .with_room(room_summary(ROOM), tea)
        .with_room(
            room_summary(OTHER),
            vec![message_from_other("o", "more tea")],
        );
    let core = fake_core(&client);
    core.set_search_pause(Duration::ZERO);
    let session = fresh_signed_in(&core);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    core.show_room(Some(ROOM));
    block_on(core.open_room(&session, RoomId::new(ROOM))).expect("the room opens");
    core.pump();
    block_on(core.open_search(&session).expect("the search opens"));
    (core, session)
}

fn search(core: &FakeCore) -> SearchVm {
    let search = core.search().snapshot();
    search.as_ref().clone().expect("the search is open")
}

#[test]
fn it_searches_the_open_room_then_every_room() {
    let (core, session) = subject();
    block_on(core.type_search(&session, "more").expect("a search"));
    assert!(search(&core).hits.is_empty());

    let wider = core.search_in(&session, SearchScope::Everywhere);
    block_on(wider.expect("a search"));
    let found = search(&core);
    assert_eq!(found.hits.len(), 1);
    assert_eq!(found.hits.first().map(|hit| hit.room.as_str()), Some(OTHER));
}

#[test]
fn a_search_replaced_while_typing_does_not_show() {
    let (core, session) = subject();
    let first = core.type_search(&session, "tea").expect("a search");
    let second = core.type_search(&session, "tea 3").expect("a search");
    block_on(second);
    block_on(first);
    assert_eq!(search(&core).hits.len(), 1);
}

#[test]
fn more_results_are_asked_for_until_there_are_none() {
    let (core, session) = subject();
    block_on(core.type_search(&session, "tea").expect("a search"));
    assert!(search(&core).more);
    block_on(core.more_results(&session).expect("more results"));
    let found = search(&core);
    assert_eq!(found.hits.len(), 4);
    assert!(!found.more);
    assert!(core.more_results(&session).is_none());
}

/// `body`, mentioning the account.
fn to_me(id: &str, body: &str) -> TimelineItem {
    let mut item = message_from_other(id, body);
    if let ItemBody::Event(event) = &mut item.body {
        event.mentions = vec![Mention {
            target: MentionTarget::User(USER.to_owned()),
            start: 0,
            end: 0,
        }];
    }
    item
}

#[test]
fn mentions_come_from_every_room_whatever_was_searched_for() {
    let client = fake_client()
        .with_room(
            room_summary(ROOM),
            vec![to_me("a", "tea?"), message_from_other("b", "no tea")],
        )
        .with_room(room_summary(OTHER), vec![to_me("c", "coffee?")]);
    let core = fake_core(&client);
    core.set_search_pause(Duration::ZERO);
    let session = fresh_signed_in(&core);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);

    // With no room open and no search, and again over another search.
    for _ in 0..2 {
        block_on(core.open_mentions(&session));
        let found = search(&core);
        assert_eq!(found.scope, SearchScope::Everywhere);
        assert_eq!(&*found.text, "mentions:me ");
        assert!(found.suggestions.is_empty() && found.problem.is_none());
        let mut events: Vec<_> = found.hits.iter().map(|hit| hit.event.as_str()).collect();
        events.sort_unstable();
        assert_eq!(events, ["$a", "$c"]);
        block_on(core.type_search(&session, "tea").expect("a search"));
    }

    // The text can be gone on from.
    block_on(core.open_mentions(&session));
    let narrower = core.type_search(&session, "mentions:me coffee");
    block_on(narrower.expect("a search"));
    assert_eq!(search(&core).hits.len(), 1);
}

/// `body` by the account, with `key` from each of `people`.
fn mine(id: &str, body: &str, key: &str, people: &[&str]) -> TimelineItem {
    let mut item = message_from_other(id, body);
    if let ItemBody::Event(event) = &mut item.body {
        USER.clone_into(&mut event.sender.user_id);
        event.reactions = vec![Reaction {
            key: key.to_owned(),
            count: 2,
            mine: false,
            others: people
                .iter()
                .map(|name| Reactor {
                    user_id: format!("@{name}:example.org"),
                    display_name: Some((*name).to_owned()),
                })
                .collect(),
        }];
    }
    item
}

#[test]
fn each_reaction_to_my_messages_is_a_result() {
    let client = fake_client()
        .with_room(
            room_summary(ROOM),
            vec![mine("a", "tea?", "👍", &["ann", "bob"]), message_from_other("b", "no")],
        )
        .with_room(
            room_summary(OTHER),
            vec![mine("c", "coffee?", "mxc://example.org/cat", &["ann"])],
        );
    let core = fake_core(&client);
    core.set_search_pause(Duration::ZERO);
    let session = fresh_signed_in(&core);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    block_on(core.open_mentions(&session));
    block_on(core.type_search(&session, REACTIONS_TO_ME).expect("a search"));

    let found = search(&core);
    assert_eq!(found.scope, SearchScope::Everywhere);
    let mut who: Vec<_> = found.hits.iter().map(HitRow::who).collect();
    who.sort_unstable();
    assert_eq!(
        who,
        [
            "ann reacted with a picture",
            "ann reacted with 👍",
            "bob reacted with 👍"
        ]
    );
    block_on(core.type_search(&session, "reactions:me from:bob").expect("a search"));
    assert_eq!(search(&core).hits.len(), 1);
}

/// `body`, answering a message by `whom`.
fn answer(id: &str, body: &str, whom: &str) -> TimelineItem {
    let mut item = message_from_other(id, body);
    if let ItemBody::Event(event) = &mut item.body {
        let mut sender = event.sender.clone();
        whom.clone_into(&mut sender.user_id);
        event.in_reply_to = Some(ReplyQuote {
            event_id: "$question".to_owned(),
            quoted: Some(QuotedEvent {
                sender,
                content: event.content.clone(),
                decryption: event.decryption.clone(),
            }),
        });
    }
    item
}

#[test]
fn answers_to_my_messages_are_a_click_from_the_mentions() {
    let client = fake_client()
        .with_room(
            room_summary(ROOM),
            vec![answer("a", "yes", USER), message_from_other("b", "yes")],
        )
        .with_room(
            room_summary(OTHER),
            vec![answer("c", "no", USER), answer("d", "no", "@ann:example.org")],
        );
    let core = fake_core(&client);
    core.set_search_pause(Duration::ZERO);
    let session = fresh_signed_in(&core);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    block_on(core.open_mentions(&session));
    block_on(core.type_search(&session, REPLIES_TO_ME).expect("a search"));

    let found = search(&core);
    assert_eq!(found.scope, SearchScope::Everywhere);
    let mut events: Vec<_> = found.hits.iter().map(|hit| hit.event.as_str()).collect();
    events.sort_unstable();
    assert_eq!(events, ["$a", "$c"]);
}

#[test]
fn signing_out_ends_the_search_and_forgets_what_was_searched_for() {
    let (core, session) = subject();
    block_on(core.type_search(&session, "tea").expect("a search"));
    core.keep_search();
    let _ = block_on(core.sign_out(session));
    assert!(core.search().snapshot().is_none());

    let session = fresh_signed_in(&core);
    if let Some(opening) = core.open_search(&session) {
        block_on(opening);
    }
    let offered = search(&core).suggestions;
    assert!(
        !offered.iter().any(|offer| offer.text.contains("tea")),
        "the last account's search is offered"
    );
}
