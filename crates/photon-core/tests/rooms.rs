//! The rooms area through `RoomsApi`, with no Bevy and no network: the contract suite over the
//! fake port, then what a request does to the list and to the state around it.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

mod support;

use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};

use photon_client::fake::{FakeClient, Operation};
use photon_client::{CallMember, Media, RoomPowers, UnreadCounts};
use photon_client::{Membership as PortMembership, RoomKind as PortKind, RoomSummary};
use photon_api::contract::leave::leave_contract;
use photon_api::contract::rooms::{RoomsSubject, rooms_contract};
use photon_api::leave::{LeaveApi, LeaveVm};
use photon_api::navigation::{NavigationApi, RailEntry};
use photon_api::rooms::{
    CallPerson, Membership, NewRoom, RoomKind, RoomOpenState, RoomRow, RoomsApi, RoomsFailure,
    RoomsVm, UnreadBadge,
};
use photon_api::spaces::SpacesApi;
use photon_api::session::{BoxFuture, Session, SessionApi, SignedIn, SignedOut};
use photon_api::{ListDiff, Observable, ObservableList, RoomId, UserId};
use photon_core::{Core, FakeCore, FakePort};
use support::{block_on, signed_in};

const USER: &str = "@tester1:example.org";
const PASSWORD: &str = "correct horse battery staple";
const JOINED: &str = "!joined:example.org";
const INVITE: &str = "!invite:example.org";
const FRIEND: &str = "@friend:example.org";
const SECOND: &str = "!second:example.org";

fn summary(id: &str, name: &str, membership: PortMembership) -> RoomSummary {
    RoomSummary {
        call: Vec::new(),
        avatar: None,
        room_id: id.to_owned(),
        display_name: name.to_owned(),
        encrypted: true,
        call_intent: photon_client::CallIntent::Unspecified,
        unread: UnreadCounts::default(),
        membership,
        kind: PortKind::Room,
        powers: RoomPowers::default(),
        marks: photon_client::RoomMarks::default(),
        topic: None,
        versions: photon_client::RoomVersions::default(),
        public: false,
    }
}

fn seeded() -> FakeClient {
    FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(summary(JOINED, "General", PortMembership::Joined), vec![])
        .with_room(
            summary(INVITE, "Book club", PortMembership::Invited),
            vec![],
        )
}

fn core_over(client: &FakeClient) -> (FakeCore, Session<SignedOut>) {
    Core::new(FakePort::new(client.clone()))
}

fn open_list(core: &FakeCore, session: &Session<SignedIn>) {
    block_on(core.start_room_list(session)).expect("the list opens");
    for _ in 0..1000 {
        core.poll_room_list(session);
        if core.rooms().snapshot().loaded {
            return;
        }
        std::thread::yield_now();
    }
    panic!("the list never loaded");
}

fn id(core: &FakeCore, text: &str) -> RoomId {
    core.parse_room_id(text).expect("a room id")
}

fn membership(core: &FakeCore, room: &str) -> Option<Membership> {
    core.room_list()
        .snapshot()
        .iter()
        .find(|row| row.id.as_str() == room)
        .map(|row| row.membership)
}

/// The core under the contract, with the entry token it has not handed out yet.
struct Subject(FakeCore, Mutex<Option<Session<SignedOut>>>);

impl Subject {
    fn new((core, entry): (FakeCore, Session<SignedOut>)) -> Self {
        Self(core, Mutex::new(Some(entry)))
    }
}

impl RoomsApi for Subject {
    fn room_list(&self) -> &ObservableList<RoomRow> {
        self.0.room_list()
    }

    fn rooms(&self) -> &Observable<RoomsVm> {
        self.0.rooms()
    }

    fn parse_room_id(&self, text: &str) -> Result<RoomId, RoomsFailure> {
        self.0.parse_room_id(text)
    }

    fn forget_dialog_results(&self) {
        self.0.forget_dialog_results();
    }

    fn forget_invite_failure(&self) {
        self.0.forget_invite_failure();
    }

    fn reject_open_room(&self, room: &str, failure: RoomsFailure) {
        self.0.reject_open_room(room, failure);
    }

    fn start_room_list(&self, s: &Session<SignedIn>) -> BoxFuture<Result<(), RoomsFailure>> {
        self.0.start_room_list(s)
    }

    fn poll_room_list(&self, s: &Session<SignedIn>) {
        self.0.poll_room_list(s);
    }

    fn open_room(
        &self,
        s: &Session<SignedIn>,
        room: RoomId,
    ) -> BoxFuture<Result<RoomId, RoomsFailure>> {
        self.0.open_room(s, room)
    }

    fn create_room(
        &self,
        s: &Session<SignedIn>,
        room: NewRoom,
    ) -> BoxFuture<Result<RoomId, RoomsFailure>> {
        self.0.create_room(s, room)
    }

    fn start_dm(
        &self,
        s: &Session<SignedIn>,
        user: String,
    ) -> BoxFuture<Result<RoomId, RoomsFailure>> {
        self.0.start_dm(s, user)
    }

    fn start_group_dm(
        &self,
        s: &Session<SignedIn>,
        users: Vec<String>,
    ) -> BoxFuture<Result<RoomId, RoomsFailure>> {
        self.0.start_group_dm(s, users)
    }

    fn answer_invite(
        &self,
        s: &Session<SignedIn>,
        room: RoomId,
        accept: bool,
    ) -> BoxFuture<Result<(), RoomsFailure>> {
        self.0.answer_invite(s, room, accept)
    }
}

impl LeaveApi for Subject {
    fn leaving(&self) -> &Observable<Option<LeaveVm>> {
        self.0.leaving()
    }

    fn ask_leave(&self, s: &Session<SignedIn>, room: RoomId) -> Option<BoxFuture<()>> {
        self.0.ask_leave(s, room)
    }

    fn confirm_leave(
        &self,
        s: &Session<SignedIn>,
    ) -> Option<BoxFuture<Result<RoomId, RoomsFailure>>> {
        self.0.confirm_leave(s)
    }

    fn hand_over(&self, s: &Session<SignedIn>, user: &UserId) -> Option<BoxFuture<()>> {
        self.0.hand_over(s, user)
    }

    fn keep_room(&self) {
        self.0.keep_room();
    }
}

impl RoomsSubject for Subject {
    fn block_on<T>(&self, future: BoxFuture<T>) -> T {
        block_on(future)
    }

    fn signed_in(&self) -> Session<SignedIn> {
        let entry = self
            .1
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .expect("the contract signs in once per core");
        signed_in(&self.0, entry, USER, PASSWORD)
    }

    fn joined_room(&self) -> &'static str {
        JOINED
    }

    fn invited_room(&self) -> &'static str {
        INVITE
    }

    fn own_user(&self) -> &'static str {
        USER
    }

    fn other_user(&self) -> &'static str {
        FRIEND
    }
}

#[test]
fn the_fake_core_passes_the_rooms_contract() {
    let result = rooms_contract(|| Subject::new(core_over(&seeded())));
    assert!(
        result.is_ok(),
        "{}",
        result.err().map(|f| f.to_string()).unwrap_or_default()
    );
}

#[test]
fn the_fake_core_passes_the_leave_contract() {
    let result = leave_contract(|| Subject::new(core_over(&seeded())));
    assert!(
        result.is_ok(),
        "{}",
        result.err().map(|f| f.to_string()).unwrap_or_default()
    );
}

#[test]
fn rows_carry_what_the_list_draws() {
    let mut busy = summary(JOINED, "General", PortMembership::Joined);
    busy.unread = UnreadCounts {
        messages: 5,
        notifications: 3,
        highlights: 1,
    };
    let mut quiet = summary("!quiet:example.org", "Quiet", PortMembership::Joined);
    quiet.unread.messages = 2;
    let mut space = summary("!space:example.org", "Space", PortMembership::Joined);
    space.kind = PortKind::Space {
        children: vec![JOINED.to_owned()],
    };
    let client = FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(busy, vec![])
        .with_room(quiet, vec![])
        .with_room(space, vec![]);
    let (core, entry) = core_over(&client);
    let session = signed_in(&core, entry, USER, PASSWORD);

    open_list(&core, &session);

    let rows = core.room_list().snapshot();
    assert_eq!(rows[0].unread, UnreadBadge::Count(3));
    assert_eq!(rows[0].mentions, 1);
    assert_eq!(rows[1].unread, UnreadBadge::Dot);
    assert!(matches!(&rows[2].kind, RoomKind::Space { children } if children.len() == 1));
}

#[test]
fn rows_carry_the_room_picture_and_who_is_in_its_call() {
    let mut room = summary(JOINED, "General", PortMembership::Joined);
    room.avatar = Some(Media::plain("mxc://example.org/room"));
    room.call = vec![
        CallMember {
            user_id: FRIEND.to_owned(),
            display_name: Some("Friend".to_owned()),
            avatar: Some(Media::plain("mxc://example.org/friend")),
        },
        CallMember {
            user_id: USER.to_owned(),
            display_name: None,
            avatar: None,
        },
    ];
    let quiet = summary("!quiet:example.org", "Quiet", PortMembership::Joined);
    let client = FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(room, vec![])
        .with_room(quiet, vec![]);
    let (core, entry) = core_over(&client);
    let session = signed_in(&core, entry, USER, PASSWORD);

    open_list(&core, &session);

    let rows = core.room_list().snapshot();
    assert_eq!(rows[0].avatar.as_deref(), Some("mxc://example.org/room"));
    assert_eq!(
        *rows[0].call,
        [
            CallPerson {
                user: UserId::new(FRIEND),
                name: Arc::from("Friend"),
                avatar: Some(Arc::from("mxc://example.org/friend")),
            },
            CallPerson {
                user: UserId::new(USER),
                name: Arc::from("tester1"),
                avatar: None,
            },
        ],
        "a person with no display name shows their id's local part"
    );
    assert!(rows[0].in_call());
    assert_eq!(rows[1].avatar, None);
    assert!(!rows[1].in_call());
}

#[test]
fn a_refused_create_says_why_and_keeps_nothing() {
    let client = seeded();
    client.fail_next(Operation::CreateRoom, "secret-internal-detail");
    let (core, entry) = core_over(&client);
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);

    let result = block_on(core.create_room(
        &session,
        NewRoom {
            name: "Planning".to_owned(),
            ..NewRoom::default()
        },
    ));

    let failure = result.expect_err("the server refused");
    assert!(!failure.to_string().contains("secret-internal-detail"));
    let vm = core.rooms().snapshot();
    assert!(!vm.create.busy && vm.create.done.is_none());
    assert_eq!(vm.create.failure, Some(failure));
}

#[test]
fn blank_dialog_input_never_reaches_the_port() {
    let client = seeded();
    // Any request that reaches the port fails with this, not with the blank-input failure.
    client.fail_always(Operation::CreateRoom, "the port was asked");
    client.fail_always(Operation::StartDm, "the port was asked");
    let (core, entry) = core_over(&client);
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);

    for blank in ["", "   ", "\t\n"] {
        let created = block_on(core.create_room(
            &session,
            NewRoom {
                name: blank.to_owned(),
                topic: "a topic".to_owned(),
                ..NewRoom::default()
            },
        ));
        assert_eq!(created, Err(RoomsFailure::MissingName), "name {blank:?}");
        let started = block_on(core.start_dm(&session, blank.to_owned()));
        assert_eq!(started, Err(RoomsFailure::MissingUserId), "user {blank:?}");
    }
    let vm = core.rooms().snapshot();
    assert_eq!(vm.create.failure, Some(RoomsFailure::MissingName));
    assert_eq!(vm.start_dm.failure, Some(RoomsFailure::MissingUserId));
    assert!(!vm.create.busy && !vm.start_dm.busy);
}

#[test]
fn dialog_input_reaches_the_port_trimmed() {
    let (core, entry) = core_over(&seeded());
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);

    let room = block_on(core.create_room(
        &session,
        NewRoom {
            name: "  Planning \t".to_owned(),
            ..NewRoom::default()
        },
    ))
    .expect("the room is created");
    let dm = block_on(core.start_dm(&session, format!("  {FRIEND} ")))
        .expect("a padded user id still starts the chat");
    for _ in 0..1000 {
        core.poll_room_list(&session);
        std::thread::yield_now();
    }

    let rows = core.room_list().snapshot();
    let name = |id: &RoomId| {
        rows.iter()
            .find(|row| row.id == *id)
            .map(|row| row.name.clone())
    };
    assert_eq!(name(&room).as_deref(), Some("Planning"));
    assert_eq!(name(&dm).as_deref(), Some(FRIEND));
}

#[test]
fn a_chat_with_several_people_is_one_room_whatever_their_order() {
    let (core, entry) = core_over(&seeded());
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);
    let start = |users: &[&str]| {
        let users = users.iter().map(|&user| user.to_owned()).collect();
        block_on(core.start_group_dm(&session, users))
    };
    let (bob, cat) = ("@bob:example.org", "@cat:example.org");

    let both = start(&[bob, " @cat:example.org "]).expect("the chat starts");
    assert_eq!(start(&[cat, bob, cat]), Ok(both.clone()));
    let alone = block_on(core.start_dm(&session, bob.to_owned())).expect("the chat starts");
    assert_ne!(alone, both, "the chat with Bob alone is the one with Cat in it");
    assert_eq!(start(&[bob, bob]), Ok(alone), "one person is no group");

    assert_eq!(start(&[]), Err(RoomsFailure::MissingUserId));
    assert_eq!(start(&[bob, "  "]), Err(RoomsFailure::MissingUserId));
    assert!(start(&[bob, USER]).is_err(), "the user is in the chat already");
    assert!(!core.rooms().snapshot().start_dm.busy);
}

#[test]
fn a_second_create_while_one_runs_is_ignored() {
    let (core, entry) = core_over(&seeded());
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);
    let named = || NewRoom {
        name: "Planning".to_owned(),
        ..NewRoom::default()
    };

    let first = core.create_room(&session, named());
    let second = block_on(core.create_room(&session, named()));

    assert_eq!(second, Err(RoomsFailure::Busy));
    assert!(core.rooms().snapshot().create.busy);
    block_on(first).expect("the first create finishes");
    assert!(!core.rooms().snapshot().create.busy);
}

#[test]
fn forgetting_dialog_results_clears_the_last_room() {
    let (core, entry) = core_over(&seeded());
    let session = signed_in(&core, entry, USER, PASSWORD);
    block_on(core.start_dm(&session, FRIEND.to_owned())).expect("dm");
    assert!(core.rooms().snapshot().start_dm.done.is_some());

    core.forget_dialog_results();

    assert_eq!(core.rooms().snapshot().start_dm.done, None);
}

#[test]
fn a_refused_dm_says_why_without_internals() {
    let client = FakeClient::new().with_account(USER, PASSWORD);
    client.fail_next(Operation::StartDm, "secret-internal-detail");
    let (core, entry) = core_over(&client);
    let session = signed_in(&core, entry, USER, PASSWORD);

    let failure = block_on(core.start_dm(&session, FRIEND.to_owned())).expect_err("refused");

    assert!(!failure.to_string().contains("secret-internal-detail"));
    assert_eq!(core.rooms().snapshot().start_dm.failure, Some(failure));
}

#[test]
fn a_new_dm_is_listed_and_a_second_start_reuses_the_room() {
    let client = FakeClient::new().with_account(USER, PASSWORD);
    let (core, entry) = core_over(&client);
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);

    let first = block_on(core.start_dm(&session, FRIEND.to_owned())).expect("dm");
    core.poll_room_list(&session);
    let second = block_on(core.start_dm(&session, FRIEND.to_owned())).expect("dm again");
    core.poll_room_list(&session);

    assert_eq!(first, second);
    let rows = core.room_list().snapshot();
    let listed: Vec<_> = rows.iter().filter(|row| row.id == first).collect();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].kind, RoomKind::Direct);
}

#[test]
fn a_refused_answer_keeps_the_invite_and_says_why() {
    let client = seeded();
    client.fail_next(Operation::AcceptInvite, "secret-internal-detail");
    let (core, entry) = core_over(&client);
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);

    let failure =
        block_on(core.answer_invite(&session, id(&core, INVITE), true)).expect_err("refused");

    assert!(!failure.to_string().contains("secret-internal-detail"));
    assert_eq!(membership(&core, INVITE), Some(Membership::Invited));
    let vm = core.rooms().snapshot();
    assert!(!vm.invite.busy);
    assert_eq!(vm.invite.failure, Some(failure));
}

#[test]
fn signing_out_empties_the_list_and_the_results() {
    let (core, entry) = core_over(&seeded());
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);
    block_on(core.start_dm(&session, FRIEND.to_owned())).expect("dm");
    assert!(!core.room_list().snapshot().is_empty());

    drop(block_on(core.sign_out(session)));

    assert!(core.room_list().snapshot().is_empty());
    assert_eq!(*core.rooms().snapshot(), RoomsVm::default());
}

fn many_rooms(count: usize) -> Vec<RoomSummary> {
    (0..count)
        .map(|n| {
            summary(
                &format!("!room{n}:example.org"),
                &format!("Room {n}"),
                PortMembership::Joined,
            )
        })
        .collect()
}

/// US5 scenario 2: one room changing in a list of 500 reaches the GUI as that one change, and
/// the other rows keep the strings they had rather than new copies.
#[test]
fn one_room_changing_in_500_arrives_as_one_set() {
    let rooms = many_rooms(500);
    let client = rooms.iter().cloned().fold(
        FakeClient::new().with_account(USER, PASSWORD),
        |client, room| client.with_room(room, vec![]),
    );
    let (core, entry) = core_over(&client);
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);
    let before = core.room_list().snapshot();
    let version = core.room_list().version();

    let mut changed = rooms;
    changed[42].unread.messages = 1;
    core.port().report_rooms(changed);
    core.poll_room_list(&session);

    let diffs = core
        .room_list()
        .diffs_since(version)
        .expect("the log reaches back");
    let [ListDiff::Set { index: 42, item }] = &*diffs else {
        panic!("expected one Set at 42, got {} diffs", diffs.len());
    };
    assert_eq!(item.unread, UnreadBadge::Dot);
    let after = core.room_list().snapshot();
    assert_eq!(after.len(), 500);
    for (index, (old, new)) in before.iter().zip(after.iter()).enumerate() {
        if index != 42 {
            assert!(
                Arc::ptr_eq(&old.name, &new.name)
                    && old.id.as_str().as_ptr() == new.id.as_str().as_ptr(),
                "row {index} was copied though it did not change"
            );
        }
    }
}

/// A message moves its room to the top: that one row moves, the others keep their strings, and
/// the state beside the list, which did not change, is not published again.
#[test]
fn a_room_moving_to_the_top_of_500_moves_one_row_alone() {
    let rooms = many_rooms(500);
    let client = rooms.iter().cloned().fold(
        FakeClient::new().with_account(USER, PASSWORD),
        |client, room| client.with_room(room, vec![]),
    );
    let (core, entry) = core_over(&client);
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);
    let before = core.room_list().snapshot();
    let (version, state) = (core.room_list().version(), core.rooms().version());

    let mut value = rooms[499].clone();
    value.unread.messages = 1;
    core.port().report_room_changes(vec![
        photon_client::ListDiff::Remove { index: 499 },
        photon_client::ListDiff::Insert { index: 0, value },
    ]);
    core.poll_room_list(&session);

    let diffs = core.room_list().diffs_since(version).expect("the log reaches back");
    assert!(
        matches!(
            &*diffs,
            [ListDiff::Remove { index: 499 }, ListDiff::Insert { index: 0, item }]
                if item.unread == UnreadBadge::Dot
        ),
        "{diffs:?}"
    );
    let after = core.room_list().snapshot();
    assert_eq!(after[0].id, before[499].id);
    for (old, new) in before.iter().zip(after.iter().skip(1)) {
        assert!(Arc::ptr_eq(&old.name, &new.name), "{} was copied", old.id);
    }
    assert_eq!(core.rooms().version(), state);
}

#[test]
fn only_a_room_the_user_moderates_has_the_moderate_token() {
    let mut moderated = summary(JOINED, "General", PortMembership::Joined);
    moderated.powers = RoomPowers {
        moderate: true,
        ..RoomPowers::default()
    };
    let plain = summary("!plain:example.org", "Plain", PortMembership::Joined);
    let client = FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(moderated, vec![])
        .with_room(plain, vec![]);
    let (core, entry) = core_over(&client);
    let session = signed_in(&core, entry, USER, PASSWORD);

    open_list(&core, &session);

    let rows = core.room_list().snapshot();
    assert!(rows[0].moderate.is_some());
    assert!(rows[1].moderate.is_none());
}

#[test]
fn only_a_room_the_user_may_edit_has_the_edit_token() {
    let mut editable = summary(JOINED, "General", PortMembership::Joined);
    editable.powers = RoomPowers {
        edit_room: true,
        ..RoomPowers::default()
    };
    let plain = summary("!plain:example.org", "Plain", PortMembership::Joined);
    let client = FakeClient::new()
        .with_account(USER, PASSWORD)
        .with_room(editable, vec![])
        .with_room(plain, vec![]);
    let (core, entry) = core_over(&client);
    let session = signed_in(&core, entry, USER, PASSWORD);

    open_list(&core, &session);

    let rows = core.room_list().snapshot();
    assert!(rows[0].edit_room.is_some());
    assert!(rows[0].moderate.is_none());
    assert!(rows[1].edit_room.is_none());
}

#[test]
fn a_second_answer_while_one_runs_is_ignored() {
    let (core, entry) = core_over(&seeded());
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);

    let first = core.answer_invite(&session, id(&core, INVITE), true);
    let second = block_on(core.answer_invite(&session, id(&core, INVITE), false));

    assert_eq!(second, Err(RoomsFailure::Busy));
    assert!(core.rooms().snapshot().invite.busy);
    block_on(first).expect("the first answer finishes");
    assert!(!core.rooms().snapshot().invite.busy);
}

#[test]
fn accepting_an_invite_keeps_its_card_open() {
    let (core, entry) = core_over(&seeded());
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);
    let invite = id(&core, INVITE);
    block_on(core.open_room(&session, invite.clone())).expect("the invite card opens");

    block_on(core.answer_invite(&session, invite.clone(), true)).expect("the invite is accepted");

    assert_eq!(
        core.rooms().snapshot().open,
        RoomOpenState::Invited { room: invite }
    );
}

#[test]
fn a_refused_decline_keeps_the_invite_card_open() {
    let client = seeded();
    client.fail_next(Operation::DeclineInvite, "secret-internal-detail");
    let (core, entry) = core_over(&client);
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);
    let invite = id(&core, INVITE);
    block_on(core.open_room(&session, invite.clone())).expect("the invite card opens");

    let failure = block_on(core.answer_invite(&session, invite.clone(), false))
        .expect_err("the decline is refused");

    assert_eq!(
        core.rooms().snapshot().open,
        RoomOpenState::Invited { room: invite }
    );
    assert_eq!(core.rooms().snapshot().invite.failure, Some(failure));
}

#[test]
fn forgetting_an_invite_failure_clears_it() {
    let client = seeded();
    client.fail_next(Operation::AcceptInvite, "secret-internal-detail");
    let (core, entry) = core_over(&client);
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);
    block_on(core.answer_invite(&session, id(&core, INVITE), true)).expect_err("refused");
    assert!(core.rooms().snapshot().invite.failure.is_some());

    core.forget_invite_failure();

    assert_eq!(core.rooms().snapshot().invite.failure, None);
}

fn poll_now<T>(future: &mut BoxFuture<T>) -> Option<T> {
    let mut cx = Context::from_waker(Waker::noop());
    match future.as_mut().poll(&mut cx) {
        Poll::Ready(value) => Some(value),
        Poll::Pending => None,
    }
}

#[test]
fn an_invite_still_listed_keeps_its_card_when_the_list_changes() {
    let (core, entry) = core_over(&seeded());
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);
    let invite = id(&core, INVITE);
    block_on(core.open_room(&session, invite.clone())).expect("the invite card opens");

    block_on(core.start_dm(&session, FRIEND.to_owned())).expect("the direct message opens");
    core.poll_room_list(&session);

    assert_eq!(
        core.rooms().snapshot().open,
        RoomOpenState::Invited { room: invite }
    );
}

#[test]
fn a_room_list_that_will_not_start_says_why() {
    let client = seeded();
    client.fail_next(Operation::RoomList, "secret-internal-detail");
    let (core, entry) = core_over(&client);
    let session = signed_in(&core, entry, USER, PASSWORD);

    let failure = block_on(core.start_room_list(&session)).expect_err("the list is refused");

    assert!(!failure.to_string().contains("secret-internal-detail"));
    assert_eq!(core.rooms().snapshot().list_failure, Some(failure));
}

#[test]
fn an_open_begun_before_a_sign_out_cannot_answer_a_newer_open() {
    let client = seeded().with_room(summary(SECOND, "Garden", PortMembership::Joined), vec![]);
    let port = FakePort::new(client);
    let gate = port.hold_opens();
    let (core, entry) = Core::new(port);
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);
    let mut stale = core.open_room(&session, id(&core, JOINED));
    assert!(
        poll_now(&mut stale).is_none(),
        "the gate holds the first open"
    );

    let signed_out = block_on(core.sign_out(session));
    let session = signed_in(&core, signed_out.session, USER, PASSWORD);
    let mut fresh = core.open_room(&session, id(&core, SECOND));
    assert!(
        poll_now(&mut fresh).is_none(),
        "the gate holds the second open"
    );

    assert!(gate.answer_oldest(Ok(())), "the first open is answered");
    drop(block_on(stale));
    assert_eq!(
        core.rooms().snapshot().open,
        RoomOpenState::Opening {
            room: id(&core, SECOND)
        }
    );
    assert!(gate.answer_oldest(Ok(())), "the second open is answered");
    drop(block_on(fresh));
}

#[test]
fn a_room_id_needs_a_local_part_and_a_server() {
    let (core, _entry) = core_over(&seeded());
    assert!(core.parse_room_id("!room:example.org").is_ok());
    assert!(core.parse_room_id("!:example.org").is_err());
    assert!(core.parse_room_id("!room:").is_err());
}

#[test]
fn a_created_room_keeps_the_name_it_was_given() {
    let (core, entry) = core_over(&seeded());
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);

    let created = block_on(core.create_room(
        &session,
        NewRoom {
            name: "Planning".to_owned(),
            ..NewRoom::default()
        },
    ))
    .expect("the room is created");
    core.poll_room_list(&session);

    let name = core
        .room_list()
        .snapshot()
        .iter()
        .find(|row| row.id == created)
        .map(|row| row.name.to_string());
    assert_eq!(name.as_deref(), Some("Planning"));
}

/// Records which rooms' calls the core asked to watch; watches nothing.
#[derive(Default, Clone)]
struct WatchedRooms(Arc<Mutex<Vec<String>>>);

impl photon_core::call::presence_feed::PresenceFeed for WatchedRooms {
    fn watch(
        &self,
        room_id: &str,
    ) -> Result<photon_core::call::presence_feed::RoomParticipants, String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(room_id.to_owned());
        Err("recorded only".to_owned())
    }
}

#[test]
fn opening_a_room_watches_who_is_in_its_call_and_an_invite_does_not() {
    let (core, entry) = core_over(&seeded());
    core.calls().wire(
        Arc::new(photon_core::call::owner::fake::FakeCallBuilder),
        Arc::new(|_task| {}),
    );
    let watched = WatchedRooms::default();
    core.calls().watch_presence(Arc::new(watched.clone()));
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);

    block_on(core.open_room(&session, id(&core, INVITE))).expect("the invite shows");
    block_on(core.open_room(&session, id(&core, JOINED))).expect("the room opens");

    assert_eq!(
        *watched.0.lock().unwrap_or_else(PoisonError::into_inner),
        vec![JOINED.to_owned()]
    );
}

/// What the rail shows once the list caught up.
fn rail_shown(core: &FakeCore, session: &Session<SignedIn>) -> RailEntry {
    core.poll_room_list(session);
    core.navigation().snapshot().shown.clone()
}

fn space(name: &str) -> NewRoom {
    NewRoom {
        name: name.to_owned(),
        ..NewRoom::default()
    }
}

#[test]
fn the_rail_turns_to_a_new_space_once_the_list_has_it() {
    let (core, entry) = core_over(&seeded());
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);

    let made = block_on(core.create_space(&session, space("  Work ")));
    let made = made.expect("the space is created");

    assert_eq!(core.navigation().snapshot().shown, RailEntry::Home);
    assert_eq!(rail_shown(&core, &session), RailEntry::Space(made));
    assert_eq!(&*core.navigation().snapshot().title, "Work");
}

#[test]
fn the_rail_stays_where_the_user_turned_it_while_a_new_space_arrives() {
    let (core, entry) = core_over(&seeded());
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);

    block_on(core.create_space(&session, space("Work"))).expect("the space is created");
    core.show_rail_entry(RailEntry::People);

    assert_eq!(rail_shown(&core, &session), RailEntry::People);
}

#[test]
fn a_space_needs_a_name() {
    let (core, entry) = core_over(&seeded());
    let session = signed_in(&core, entry, USER, PASSWORD);
    let made = block_on(core.create_space(&session, space(" ")));
    assert_eq!(made, Err(RoomsFailure::MissingName));
    assert!(!core.rooms().snapshot().create.busy);
}

#[test]
fn an_open_invite_says_who_sent_it_and_how_they_are_known() {
    let with_friend = || {
        vec![photon_client::RoomMember {
            user_id: FRIEND.to_owned(),
            display_name: None,
            avatar: None,
            power_level: 0,
        }]
    };
    let mut chat = summary("!chat:example.org", "Friend", PortMembership::Joined);
    chat.kind = PortKind::Direct;
    let client = seeded()
        .with_inviter(INVITE, FRIEND, Some("Friend"))
        .with_room(chat, vec![])
        .with_members(JOINED, with_friend())
        .with_members("!chat:example.org", with_friend());
    let (core, entry) = core_over(&client);
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);

    block_on(core.open_room(&session, id(&core, INVITE))).expect("the invite card opens");

    let inviter = core.rooms().snapshot().inviter.clone();
    let inviter = inviter.expect("the sender is read");
    assert_eq!(inviter.user.as_str(), FRIEND);
    assert_eq!(inviter.name.as_deref(), Some("Friend"));
    assert!(inviter.chat);
    let shared: Vec<&str> = inviter.shared.iter().map(AsRef::as_ref).collect();
    assert_eq!(shared, ["General"]);

    block_on(core.open_room(&session, id(&core, JOINED))).expect("the room opens");
    assert_eq!(core.rooms().snapshot().inviter, None);
}

#[test]
fn a_late_answer_about_an_invite_does_not_show_on_another_room() {
    let client = seeded().with_inviter(INVITE, FRIEND, None);
    let (core, entry) = core_over(&client);
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);

    let late = core.open_room(&session, id(&core, INVITE));
    block_on(core.open_room(&session, id(&core, JOINED))).expect("the room opens");
    block_on(late).expect("the invite was shown");

    assert_eq!(core.rooms().snapshot().inviter, None);
}

#[test]
fn an_invite_whose_sender_cannot_be_read_still_opens() {
    let client = seeded().with_inviter(INVITE, FRIEND, None);
    client.fail_next(Operation::Inviter, "secret-internal-detail");
    let (core, entry) = core_over(&client);
    let session = signed_in(&core, entry, USER, PASSWORD);
    open_list(&core, &session);

    block_on(core.open_room(&session, id(&core, INVITE))).expect("the invite card opens");

    let invite = id(&core, INVITE);
    let rooms = core.rooms().snapshot();
    assert_eq!(rooms.open, RoomOpenState::Invited { room: invite });
    assert_eq!(rooms.inviter, None);
}
