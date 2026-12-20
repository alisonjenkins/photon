#![allow(
    clippy::indexing_slicing,
    clippy::string_slice,
    reason = "a test panicking on a bad index is a failing test"
)]

use super::*;

fn member(user_id: &str, name: Option<&str>) -> RoomMember {
    RoomMember {
        power_level: 0,
        user_id: user_id.to_owned(),
        display_name: name.map(ToOwned::to_owned),
        avatar: None,
    }
}

fn candidate(user_id: &str, name: &str) -> MentionCandidate {
    MentionCandidate {
        target: MentionTarget::User(UserId::new(user_id)),
        name: name.into(),
        avatar: None,
    }
}

fn user_of(target: &MentionTarget) -> &str {
    match target {
        MentionTarget::User(user) => user.as_str(),
        MentionTarget::Room => "@room",
    }
}

fn names(found: &[MentionCandidate]) -> Vec<&str> {
    found.iter().map(|c| &*c.name).collect()
}

fn query(text: &str, caret: usize) -> Option<(usize, usize, String)> {
    mention_query(text, caret).map(|q| (q.start, q.end, q.text.to_string()))
}

#[test]
fn an_at_opens_a_query_up_to_the_caret() {
    assert_eq!(query("hi @al", 6), Some((3, 6, "al".to_owned())));
    assert_eq!(query("@", 1), Some((0, 1, String::new())));
    // Only what is before the caret counts.
    assert_eq!(query("@alice and", 3), Some((0, 3, "al".to_owned())));
    assert_eq!(query("(@bo", 4).map(|q| q.0), Some(1));
}

#[test]
fn an_at_inside_a_word_or_before_a_space_is_no_query() {
    assert_eq!(query("mail me@home", 12), None);
    assert_eq!(query("@alice smith", 12), None);
    assert_eq!(query("hello", 5), None);
    assert_eq!(query("hi @al", 99), None);
    let long = format!("@{}", "a".repeat(MAX_QUERY + 1));
    assert_eq!(query(&long, long.len()), None);
}

#[test]
fn matches_rank_name_starts_then_word_starts_then_ids() {
    let members = [
        candidate("@zed:example.org", "Bob Alder"),
        candidate("@al:example.org", "Zara"),
        candidate("@x:example.org", "alice"),
        candidate("@y:example.org", "Hal"),
        candidate("@w:example.org", "Albert"),
    ];
    assert_eq!(
        names(&matching(&members, "Al")),
        ["Albert", "alice", "Bob Alder", "Zara", "Hal"]
    );
    assert_eq!(names(&matching(&members, "nobody")), Vec::<&str>::new());
    assert_eq!(
        names(&matching(&members, "example")),
        Vec::<&str>::new(),
        "the server part of an id matches nobody"
    );
    assert_eq!(matching(&members, "").len(), members.len());
}

#[test]
fn matches_stop_at_the_row_limit() {
    let members: Vec<MentionCandidate> = (0..20)
        .map(|n| candidate(&format!("@p{n}:example.org"), &format!("Person {n:02}")))
        .collect();
    let found = matching(&members, "p");
    assert_eq!(found.len(), MENTION_ROWS);
    assert_eq!(&*found[0].name, "Person 00");
}

#[test]
fn candidates_leave_out_self_and_name_everyone_once() {
    let members = [
        member("@me:example.org", Some("Me")),
        member("@a:example.org", Some("Sam")),
        member("@b:example.org", Some("Sam")),
        member("@c:example.org", Some("Chris")),
        member("@d:example.org", None),
        member("@e:example.org", Some("  ")),
    ];
    let found = candidates(&members, &UserId::new("@me:example.org"));
    assert_eq!(
        names(&found),
        [
            "@a:example.org",
            "@b:example.org",
            "Chris",
            "@d:example.org",
            "@e:example.org"
        ]
    );
}

#[test]
fn candidates_keep_their_pictures() {
    let members = [RoomMember {
        power_level: 0,
        avatar: Some("mxc://x/a".to_owned()),
        ..member("@a:x", Some("A"))
    }];
    assert_eq!(
        candidates(&members, &UserId::new("@me:x"))[0]
            .avatar
            .as_deref(),
        Some("mxc://x/a")
    );
}

#[test]
fn mentions_are_found_where_picked_names_still_stand() {
    let picked = [
        candidate("@alice:example.org", "Alice"),
        candidate("@as:example.org", "Alice Smith"),
    ];
    let body = "Alice Smith and Alice, not Alicent";
    let found = mentions_in(body, &picked);
    let spans: Vec<(&str, &str)> = found
        .iter()
        .map(|m| (user_of(&m.target), &body[m.start..m.end]))
        .collect();
    assert_eq!(
        spans,
        [
            ("@as:example.org", "Alice Smith"),
            ("@alice:example.org", "Alice")
        ]
    );
    assert!(mentions_in("Alic was edited", &picked).is_empty());
}

#[test]
fn a_read_that_ends_after_the_caret_moved_answers_where_it_is_now() {
    let shared = MentionsShared::new();
    let room = RoomId::new("!a:example.org");
    let first = DraftId::Composer(room.clone());
    let other = DraftId::Composer(RoomId::new("!b:example.org"));
    assert!(matches!(
        shared.caret(&first, "@bo".into(), 3, false),
        Caret::ReadMembers(_)
    ));
    // The user moved to another room's composer before the read of the first ended.
    shared.caret(&other, "hello".into(), 5, false);
    shared.members_read(
        &room,
        &UserId::new("@me:example.org"),
        Ok(vec![member("@bob:example.org", Some("Bob"))]),
    );
    let vm = shared.vm().snapshot();
    assert_eq!(vm.draft.as_ref(), Some(&other));
    assert!(vm.results.is_empty());
    // Back in the first room the members read are there.
    shared.caret(&first, "@bo".into(), 3, false);
    assert_eq!(names(&shared.vm().snapshot().results), ["Bob"]);
}

#[test]
fn one_read_runs_per_room_at_a_time() {
    let shared = MentionsShared::new();
    let id = DraftId::Composer(RoomId::new("!a:example.org"));
    assert!(matches!(
        shared.caret(&id, "@".into(), 1, false),
        Caret::ReadMembers(_)
    ));
    shared.caret(&id, "@ x".into(), 3, false);
    // A new `@` opens a list again, but the first read is still running.
    assert!(matches!(
        shared.caret(&id, "@ x @".into(), 5, false),
        Caret::Settled
    ));
}

#[test]
fn a_caret_in_another_draft_opens_its_own_list_even_at_the_same_start() {
    let shared = MentionsShared::new();
    let first = DraftId::Composer(RoomId::new("!a:example.org"));
    let second = DraftId::Composer(RoomId::new("!b:example.org"));
    assert!(matches!(
        shared.caret(&first, "@".into(), 1, false),
        Caret::ReadMembers(_)
    ));
    assert!(matches!(
        shared.caret(&second, "@".into(), 1, false),
        Caret::ReadMembers(_)
    ));
}

#[test]
fn a_moved_at_sign_opens_its_list_again_once_the_read_has_ended() {
    let shared = MentionsShared::new();
    let room = RoomId::new("!a:example.org");
    let id = DraftId::Composer(room.clone());
    let own = UserId::new("@me:example.org");
    assert!(matches!(
        shared.caret(&id, "@".into(), 1, false),
        Caret::ReadMembers(_)
    ));
    shared.members_read(&room, &own, Ok(Vec::new()));
    assert!(matches!(
        shared.caret(&id, "hi @".into(), 4, false),
        Caret::ReadMembers(_)
    ));
}

#[test]
fn forgetting_a_draft_closes_its_list() {
    let shared = MentionsShared::new();
    let id = DraftId::Composer(RoomId::new("!a:example.org"));
    shared.caret(&id, "@".into(), 1, false);
    assert_eq!(shared.vm.snapshot().draft.as_ref(), Some(&id));
    shared.forget(&id);
    assert!(shared.vm.snapshot().draft.is_none());
}

#[test]
fn a_query_of_exactly_the_longest_allowed_length_still_counts() {
    let typed = "a".repeat(MAX_QUERY);
    let text = format!("@{typed}");
    assert_eq!(query(&text, text.len()), Some((0, text.len(), typed)));
}

#[test]
fn the_room_leads_the_list_only_where_it_may_be_notified_and_asked_for() {
    let shared = MentionsShared::new();
    let room = RoomId::new("!a:example.org");
    let id = DraftId::Composer(room.clone());
    shared.members_read(
        &room,
        &UserId::new("@me:x"),
        Ok(vec![member("@rob:x", Some("Robin"))]),
    );
    let names_at = |text: &str, notify_room: bool| {
        shared.caret(&id, text.into(), text.len(), notify_room);
        shared
            .vm()
            .snapshot()
            .results
            .iter()
            .map(|c| c.name.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(names_at("@R", true), ["@room", "Robin"]);
    assert_eq!(names_at("@room", true), ["@room"]);
    assert_eq!(names_at("@ro", false), ["Robin"]);
    assert_eq!(names_at("@rob", true), ["Robin"]);
    assert!(names_at("@", true).iter().all(|name| name != "@room"));
}

#[test]
fn a_picked_room_is_found_as_a_room_mention() {
    let picked = [MentionCandidate {
        target: MentionTarget::Room,
        name: "@room".into(),
        avatar: None,
    }];
    let found = mentions_in("hi @room, and @roomy", &picked);
    assert_eq!(
        found,
        [MentionSpan {
            start: 3,
            end: 8,
            target: MentionTarget::Room
        }]
    );
}
