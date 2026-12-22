//! The contract of [`LeaveApi`]: the card asks first, leaving drops the room from the list and
//! from the screen, and keeping the room changes nothing.

use super::rooms::{RoomsSubject, open_list};
use super::{Contract, Failures, expect_eq};
use crate::RoomId;
use crate::leave::LeaveApi;
use crate::rooms::RoomOpenState;
use crate::session::{Session, SignedIn};

/// Run the checks every `LeaveApi` must pass, each on its own `make()`.
///
/// # Errors
///
/// [`Failures`] listing each check that failed.
pub fn leave_contract<C: LeaveApi + RoomsSubject>(make: impl Fn() -> C) -> Result<(), Failures> {
    suite().run(make)
}

fn suite<C: LeaveApi + RoomsSubject>() -> Contract<C> {
    Contract::new("leave")
        .check("asking_opens_the_card_at_once", asking_opens)
        .check("keeping_the_room_changes_nothing", keeping)
        .check(
            "a_room_is_not_left_before_the_check_ends",
            not_before_checked,
        )
        .check("leaving_drops_the_room_and_closes_it", leaving)
        .check("a_room_that_is_not_listed_opens_no_card", unknown_room)
}

fn ready<C: LeaveApi + RoomsSubject>(subject: &C) -> Result<(Session<SignedIn>, RoomId), String> {
    let session = subject.signed_in();
    open_list(subject, &session)?;
    let room = subject
        .parse_room_id(subject.joined_room())
        .map_err(|failure| failure.to_string())?;
    Ok((session, room))
}

fn listed<C: RoomsSubject>(subject: &C, room: &RoomId) -> bool {
    subject
        .room_list()
        .snapshot()
        .iter()
        .any(|row| row.id == *room)
}

fn asking_opens<C: LeaveApi + RoomsSubject>(subject: &C) -> Result<(), String> {
    let (session, room) = ready(subject)?;
    let check = subject
        .ask_leave(&session, room.clone())
        .ok_or("nothing reads who else is in the room")?;
    let card = subject.leaving().snapshot();
    let card = card.as_ref().as_ref().ok_or("no card opened")?;
    expect_eq("the card's room", &card.room, &room)?;
    expect_eq("checking", &card.checking, &true)?;
    subject.block_on(check);
    let card = subject.leaving().snapshot();
    let card = card.as_ref().as_ref().ok_or("the check closed the card")?;
    expect_eq("checking after the check", &card.checking, &false)
}

fn keeping<C: LeaveApi + RoomsSubject>(subject: &C) -> Result<(), String> {
    let (session, room) = ready(subject)?;
    if let Some(check) = subject.ask_leave(&session, room.clone()) {
        subject.block_on(check);
    }
    subject.keep_room();
    expect_eq("a card", &subject.leaving().snapshot().is_some(), &false)?;
    expect_eq("listed", &listed(subject, &room), &true)?;
    let left = subject.confirm_leave(&session).is_some();
    expect_eq("leaving with no card", &left, &false)
}

fn not_before_checked<C: LeaveApi + RoomsSubject>(subject: &C) -> Result<(), String> {
    let (session, room) = ready(subject)?;
    let check = subject.ask_leave(&session, room);
    let early = subject.confirm_leave(&session).is_some();
    drop(check);
    expect_eq("leaving before the check ended", &early, &false)
}

fn leaving<C: LeaveApi + RoomsSubject>(subject: &C) -> Result<(), String> {
    let (session, room) = ready(subject)?;
    subject
        .block_on(subject.open_room(&session, room.clone()))
        .map_err(|failure| failure.to_string())?;
    if let Some(check) = subject.ask_leave(&session, room.clone()) {
        subject.block_on(check);
    }
    let leave = subject
        .confirm_leave(&session)
        .ok_or("a checked card did not leave")?;
    let busy = subject
        .leaving()
        .snapshot()
        .as_ref()
        .as_ref()
        .map(|card| card.busy);
    expect_eq("busy while leaving", &busy, &Some(true))?;
    let left = subject.block_on(leave);
    expect_eq("the room left", &left, &Ok(room.clone()))?;
    expect_eq("a card", &subject.leaving().snapshot().is_some(), &false)?;
    expect_eq("listed", &listed(subject, &room), &false)?;
    expect_eq(
        "the open room",
        &subject.rooms().snapshot().open,
        &RoomOpenState::Idle,
    )
}

fn unknown_room<C: LeaveApi + RoomsSubject>(subject: &C) -> Result<(), String> {
    let (session, _) = ready(subject)?;
    let nowhere = subject
        .parse_room_id("!nowhere:example.org")
        .map_err(|failure| failure.to_string())?;
    let asked = subject.ask_leave(&session, nowhere).is_some();
    expect_eq("a check", &asked, &false)?;
    expect_eq("a card", &subject.leaving().snapshot().is_some(), &false)
}
