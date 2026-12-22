//! The contract of [`RoomsApi`]: the list opens in order, rooms and direct messages are made,
//! invites are answered, and a refused request says why.

use super::{Contract, Failures, expect_eq};
use crate::rooms::{Membership, NewRoom, RoomsApi, RoomsFailure};
use crate::session::{BoxFuture, Session, SignedIn};

/// A core to test, plus what a suite needs that the contract cannot say: a signed-in
/// session, a way to run a future, and the rooms and people the core was seeded with.
pub trait RoomsSubject: RoomsApi {
    /// Run `future` to completion. The subject's futures need no timers or I/O.
    fn block_on<T>(&self, future: BoxFuture<T>) -> T;
    /// A signed-in session of the seeded account.
    fn signed_in(&self) -> Session<SignedIn>;
    /// The id of a joined room in the seed.
    fn joined_room(&self) -> &'static str;
    /// The id of a room the account is invited to in the seed.
    fn invited_room(&self) -> &'static str;
    /// The seeded account's own user id.
    fn own_user(&self) -> &'static str;
    /// A user id that is not the account's.
    fn other_user(&self) -> &'static str;
}

/// Run the checks every `RoomsApi` must pass, each on its own `make()`.
///
/// # Errors
///
/// [`Failures`] listing each check that failed.
pub fn rooms_contract<C: RoomsSubject>(make: impl Fn() -> C) -> Result<(), Failures> {
    suite().run(make)
}

fn suite<C: RoomsSubject>() -> Contract<C> {
    Contract::new("rooms")
        .check("the_list_opens_in_order_key_order", list_in_order)
        .check("a_joined_room_opens", joined_room_opens)
        .check("create_room_reports_the_new_room", create_room)
        .check("a_blank_room_name_is_refused", blank_name_refused)
        .check("a_dm_is_reused_for_the_same_user", dm_reused)
        .check("a_dm_with_oneself_or_a_bad_id_is_refused", dm_refused)
        .check("a_blank_dm_user_id_is_refused", blank_user_refused)
        .check("accepting_an_invite_joins_at_once", accept_invite)
        .check("declining_an_invite_drops_the_room", decline_invite)
        .check("text_that_is_not_a_room_id_is_refused", parse_refused)
}

pub(super) fn open_list<C: RoomsSubject>(subject: &C, session: &Session<SignedIn>) -> Result<(), String> {
    subject
        .block_on(subject.start_room_list(session))
        .map_err(|failure| format!("the list did not open: {failure}"))?;
    for _ in 0..1000 {
        subject.poll_room_list(session);
        if subject.rooms().snapshot().loaded {
            return Ok(());
        }
        std::thread::yield_now();
    }
    Err("the list never reported its first batch".to_owned())
}

fn membership_of<C: RoomsSubject>(subject: &C, id: &str) -> Option<Membership> {
    subject
        .room_list()
        .snapshot()
        .iter()
        .find(|row| row.id.as_str() == id)
        .map(|row| row.membership)
}

fn list_in_order<C: RoomsSubject>(subject: &C) -> Result<(), String> {
    let session = subject.signed_in();
    open_list(subject, &session)?;
    let rows = subject.room_list().snapshot();
    if rows.is_empty() {
        return Err("the seeded rooms are missing".to_owned());
    }
    let keys: Vec<u32> = rows.iter().map(|row| row.order_key).collect();
    let wanted: Vec<u32> = (0..u32::try_from(rows.len()).map_err(|e| e.to_string())?).collect();
    expect_eq("order keys", &keys, &wanted)
}

fn joined_room_opens<C: RoomsSubject>(subject: &C) -> Result<(), String> {
    let session = subject.signed_in();
    open_list(subject, &session)?;
    let id = subject
        .parse_room_id(subject.joined_room())
        .map_err(|failure| failure.to_string())?;
    let opened = subject
        .block_on(subject.open_room(&session, id.clone()))
        .map_err(|failure| failure.to_string())?;
    expect_eq("opened room", &opened, &id)
}

fn create_room<C: RoomsSubject>(subject: &C) -> Result<(), String> {
    let session = subject.signed_in();
    open_list(subject, &session)?;
    let room = NewRoom {
        name: "Planning".to_owned(),
        ..NewRoom::default()
    };
    let id = subject
        .block_on(subject.create_room(&session, room))
        .map_err(|failure| failure.to_string())?;
    let vm = subject.rooms().snapshot();
    expect_eq("busy", &vm.create.busy, &false)?;
    expect_eq("created", &vm.create.done, &Some(id))
}

fn blank_name_refused<C: RoomsSubject>(subject: &C) -> Result<(), String> {
    let session = subject.signed_in();
    open_list(subject, &session)?;
    for name in ["", " \t "] {
        let room = NewRoom {
            name: name.to_owned(),
            ..NewRoom::default()
        };
        let result = subject.block_on(subject.create_room(&session, room));
        expect_eq("blank name", &result, &Err(RoomsFailure::MissingName))?;
        let vm = subject.rooms().snapshot();
        expect_eq("busy", &vm.create.busy, &false)?;
        expect_eq(
            "failure shown",
            &vm.create.failure,
            &Some(RoomsFailure::MissingName),
        )?;
    }
    Ok(())
}

fn blank_user_refused<C: RoomsSubject>(subject: &C) -> Result<(), String> {
    let session = subject.signed_in();
    for user in ["", "  "] {
        let result = subject.block_on(subject.start_dm(&session, user.to_owned()));
        expect_eq("blank user id", &result, &Err(RoomsFailure::MissingUserId))?;
        let vm = subject.rooms().snapshot();
        expect_eq("busy", &vm.start_dm.busy, &false)?;
        expect_eq(
            "failure shown",
            &vm.start_dm.failure,
            &Some(RoomsFailure::MissingUserId),
        )?;
    }
    Ok(())
}

fn dm_reused<C: RoomsSubject>(subject: &C) -> Result<(), String> {
    let session = subject.signed_in();
    let first = subject
        .block_on(subject.start_dm(&session, subject.other_user().to_owned()))
        .map_err(|failure| failure.to_string())?;
    let second = subject
        .block_on(subject.start_dm(&session, subject.other_user().to_owned()))
        .map_err(|failure| failure.to_string())?;
    expect_eq("second dm", &second, &first)
}

fn dm_refused<C: RoomsSubject>(subject: &C) -> Result<(), String> {
    let session = subject.signed_in();
    let own = subject.block_on(subject.start_dm(&session, subject.own_user().to_owned()));
    expect_eq("own id", &own, &Err(RoomsFailure::OwnUserId))?;
    let bad = subject.block_on(subject.start_dm(&session, "nobody".to_owned()));
    expect_eq(
        "bad id",
        &bad,
        &Err(RoomsFailure::InvalidUserId {
            user_id: "nobody".to_owned(),
        }),
    )?;
    let vm = subject.rooms().snapshot();
    expect_eq(
        "failure shown",
        &vm.start_dm.failure,
        &Some(RoomsFailure::InvalidUserId {
            user_id: "nobody".to_owned(),
        }),
    )
}

fn accept_invite<C: RoomsSubject>(subject: &C) -> Result<(), String> {
    let session = subject.signed_in();
    open_list(subject, &session)?;
    let id = subject
        .parse_room_id(subject.invited_room())
        .map_err(|failure| failure.to_string())?;
    expect_eq(
        "before",
        &membership_of(subject, subject.invited_room()),
        &Some(Membership::Invited),
    )?;
    subject
        .block_on(subject.answer_invite(&session, id, true))
        .map_err(|failure| failure.to_string())?;
    expect_eq(
        "after",
        &membership_of(subject, subject.invited_room()),
        &Some(Membership::Joined),
    )?;
    expect_eq("busy", &subject.rooms().snapshot().invite.busy, &false)
}

fn decline_invite<C: RoomsSubject>(subject: &C) -> Result<(), String> {
    let session = subject.signed_in();
    open_list(subject, &session)?;
    let id = subject
        .parse_room_id(subject.invited_room())
        .map_err(|failure| failure.to_string())?;
    subject
        .block_on(subject.answer_invite(&session, id, false))
        .map_err(|failure| failure.to_string())?;
    subject.poll_room_list(&session);
    expect_eq(
        "after",
        &membership_of(subject, subject.invited_room()),
        &None,
    )
}

fn parse_refused<C: RoomsSubject>(subject: &C) -> Result<(), String> {
    expect_eq(
        "parse",
        &subject.parse_room_id("general"),
        &Err(RoomsFailure::UnknownRoom {
            room_id: "general".to_owned(),
        }),
    )
}
