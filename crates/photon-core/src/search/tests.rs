use photon_api::timeline::TrustIssue;
use photon_client::Decryption;
use photon_client::Sender;

use super::*;

/// 2026-03-15 12:00 UTC.
const NOW: u64 = 1_773_576_000_000;

fn me() -> UserId {
    UserId::new("@me:x.org")
}

fn rooms() -> Vec<RoomRow> {
    let direct = RoomRow {
        kind: RoomKind::Direct,
        ..RoomRow::new(RoomId::new("!ann"), "Ann Lee")
    };
    let invited = RoomRow {
        membership: Membership::Invited,
        ..RoomRow::new(RoomId::new("!inv"), "Invited food")
    };
    vec![
        RoomRow::new(RoomId::new("!gen"), "General"),
        RoomRow::new(RoomId::new("!food"), "Food"),
        RoomRow::new(RoomId::new("!foodies"), "Foodies"),
        direct,
        invited,
    ]
}

fn member(id: &str, name: Option<&str>) -> RoomMember {
    RoomMember {
        user_id: id.to_owned(),
        display_name: name.map(ToOwned::to_owned),
        avatar: None,
        power_level: 0,
    }
}

/// The search open on General, whose members are Bob, Bobby and someone without a name.
fn open() -> SearchShared {
    let shared = SearchShared::new();
    let rooms = rooms();
    shared.open(rooms.first(), &rooms);
    shared.members(
        &RoomId::new("!gen"),
        vec![
            member("@bob:x.org", Some("Bob")),
            member("@bobby:x.org", Some("Bobby")),
            member("@cleo:x.org", None),
        ],
        &rooms,
    );
    shared
}

fn vm(shared: &SearchShared) -> SearchVm {
    let vm = shared.vm().snapshot().as_ref().clone();
    vm.unwrap_or_else(|| panic!("the search is closed"))
}

fn try_ask(shared: &SearchShared, text: &str) -> Option<Ask> {
    let generation = shared
        .typed(text, &rooms())
        .unwrap_or_else(|| panic!("{text:?} was not taken"));
    shared.ask(generation, &me(), &rooms(), NOW)
}

fn ask(shared: &SearchShared, text: &str) -> Ask {
    try_ask(shared, text).unwrap_or_else(|| panic!("{text:?} asks nothing"))
}

fn hit(event: &str, text: &str) -> SearchHit {
    SearchHit {
        room_id: "!food".to_owned(),
        event_id: event.to_owned(),
        thread_root: None,
        sender: Sender {
            user_id: "@dan:x.org".to_owned(),
            display_name: Some("Dan".to_owned()),
            avatar: None,
        },
        sent_ms: NOW,
        text: text.to_owned(),
        decryption: Decryption::Plain,
        reaction: None,
    }
}

#[allow(clippy::unnecessary_wraps, reason = "it is the port's answer")]
fn page(events: &[&str], next: Option<usize>) -> Result<SearchPage, ClientPortError> {
    Ok(SearchPage {
        hits: events.iter().map(|event| hit(event, "big lunch")).collect(),
        next,
    })
}

fn events(shared: &SearchShared) -> Vec<String> {
    vm(shared)
        .hits
        .iter()
        .map(|hit| hit.event.to_string())
        .collect()
}

#[test]
fn it_searches_the_open_room_unless_told_otherwise() {
    use photon_client::SearchScope as Asked;

    let shared = open();
    let scope = |text: &str| ask(&shared, text).query.scope;
    assert_eq!(scope("lunch"), Asked::Rooms(vec!["!gen".to_owned()]));
    assert_eq!(scope("lunch in:food"), Asked::Rooms(vec!["!food".to_owned()]));
    assert_eq!(
        scope("lunch in:foo"),
        Asked::Rooms(vec!["!food".to_owned(), "!foodies".to_owned()])
    );
    assert_eq!(scope("lunch is:dm"), Asked::DirectMessages);
    assert_eq!(
        scope("lunch is:dm in:\"ann lee\""),
        Asked::Rooms(vec!["!ann".to_owned()])
    );

    ask(&shared, "lunch");
    let generation = shared
        .scoped(SearchScope::Everywhere)
        .unwrap_or_else(|| panic!("a new scope searches again"));
    let asked = shared.ask(generation, &me(), &rooms(), NOW);
    assert_eq!(asked.map(|ask| ask.query.scope), Some(Asked::Everywhere));
    assert_eq!(shared.scoped(SearchScope::Everywhere), None);
}

#[test]
fn with_no_room_open_every_room_is_searched() {
    let shared = SearchShared::new();
    shared.open(None, &rooms());
    assert_eq!(
        ask(&shared, "lunch").query.scope,
        photon_client::SearchScope::Everywhere
    );
}

#[test]
fn people_are_asked_for_by_name_or_id() {
    let shared = open();
    let from = |text: &str| ask(&shared, text).query.senders;
    assert_eq!(from("from:bob"), ["@bob:x.org"], "all of a name wins");
    assert_eq!(from("from:@bo"), ["@bob:x.org", "@bobby:x.org"]);
    assert_eq!(from("from:cleo"), ["@cleo:x.org"]);
    assert_eq!(from("from:me"), ["@me:x.org"]);
    assert_eq!(from("from:@zed:y.org"), ["@zed:y.org"]);
    assert_eq!(ask(&shared, "mentions:me").query.mentions, ["@me:x.org"]);
}

#[test]
fn an_unknown_name_says_so_and_asks_nothing() {
    let shared = open();
    assert_eq!(try_ask(&shared, "lunch from:zed"), None);
    let shown = vm(&shared);
    assert!(!shown.searching);
    assert!(shown.problem.is_some_and(|line| line.contains("“zed”")));

    assert_eq!(try_ask(&shared, "lunch in:invited"), None);
    assert!(vm(&shared).problem.is_some_and(|line| line.contains("no room")));
}

#[test]
fn a_filter_that_means_nothing_is_named_and_the_rest_is_searched() {
    let shared = open();
    assert_eq!(ask(&shared, "lunch has:banana").query.words.len(), 1);
    assert!(
        vm(&shared)
            .problem
            .is_some_and(|line| line.contains("has:banana"))
    );
    assert!(vm(&shared).searching);
}

#[test]
fn an_answer_lists_the_messages_and_more_adds_to_them() {
    let shared = open();
    let first = ask(&shared, "lunch");
    assert!(vm(&shared).searching);
    shared.answered(first, page(&["$1", "$2"], Some(2)), &rooms());
    let shown = vm(&shared);
    assert!(!shown.searching && shown.more);
    let Some(row) = shown.hits.first() else {
        panic!("nothing listed");
    };
    assert_eq!(&*row.room_name, "Food");
    assert_eq!(&*row.sender, "Dan");
    assert_eq!(&*row.sent, "Sunday 15 March 2026 12:00");

    let more = shared
        .ask_more()
        .unwrap_or_else(|| panic!("there is more to ask"));
    assert_eq!(more.skip, 2);
    assert_eq!(shared.ask_more(), None, "asked twice at once");
    // One came in since, so the last of the first page comes again.
    shared.answered(more, page(&["$2", "$3"], None), &rooms());
    assert_eq!(events(&shared), ["$1", "$2", "$3"]);
    assert!(!vm(&shared).more);
    assert_eq!(shared.ask_more(), None);
}

#[test]
fn a_message_that_was_not_encrypted_is_marked() {
    let shared = open();
    let mut clear = hit("$1", "big lunch");
    clear.decryption = Decryption::SentInClear;
    let found = SearchPage {
        hits: vec![clear, hit("$2", "big lunch")],
        next: None,
    };
    shared.answered(ask(&shared, "lunch"), Ok(found), &rooms());
    let marks: Vec<_> = vm(&shared).hits.iter().map(|row| row.trust).collect();
    assert_eq!(marks, [Some(TrustIssue::NotEncrypted), None]);
}

#[test]
fn the_answer_to_a_replaced_search_is_dropped() {
    let shared = open();
    let first = ask(&shared, "lun");
    let second = ask(&shared, "lunch");
    shared.answered(first, page(&["$1"], None), &rooms());
    assert!(events(&shared).is_empty() && vm(&shared).searching);
    shared.answered(second.clone(), page(&["$2"], None), &rooms());
    assert_eq!(events(&shared), ["$2"]);

    shared.close();
    shared.answered(second, page(&["$3"], None), &rooms());
    assert!(shared.vm().snapshot().is_none());
}

#[test]
fn a_replaced_search_never_asks() {
    let shared = open();
    let first = shared.typed("lun", &rooms());
    let second = shared.typed("lunch", &rooms());
    let asks = |generation: Option<u64>| {
        shared
            .ask(generation.unwrap_or_default(), &me(), &rooms(), NOW)
            .is_some()
    };
    assert!(!asks(first));
    assert!(asks(second));
    assert_eq!(shared.typed("lunch", &rooms()), None, "the same text");
}

#[test]
fn clearing_the_text_clears_the_results() {
    let shared = open();
    let first = ask(&shared, "lunch");
    shared.answered(first, page(&["$1"], Some(1)), &rooms());
    assert_eq!(try_ask(&shared, ""), None);
    let shown = vm(&shared);
    assert!(shown.hits.is_empty() && !shown.more && !shown.searching);
    assert_eq!(shared.ask_more(), None);
}

#[test]
fn a_failed_search_says_so_until_the_next() {
    let shared = open();
    let first = ask(&shared, "lunch");
    shared.answered(first, Err(ClientPortError::NotSignedIn), &rooms());
    assert_eq!(vm(&shared).problem.as_deref(), Some("Sign in first."));
    ask(&shared, "lunches");
    assert_eq!(vm(&shared).problem, None);
}

#[test]
fn searches_of_use_are_offered_again_until_signing_out() {
    let shared = open();
    for text in ["one", "two", "one "] {
        ask(&shared, text);
        shared.keep();
    }
    let recent = |shared: &SearchShared| -> Vec<String> {
        shared.typed("", &rooms());
        vm(shared)
            .suggestions
            .iter()
            .filter(|suggestion| &*suggestion.hint == "Recent")
            .map(|suggestion| suggestion.text.to_string())
            .collect()
    };
    assert_eq!(recent(&shared), ["one", "two"]);

    shared.close();
    shared.open(None, &rooms());
    ask(&shared, "x");
    assert_eq!(recent(&shared), ["one", "two"], "closing forgets them");

    shared.clear();
    shared.open(None, &rooms());
    ask(&shared, "x");
    assert!(recent(&shared).is_empty(), "the next account sees them");
}

#[test]
fn those_who_wrote_what_was_found_can_be_named() {
    let shared = open();
    let first = ask(&shared, "lunch");
    shared.answered(first, page(&["$1"], None), &rooms());
    assert_eq!(ask(&shared, "from:dan").query.senders, ["@dan:x.org"]);
}

#[test]
fn members_of_a_room_left_behind_are_not_offered() {
    let shared = open();
    let rooms = rooms();
    shared.open(rooms.get(1), &rooms);
    shared.members(
        &RoomId::new("!gen"),
        vec![member("@late:x.org", Some("Late"))],
        &rooms,
    );
    assert_eq!(try_ask(&shared, "from:late"), None);
    assert_eq!(try_ask(&shared, "from:bobby"), None);
}

#[test]
fn a_reaction_is_shown_on_one_short_line() {
    assert_eq!(&*reaction_shown("👩‍👩‍👧"), "👩‍👩‍👧");
    assert_eq!(&*reaction_shown("a\nb"), "ab");
    assert_eq!(&*reaction_shown("mxc://x.org/cat"), "a picture");
    assert_eq!(reaction_shown(&"x".repeat(500)).chars().count(), 25);
}
