//! The contract of [`TimelineApi`]: rows follow the open room, sending, older history,
//! receipts, typing and deleting.

use super::{Contract, Failures, expect_eq};
use crate::Millis;
use crate::session::{BoxFuture, Session, SignedIn};
use crate::timeline::{MarkRead, TimelineApi, TimelineError, TimelineRow};

/// A core to test, plus what a suite needs that the contract cannot say: a way to run a
/// future to the end and to arrange rooms at the client.
pub trait TimelineSubject: TimelineApi {
    /// Run `future` to completion. The subject's futures need no timers or I/O.
    fn block_on<T>(&self, future: BoxFuture<T>) -> T;
    /// A signed-in session. Each call builds a new one.
    fn signed_in(&self) -> Session<SignedIn>;
    /// Make a room whose latest messages, oldest first, are `messages` from other people, with
    /// `older` before them still to be paged in, open it at the client, and return its Matrix
    /// id. The core is not told: that is [`TimelineApi::show_room`].
    fn open_room(&self, messages: &[&str], older: &[&str]) -> String;
    /// Make a room whose only message, `body`, is the signed-in user's own and delivered, open
    /// it at the client, and return its Matrix id.
    fn open_room_with_own_message(&self, body: &str) -> String;
    /// Make the people in `names` typing in `room`.
    fn others_typing(&self, room: &str, names: &[&str]);
    /// How many read receipts the homeserver has taken for `room`.
    fn receipts_sent(&self, room: &str) -> u32;
}

/// Run the checks every `TimelineApi` must pass, each on its own `make()`.
///
/// # Errors
///
/// [`Failures`] listing each check that failed.
pub fn timeline_contract<C: TimelineSubject>(make: impl Fn() -> C) -> Result<(), Failures> {
    suite().run(make)
}

fn suite<C: TimelineSubject>() -> Contract<C> {
    Contract::new("timeline")
        .check(
            "with_no_room_there_is_nothing_to_do",
            nothing_without_a_room,
        )
        .check("rows_follow_the_open_room", rows_follow_the_room)
        .check("showing_no_room_forgets_the_rows", forgets_the_rows)
        .check("rows_carry_a_formatted_time", rows_carry_a_time)
        .check("a_sent_message_shows_as_a_row", send_shows_a_row)
        .check("typing_names_are_published", typing_is_published)
        .check("a_receipt_is_sent_once_per_latest_event", receipt_once)
        .check("older_history_is_paged_in_front", older_in_front)
        .check(
            "one_history_request_runs_at_a_time",
            one_history_request_at_a_time,
        )
        .check("an_own_message_can_be_deleted", own_message_deleted)
}

fn bodies(vm: &[TimelineRow]) -> Vec<&str> {
    vm.iter().map(|row| &*row.body).collect()
}

fn show<C: TimelineSubject>(subject: &C, messages: &[&str], older: &[&str]) -> String {
    let room = subject.open_room(messages, older);
    subject.show_room(Some(&room));
    subject.pump();
    room
}

fn nothing_without_a_room<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    let session = subject.signed_in();
    let vm = subject.timeline().snapshot();
    expect_eq("room", &vm.room, &None)?;
    expect_eq("row count", &vm.rows.len(), &0)?;
    if subject.load_older().is_some() {
        return Err("load_older asked for history with no room open".to_owned());
    }
    if !matches!(subject.mark_read(Millis(0)), MarkRead::Nothing) {
        return Err("mark_read sent a receipt with no room open".to_owned());
    }
    expect_eq(
        "send",
        &subject.block_on(subject.send(&session, "hello".to_owned())),
        &Err(TimelineError::NoRoomOpen),
    )
}

fn rows_follow_the_room<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    let room = show(subject, &["one", "two", "three"], &[]);
    let vm = subject.timeline().snapshot();
    expect_eq(
        "room",
        &vm.room.as_ref().map(|id| id.as_str().to_owned()),
        &Some(room),
    )?;
    expect_eq("bodies", &bodies(&vm.rows), &vec!["one", "two", "three"])
}

fn forgets_the_rows<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    show(subject, &["one"], &[]);
    subject.show_room(None);
    let vm = subject.timeline().snapshot();
    expect_eq("room", &vm.room, &None)?;
    expect_eq("row count", &vm.rows.len(), &0)
}

fn rows_carry_a_time<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    show(subject, &["one"], &[]);
    let vm = subject.timeline().snapshot();
    let time = vm.rows.first().map(|row| row.time.to_string());
    let shaped = time.as_deref().is_some_and(|time| {
        time.len() == 5
            && time.char_indices().all(|(at, c)| {
                if at == 2 {
                    c == ':'
                } else {
                    c.is_ascii_digit()
                }
            })
    });
    if shaped {
        Ok(())
    } else {
        Err(format!("expected a row time like 09:05, got {time:?}"))
    }
}

fn send_shows_a_row<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    show(subject, &["one"], &[]);
    let session = subject.signed_in();
    subject
        .block_on(subject.send(&session, "hello there".to_owned()))
        .map_err(|error| format!("send failed: {error}"))?;
    subject.pump();
    let vm = subject.timeline().snapshot();
    expect_eq("bodies", &bodies(&vm.rows), &vec!["one", "hello there"])
}

fn typing_is_published<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    let room = show(subject, &["one"], &[]);
    subject.others_typing(&room, &["Carol", "Dave"]);
    subject.pump();
    let vm = subject.timeline().snapshot();
    let names: Vec<&str> = vm.typing.iter().map(|name| &**name).collect();
    expect_eq("typing", &names, &vec!["Carol", "Dave"])
}

fn receipt_once<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    let room = show(subject, &["one", "two"], &[]);
    let MarkRead::Send(sending) = subject.mark_read(Millis(0)) else {
        return Err("mark_read did not send a receipt for an unmarked room".to_owned());
    };
    if !matches!(subject.mark_read(Millis(0)), MarkRead::Nothing) {
        return Err("a second receipt was asked while one was on its way".to_owned());
    }
    subject.block_on(sending);
    if !matches!(subject.mark_read(Millis(0)), MarkRead::Nothing) {
        return Err("the same latest event was marked read twice".to_owned());
    }
    expect_eq("receipts", &subject.receipts_sent(&room), &1)
}

fn older_in_front<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    show(subject, &["three"], &["one", "two"]);
    let Some(loading) = subject.load_older() else {
        return Err("load_older had nothing to ask in an open room".to_owned());
    };
    expect_eq(
        "loading while asked",
        &subject.timeline().snapshot().loading_older,
        &true,
    )?;
    subject.block_on(loading);
    subject.pump();
    let vm = subject.timeline().snapshot();
    expect_eq("loading after", &vm.loading_older, &false)?;
    expect_eq("bodies", &bodies(&vm.rows), &vec!["one", "two", "three"])?;
    expect_eq("at_start", &vm.at_start, &true)?;
    if subject.load_older().is_some() {
        return Err("load_older asked again after the start was loaded".to_owned());
    }
    Ok(())
}

fn one_history_request_at_a_time<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    show(subject, &["three"], &["one", "two"]);
    let Some(first) = subject.load_older() else {
        return Err("load_older had nothing to ask in an open room".to_owned());
    };
    if subject.load_older().is_some() {
        return Err("a second history request started while one was running".to_owned());
    }
    subject.block_on(first);
    Ok(())
}

fn own_message_deleted<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    let room = subject.open_room_with_own_message("oops");
    subject.show_room(Some(&room));
    subject.pump();
    let session = subject.signed_in();
    let vm = subject.timeline().snapshot();
    let own = vm
        .rows
        .iter()
        .find(|row| &*row.body == "oops")
        .ok_or("the own message is not a row")?;
    let (Some(event), Some(cap)) = (own.event_id.as_ref(), own.redact.as_ref()) else {
        return Err("an own delivered message has no event id or no delete power".to_owned());
    };
    subject
        .block_on(subject.redact(&session, event, cap))
        .map_err(|error| format!("redact failed: {error}"))?;
    subject.pump();
    let vm = subject.timeline().snapshot();
    if vm.rows.iter().any(|row| &*row.body == "oops") {
        return Err("the deleted message still shows its text".to_owned());
    }
    if vm.rows.iter().any(|row| row.redact.is_some()) {
        return Err("a deleted message can be deleted again".to_owned());
    }
    Ok(())
}
