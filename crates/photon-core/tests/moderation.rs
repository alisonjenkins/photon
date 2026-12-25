//! Moderating someone in a room, over the fake client (spec 015 US13). The rules for what is
//! offered are checked in `src/moderation.rs`.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::cell::Cell;
use std::time::Duration;

use photon_api::members::{MemberGroup, MembersApi};
use photon_api::moderation::{
    ModerationApi, ModerationStep, ModerationVm, RoomRole, RoomStanding, TimeoutLength,
};
use photon_api::rooms::{RoomsApi, RoomsFailure};
use photon_api::session::{Session, SessionApi, SignedIn};
use photon_api::timeline::TimelineApi;
use photon_api::{RoomId, UserId};
use photon_client::fake::{FakeClient, Operation};
use photon_client::{ItemBody, Moderation, RoomKind, RoomMember, RoomPowers, RoomSummary};
use photon_core::FakeCore;
use support::{block_on, fake_client, fresh_signed_in, message_from_other, room_summary, signed_in_core};

const ROOM: &str = "!books:example.org";
const BOB: &str = "@bob:example.org";
const EVE: &str = "@eve:example.org";
const ZOE: &str = "@zoe:example.org";

fn member(user_id: &str, power_level: i64) -> RoomMember {
    RoomMember {
        user_id: user_id.to_owned(),
        display_name: None,
        avatar: None,
        power_level,
    }
}

/// The user, at `own_level`, in a room with Bob, and Eve banned from it.
fn in_books(own_level: i64) -> (FakeCore, Session<SignedIn>, FakeClient) {
    let client = fake_client();
    let (core, session) = signed_in_core(&client);
    let powers = RoomPowers {
        moderate: own_level >= 50,
        ..RoomPowers::default()
    };
    let room = RoomSummary {
        powers,
        ..room_summary(ROOM)
    };
    let own = session.user().user_id.to_string();
    let client = client
        .with_room(room, Vec::new())
        .with_members(ROOM, vec![member(&own, own_level), member(BOB, 0)])
        .with_banned(ROOM, vec![member(EVE, 0)]);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    (core, session, client)
}

fn open(core: &FakeCore, session: &Session<SignedIn>, user: &str) {
    let read = core.open_moderation(session, RoomId::new(ROOM), UserId::new(user));
    block_on(read.expect("the room is known"));
}

fn vm(core: &FakeCore) -> ModerationVm {
    let shown = core.moderation().snapshot();
    shown.as_ref().clone().expect("someone is shown")
}

fn list_members(core: &FakeCore, session: &Session<SignedIn>) {
    let read = core.open_members(session, RoomId::new(ROOM));
    block_on(read.expect("the members are read"));
}

/// Each group of the open list with how many it holds.
fn groups(core: &FakeCore) -> Vec<(MemberGroup, usize)> {
    let shown = core.members().snapshot();
    let list = shown.as_ref().as_ref().expect("the list is open");
    list.groups
        .iter()
        .map(|group| (group.group, group.members.len()))
        .collect()
}

#[test]
fn an_admin_bans_someone_with_a_reason_and_the_list_says_so_at_once() {
    let (core, session, client) = in_books(100);
    list_members(&core, &session);
    open(&core, &session, BOB);
    assert_eq!(vm(&core).room_name.as_ref(), ROOM);

    core.ask_moderation(ModerationStep::Ban);
    assert!(client.moderated().is_empty(), "banned before the yes");
    let ban = core.confirm_moderation(&session, "spam");
    block_on(ban.expect("it is asked"));

    let reason = Some("spam".to_owned());
    let done = (ROOM.to_owned(), BOB.to_owned(), Moderation::Ban { reason });
    assert_eq!(client.moderated(), [done]);
    assert_eq!(vm(&core).standing, RoomStanding::Banned);
    assert_eq!(
        groups(&core),
        [(MemberGroup::Admins, 1), (MemberGroup::Banned, 2)]
    );
}

#[test]
fn a_ban_is_lifted_and_a_role_given() {
    let (core, session, _) = in_books(100);
    list_members(&core, &session);
    for (user, step) in [
        (EVE, ModerationStep::Unban),
        (BOB, ModerationStep::SetRole(RoomRole::Moderator)),
    ] {
        open(&core, &session, user);
        core.ask_moderation(step);
        block_on(core.confirm_moderation(&session, "").expect("asked"));
    }
    assert_eq!(
        groups(&core),
        [(MemberGroup::Admins, 1), (MemberGroup::Moderators, 1)]
    );
}

#[test]
fn an_ordinary_member_is_offered_nothing_and_does_not_see_the_banned() {
    let (core, session, _) = in_books(0);
    open(&core, &session, BOB);
    assert_eq!(vm(&core).standing, RoomStanding::Role(RoomRole::Member));
    assert!(vm(&core).steps.is_empty());
    list_members(&core, &session);
    assert_eq!(groups(&core), [(MemberGroup::Members, 2)]);
}

#[test]
fn a_refused_step_says_why_and_changes_nobody() {
    let (core, session, client) = in_books(100);
    list_members(&core, &session);
    open(&core, &session, BOB);
    client.fail_next(Operation::Moderate, "down");
    core.ask_moderation(ModerationStep::Remove);
    block_on(core.confirm_moderation(&session, "").expect("asked"));
    let asking = vm(&core).asking.expect("the question stays");
    let failure = RoomsFailure::Failed {
        operation: "Changing their place in the room",
    };
    assert_eq!(asking.failure, Some(failure));
    assert_eq!(
        groups(&core),
        [
            (MemberGroup::Admins, 1),
            (MemberGroup::Members, 1),
            (MemberGroup::Banned, 1)
        ]
    );
}

#[test]
fn a_member_list_without_its_banned_still_opens() {
    let (core, session, client) = in_books(100);
    client.fail_next(Operation::Banned, "down");
    list_members(&core, &session);
    assert_eq!(
        groups(&core),
        [(MemberGroup::Admins, 1), (MemberGroup::Members, 1)]
    );
}

#[test]
fn an_invited_person_is_listed_until_the_invite_is_taken_back() {
    let (core, session, client) = in_books(100);
    client.set_invited(ROOM, ZOE);
    list_members(&core, &session);
    let with_invite = [
        (MemberGroup::Admins, 1),
        (MemberGroup::Members, 1),
        (MemberGroup::Invited, 1),
        (MemberGroup::Banned, 1),
    ];
    assert_eq!(groups(&core), with_invite);
    let count = |core: &FakeCore| {
        let shown = core.members().snapshot();
        shown.as_ref().as_ref().expect("the list is open").count
    };
    assert_eq!(count(&core), 2, "someone who is not in the room is counted");

    open(&core, &session, ZOE);
    core.ask_moderation(ModerationStep::TakeBackInvite);
    block_on(core.confirm_moderation(&session, "").expect("asked"));
    let without = [
        (MemberGroup::Admins, 1),
        (MemberGroup::Members, 1),
        (MemberGroup::Banned, 1),
    ];
    assert_eq!(groups(&core), without);
    list_members(&core, &session);
    assert_eq!(groups(&core), without);
}

#[test]
fn a_member_list_without_its_invited_still_opens() {
    let (core, session, client) = in_books(0);
    client.set_invited(ROOM, ZOE);
    client.fail_next(Operation::InvitedPeople, "down");
    list_members(&core, &session);
    assert_eq!(groups(&core), [(MemberGroup::Members, 2)]);
    list_members(&core, &session);
    assert_eq!(
        groups(&core),
        [(MemberGroup::Members, 2), (MemberGroup::Invited, 1)]
    );
}

#[test]
fn signing_out_forgets_the_person() {
    let (core, session, _) = in_books(100);
    open(&core, &session, BOB);
    drop(core.sign_out(session));
    assert!(core.moderation().snapshot().is_none());
}

/// Books with three messages from Bob and one from Eve on screen, for someone who may delete
/// them or, without `may_delete`, may not.
fn reading_books(may_delete: bool) -> (FakeCore, Session<SignedIn>, FakeClient) {
    let powers = RoomPowers {
        redact_others: may_delete,
        ..RoomPowers::default()
    };
    let from = |id: &str, user: &str| {
        let mut item = message_from_other(id, id);
        if let ItemBody::Event(event) = &mut item.body {
            user.clone_into(&mut event.sender.user_id);
        }
        item
    };
    let messages = vec![from("1", BOB), from("2", EVE), from("3", BOB), from("4", BOB)];
    let room = RoomSummary {
        powers,
        ..room_summary(ROOM)
    };
    let client = fake_client().with_room(room, messages);
    let (core, session) = signed_in_core(&client);
    let own = session.user().user_id.to_string();
    let client = client.with_members(ROOM, vec![member(&own, 0), member(BOB, 0)]);
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    block_on(core.open_room(&session, RoomId::new(ROOM))).expect("it opens");
    core.show_room(Some(ROOM));
    core.pump();
    (core, session, client)
}

/// The messages on screen that can still be deleted.
fn left(core: &FakeCore) -> Vec<String> {
    core.pump();
    let timeline = core.timeline().snapshot();
    let rows = timeline.rows.iter().filter(|row| row.redact.is_some());
    rows.filter_map(|row| row.event_id.as_ref().map(ToString::to_string))
        .collect()
}

#[test]
fn someones_loaded_messages_are_deleted_and_nobody_elses() {
    let (core, session, _client) = reading_books(true);
    open(&core, &session, BOB);
    assert_eq!(vm(&core).messages, 3);
    core.ask_moderation(ModerationStep::DeleteMessages);
    assert_eq!(left(&core).len(), 4, "deleted before the yes");
    block_on(core.confirm_moderation(&session, "").expect("asked"));
    assert_eq!(left(&core), ["$2"]);
    let vm = vm(&core);
    assert_eq!((vm.asking, vm.messages), (None, 0));
    assert!(!vm.steps.contains(&ModerationStep::DeleteMessages));
}

#[test]
fn a_message_that_was_refused_can_be_tried_again_without_the_rest() {
    let (core, session, client) = reading_books(true);
    open(&core, &session, BOB);
    core.ask_moderation(ModerationStep::DeleteMessages);
    client.fail_next(Operation::Redact, "no");
    block_on(core.confirm_moderation(&session, "").expect("asked"));
    assert_eq!(vm(&core).messages, 1);
    let asking = vm(&core).asking.expect("the question stays");
    assert!(asking.failure.is_some() && !asking.busy);
    block_on(core.confirm_moderation(&session, "").expect("asked again"));
    assert_eq!(left(&core), ["$2"]);
}

#[test]
fn deleting_someones_messages_is_not_offered_without_the_power() {
    let (core, session, _client) = reading_books(false);
    open(&core, &session, BOB);
    assert_eq!(vm(&core).messages, 0);
    assert!(vm(&core).steps.is_empty());
}

const CLUB: &str = "!club:example.org";
const FILMS: &str = "!films:example.org";
const QUIZ: &str = "!quiz:example.org";

/// Bob in every room: the club space with books, films and quiz in it, where the user moderates
/// all but the quiz, and another room of no space.
fn in_club() -> (FakeCore, Session<SignedIn>, FakeClient) {
    let (core, session, mut client) = in_books(100);
    let own = session.user().user_id.to_string();
    let rooms = [ROOM, FILMS, QUIZ].map(ToOwned::to_owned);
    let space = RoomKind::Space {
        children: rooms.into(),
    };
    for (id, kind, own_level) in [
        (CLUB, space, 100),
        (FILMS, RoomKind::Room, 100),
        (QUIZ, RoomKind::Room, 0),
        ("!alone:example.org", RoomKind::Room, 100),
    ] {
        let powers = RoomPowers {
            moderate: own_level >= 50,
            ..RoomPowers::default()
        };
        let room = RoomSummary {
            kind,
            powers,
            ..room_summary(id)
        };
        client = client
            .with_room(room, Vec::new())
            .with_members(id, vec![member(&own, own_level), member(BOB, 0)]);
    }
    block_on(core.start_room_list(&session)).expect("the list opens");
    core.poll_room_list(&session);
    (core, session, client)
}

/// The rooms where something was done to Bob, sorted.
fn done_in(client: &FakeClient) -> Vec<String> {
    let mut rooms: Vec<String> = client.moderated().into_iter().map(|done| done.0).collect();
    rooms.sort();
    rooms
}

#[test]
fn someone_is_banned_from_a_whole_space_and_let_back_in() {
    let (core, session, client) = in_club();
    open(&core, &session, BOB);
    assert_eq!(vm(&core).elsewhere, 2, "the space itself and the films");

    core.ask_moderation(ModerationStep::BanEverywhere);
    block_on(core.confirm_moderation(&session, "spam").expect("asked"));

    assert_eq!(done_in(&client), [ROOM, CLUB, FILMS]);
    assert_eq!(vm(&core).standing, RoomStanding::Banned);
    assert_eq!(vm(&core).asking, None);

    core.ask_moderation(ModerationStep::UnbanEverywhere);
    block_on(core.confirm_moderation(&session, "").expect("asked"));
    assert_eq!(done_in(&client).len(), 6);
    assert_eq!(vm(&core).standing, RoomStanding::Away);
}

#[test]
fn trying_again_leaves_out_the_rooms_where_the_ban_worked() {
    let (core, session, client) = in_club();
    // Someone else made Bob an admin of the films.
    let own = session.user().user_id.to_string();
    let client = client.with_members(FILMS, vec![member(&own, 100), member(BOB, 100)]);
    open(&core, &session, BOB);
    core.ask_moderation(ModerationStep::BanEverywhere);
    block_on(core.confirm_moderation(&session, "").expect("asked"));

    assert_eq!(done_in(&client), [ROOM, CLUB]);
    let shown = vm(&core);
    assert_eq!(shown.standing, RoomStanding::Banned);
    let asking = shown.asking.expect("the question stays");
    assert!(asking.failure.is_some() && !asking.busy);

    let client = client.with_members(FILMS, vec![member(&own, 100), member(BOB, 0)]);
    block_on(core.confirm_moderation(&session, "").expect("asked again"));
    assert_eq!(done_in(&client), [ROOM, CLUB, FILMS]);
    assert_eq!(vm(&core).asking, None);
}

#[test]
fn nothing_more_is_done_once_the_account_is_no_longer_in_use() {
    let (core, session, client) = in_club();
    open(&core, &session, BOB);
    core.ask_moderation(ModerationStep::BanEverywhere);
    let banning = core.confirm_moderation(&session, "").expect("asked");
    drop(block_on(core.sign_out(session)));
    let _next = fresh_signed_in(&core);
    block_on(banning);
    assert!(done_in(&client).is_empty());

    let (core, session, client) = reading_books(true);
    open(&core, &session, BOB);
    core.ask_moderation(ModerationStep::DeleteMessages);
    let deleting = core.confirm_moderation(&session, "").expect("asked");
    drop(block_on(core.sign_out(session)));
    let _next = fresh_signed_in(&core);
    client.fail_next(Operation::Redact, "the first to come");
    block_on(deleting);
    let first = block_on(client.redact(ROOM, "$1", None));
    assert!(first.is_err(), "another deletion came before");
}

#[test]
fn a_ban_refused_in_the_room_shown_goes_nowhere_else() {
    let (core, session, client) = in_club();
    open(&core, &session, BOB);
    client.fail_next(Operation::Moderate, "down");
    core.ask_moderation(ModerationStep::BanEverywhere);
    block_on(core.confirm_moderation(&session, "").expect("asked"));

    assert!(done_in(&client).is_empty());
    assert_eq!(vm(&core).standing, RoomStanding::Role(RoomRole::Member));
    assert!(vm(&core).asking.is_some_and(|asking| asking.failure.is_some()));
}

const HOUR: u64 = 60 * 60 * 1000;

thread_local! {
    static NOW: Cell<u64> = const { Cell::new(1_774_711_800_000) };
}

fn now() -> u64 {
    NOW.get()
}

fn time_bob_out(core: &FakeCore, session: &Session<SignedIn>) {
    core.set_wall_clock(now);
    open(core, session, BOB);
    core.ask_moderation(ModerationStep::TimeOut(TimeoutLength::Hour));
    block_on(core.confirm_moderation(session, "").expect("asked"));
}

fn asked_to_end(core: &FakeCore) -> usize {
    let asked = core.port().take_requests();
    asked.iter().filter(|name| **name == "end_due_timeouts").count()
}

#[test]
fn a_timeout_is_shown_and_ends_when_its_time_is_over() {
    let (core, session, client) = in_books(100);
    assert_eq!(core.next_timeout(), None);
    time_bob_out(&core, &session);

    let shown = vm(&core);
    assert!(shown.timed_out.is_some());
    assert_eq!(shown.standing, RoomStanding::Role(RoomRole::Member));
    assert!(shown.steps.contains(&ModerationStep::EndTimeout));
    assert_eq!(core.next_timeout(), Some(Duration::from_mins(1)));
    core.port().take_requests();
    block_on(core.end_timeouts(&session));
    assert_eq!(asked_to_end(&core), 0, "it was asked about too early");

    NOW.set(now() + HOUR);
    block_on(core.end_timeouts(&session));
    assert_eq!(vm(&core).timed_out, None);
    assert_eq!(core.next_timeout(), None);
    let powers = block_on(client.member_powers(ROOM, BOB)).expect("Bob is there");
    assert_eq!(powers.level, 0);
}

#[test]
fn a_timeout_is_ended_early_and_a_moderator_stays_one() {
    let (core, session, client) = in_books(100);
    open(&core, &session, BOB);
    core.ask_moderation(ModerationStep::SetRole(RoomRole::Moderator));
    block_on(core.confirm_moderation(&session, "").expect("asked"));
    time_bob_out(&core, &session);
    core.ask_moderation(ModerationStep::EndTimeout);
    block_on(core.confirm_moderation(&session, "").expect("asked"));
    assert_eq!(vm(&core).standing, RoomStanding::Role(RoomRole::Moderator));
    let powers = block_on(client.member_powers(ROOM, BOB)).expect("Bob is there");
    assert_eq!(powers.level, 50);
}

#[test]
fn a_timeout_that_is_over_while_photon_is_closed_ends_at_the_next_start() {
    let (core, session, client) = in_books(100);
    time_bob_out(&core, &session);
    NOW.set(now() + 5 * HOUR);

    let (next, session) = signed_in_core(&client);
    next.set_wall_clock(now);
    block_on(next.read_timeouts(&session));
    assert!(next.next_timeout().is_some_and(|wait| wait < Duration::from_secs(1)));
    block_on(next.end_timeouts(&session));
    assert!(block_on(client.timeouts()).expect("read").is_empty());
}

#[test]
fn a_timeout_that_cannot_be_ended_yet_is_asked_about_again_a_minute_later() {
    let (core, session, client) = in_books(100);
    time_bob_out(&core, &session);
    NOW.set(now() + HOUR);
    client.fail_next(Operation::Timeouts, "down");
    core.port().take_requests();
    block_on(core.end_timeouts(&session));
    block_on(core.end_timeouts(&session));
    assert_eq!(asked_to_end(&core), 1, "it was asked again at once");
    assert_eq!(core.next_timeout(), Some(Duration::from_mins(1)));

    NOW.set(now() + 60_000);
    block_on(core.end_timeouts(&session));
    assert_eq!(vm(&core).timed_out, None);
}
