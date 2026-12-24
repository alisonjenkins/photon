//! The contract of [`TimelineApi`]: rows follow the open room, sending, older history,
//! receipts, typing, deleting and the "New messages" line.

use super::{Contract, Failures, expect_eq};
use crate::Millis;
use crate::session::{BoxFuture, Session, SignedIn};
use crate::timeline::{
    Attachment, EditFailed, FileToSend, MarkRead, NotSentReason, OutgoingMessage, SendFileFailed,
    SendStatus, ThreadFailed, TimelineApi, TimelineError, TimelineRow, Unsent,
};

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
    /// Like [`Self::open_room`], with the homeserver counting `unread` messages in the room
    /// and the core's room list already showing it.
    fn open_unread_room(&self, messages: &[&str], unread: u64) -> String;
    /// Deliver `body`, a message from someone else, into `room` at the client. The core sees
    /// it on its next [`TimelineApi::pump`].
    fn others_say(&self, room: &str, body: &str);
    /// Make the people in `names` typing in `room`.
    fn others_typing(&self, room: &str, names: &[&str]);
    /// How many read receipts the homeserver has taken for `room`.
    fn receipts_sent(&self, room: &str) -> u32;
    /// Make a room whose messages are `root`, from someone else, which starts a thread with
    /// `replies` in it, open it at the client, and return its Matrix id.
    fn open_room_with_thread(&self, root: &str, replies: &[&str]) -> String;
    /// Make the client refuse the next thread it is asked to open.
    fn refuse_next_thread(&self);
    /// Make the homeserver refuse the next message or file for its size, which leaves it unsent.
    fn refuse_next_send(&self);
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
        .check("ids_are_checked_before_they_are_trusted", ids_are_checked)
        .check("rows_follow_the_open_room", rows_follow_the_room)
        .check("showing_no_room_forgets_the_rows", forgets_the_rows)
        .check("rows_carry_a_formatted_time", rows_carry_a_time)
        .check("a_sent_message_shows_as_a_row", send_shows_a_row)
        .check("a_sent_file_shows_as_a_row", send_file_shows_a_row)
        .check("a_file_needs_an_open_room", send_file_needs_a_room)
        .check("a_failed_send_says_why", failed_send_says_why)
        .check("a_failed_send_can_be_retried", failed_send_retried)
        .check("a_failed_send_can_be_deleted", failed_send_deleted)
        .check("a_failed_file_can_be_retried", failed_file_retried)
        .check("typing_names_are_published", typing_is_published)
        .check("a_receipt_is_sent_once_per_latest_event", receipt_once)
        .check("older_history_is_paged_in_front", older_in_front)
        .check(
            "one_history_request_runs_at_a_time",
            one_history_request_at_a_time,
        )
        .check("an_own_message_can_be_deleted", own_message_deleted)
        .check("an_own_message_can_be_edited", own_message_edited)
        .check("only_own_messages_can_be_edited", others_not_editable)
        .check("an_edit_needs_an_open_room", edit_needs_a_room)
        .check("a_thread_shows_its_root_then_its_replies", thread_shown)
        .check("closing_the_thread_forgets_it", thread_closed)
        .check("showing_a_room_closes_the_thread", room_closes_thread)
        .check("a_thread_needs_an_open_room", thread_needs_a_room)
        .check("a_thread_the_client_refuses_says_so", thread_refused)
        .check("a_read_room_has_no_new_messages_line", no_line_when_read)
        .check(
            "an_unread_room_lines_its_first_message_from_someone_else",
            unread_room_lined,
        )
        .check(
            "the_line_stays_once_the_room_is_marked_read",
            line_kept_when_read,
        )
        .check(
            "messages_that_arrive_while_unfocused_are_new",
            arrivals_while_unfocused,
        )
        .check("losing_focus_keeps_a_line_already_showing", blur_keeps_line)
        .check(
            "another_room_starts_without_the_line",
            another_room_starts_again,
        )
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
        &subject.block_on(subject.send(&session, OutgoingMessage::text("hello"))),
        &Err(TimelineError::NoRoomOpen),
    )
}

fn ids_are_checked<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    let events: Vec<_> = ["$abc", "", "$", "abc", "!room:example.org"]
        .into_iter()
        .map(|text| {
            subject
                .parse_event_id(text)
                .map(|id| id.as_str().to_owned())
        })
        .collect();
    expect_eq(
        "event ids",
        &events,
        &vec![Some("$abc".to_owned()), None, None, None, None],
    )?;
    let users: Vec<_> = ["@bob:example.org", "bob", "@bob", "@:example.org", "@bob:"]
        .into_iter()
        .map(|text| subject.parse_user_id(text).map(|id| id.as_str().to_owned()))
        .collect();
    expect_eq(
        "user ids",
        &users,
        &vec![Some("@bob:example.org".to_owned()), None, None, None, None],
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
        .block_on(subject.send(&session, OutgoingMessage::text("hello there")))
        .map_err(|error| format!("send failed: {error}"))?;
    subject.pump();
    let vm = subject.timeline().snapshot();
    expect_eq("bodies", &bodies(&vm.rows), &vec!["one", "hello there"])
}

fn notes() -> FileToSend {
    FileToSend {
        filename: "notes.txt".to_owned(),
        bytes: b"hello".to_vec(),
        caption: None,
        thread_root: None,
        in_reply_to: None,
    }
}

fn send_file_shows_a_row<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    show(subject, &["one"], &[]);
    let session = subject.signed_in();
    subject
        .block_on(subject.send_file(&session, notes()))
        .map_err(|error| format!("send_file failed: {error}"))?;
    subject.pump();
    let vm = subject.timeline().snapshot();
    let names: Vec<&str> = vm
        .rows
        .iter()
        .filter_map(|row| match &row.attachment {
            Some(Attachment::File { name, .. }) => Some(&**name),
            _ => None,
        })
        .collect();
    expect_eq("files", &names, &vec!["notes.txt"])
}

fn send_file_needs_a_room<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    let session = subject.signed_in();
    expect_eq(
        "send_file",
        &subject.block_on(subject.send_file(&session, notes())),
        &Err(SendFileFailed::NoRoomOpen),
    )
}

fn unsent_rows(rows: &[TimelineRow]) -> Vec<Unsent> {
    rows.iter()
        .filter_map(|row| match &row.status {
            Some(SendStatus::NotSent(unsent)) => Some(unsent.clone()),
            _ => None,
        })
        .collect()
}

/// The one message the open room shows unsent.
fn the_unsent<C: TimelineSubject>(subject: &C) -> Result<Unsent, String> {
    subject.pump();
    match unsent_rows(&subject.timeline().snapshot().rows).as_slice() {
        [one] => Ok(one.clone()),
        other => Err(format!("expected one unsent row, got {other:?}")),
    }
}

/// Say "too long", which the homeserver refuses, in a room that says "one".
fn send_refused<C: TimelineSubject>(subject: &C) -> Result<(Session<SignedIn>, Unsent), String> {
    show(subject, &["one"], &[]);
    let session = subject.signed_in();
    subject.refuse_next_send();
    subject
        .block_on(subject.send(&session, OutgoingMessage::text("too long")))
        .map_err(|error| format!("the message was not queued: {error}"))?;
    let unsent = the_unsent(subject)?;
    Ok((session, unsent))
}

fn failed_send_says_why<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    let (_, unsent) = send_refused(subject)?;
    expect_eq("reason", &unsent.reason, &NotSentReason::TooLarge)
}

fn failed_send_retried<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    let (session, unsent) = send_refused(subject)?;
    subject
        .block_on(subject.retry_send(&session, &unsent.message))
        .map_err(|error| format!("retry_send failed: {error}"))?;
    subject.pump();
    let vm = subject.timeline().snapshot();
    expect_eq("unsent", &unsent_rows(&vm.rows), &Vec::new())?;
    expect_eq("bodies", &bodies(&vm.rows), &vec!["one", "too long"])?;
    expect_eq(
        "a second retry",
        &subject
            .block_on(subject.retry_send(&session, &unsent.message))
            .is_err(),
        &true,
    )
}

fn failed_send_deleted<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    let (session, unsent) = send_refused(subject)?;
    subject
        .block_on(subject.delete_unsent(&session, &unsent.message))
        .map_err(|error| format!("delete_unsent failed: {error}"))?;
    subject.pump();
    let vm = subject.timeline().snapshot();
    expect_eq("bodies", &bodies(&vm.rows), &vec!["one"])
}

fn failed_file_retried<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    show(subject, &["one"], &[]);
    let session = subject.signed_in();
    subject.refuse_next_send();
    // Whether the file's own future fails is the client's to say; the row is what counts.
    let _ = subject.block_on(subject.send_file(&session, notes()));
    let unsent = the_unsent(subject)?;
    subject
        .block_on(subject.retry_send(&session, &unsent.message))
        .map_err(|error| format!("retry_send failed: {error}"))?;
    subject.pump();
    let vm = subject.timeline().snapshot();
    expect_eq("unsent", &unsent_rows(&vm.rows), &Vec::new())?;
    expect_eq("row count", &vm.rows.len(), &2)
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
        .block_on(subject.redact(&session, event, cap, ""))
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

fn own_message_edited<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    let room = subject.open_room_with_own_message("lunch at 12?");
    subject.show_room(Some(&room));
    subject.pump();
    let session = subject.signed_in();
    let vm = subject.timeline().snapshot();
    let own = vm.rows.first().ok_or("the own message is not a row")?;
    let (Some(event), Some(cap)) = (own.event_id.as_ref(), own.edit.as_ref()) else {
        return Err("an own delivered message has no event id or no edit power".to_owned());
    };
    if own.edited {
        return Err("a message nobody changed is marked edited".to_owned());
    }
    subject
        .block_on(subject.edit(&session, event, "lunch at 1?".to_owned(), cap))
        .map_err(|error| format!("edit failed: {error}"))?;
    subject.pump();
    let vm = subject.timeline().snapshot();
    let row = vm
        .rows
        .first()
        .ok_or("the edited message left the timeline")?;
    expect_eq("body", &&*row.body, &"lunch at 1?")?;
    expect_eq("edited", &row.edited, &true)
}

fn others_not_editable<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    show(subject, &["one"], &[]);
    let vm = subject.timeline().snapshot();
    if vm.rows.iter().any(|row| row.edit.is_some()) {
        return Err("someone else's message can be edited".to_owned());
    }
    Ok(())
}

fn edit_needs_a_room<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    let room = subject.open_room_with_own_message("oops");
    subject.show_room(Some(&room));
    subject.pump();
    let vm = subject.timeline().snapshot();
    let own = vm.rows.first().ok_or("the own message is not a row")?;
    let (Some(event), Some(cap)) = (own.event_id.clone(), own.edit) else {
        return Err("an own delivered message has no event id or no edit power".to_owned());
    };
    subject.show_room(None);
    let session = subject.signed_in();
    expect_eq(
        "edit",
        &subject.block_on(subject.edit(&session, &event, "fixed".to_owned(), &cap)),
        &Err(EditFailed::NoRoomOpen),
    )
}

/// Show a room with a thread, open the thread at the client and take its first rows.
fn open_a_thread<C: TimelineSubject>(subject: &C) -> Result<String, String> {
    let room = subject.open_room_with_thread("plans?", &["friday", "saturday"]);
    subject.show_room(Some(&room));
    subject.pump();
    let vm = subject.timeline().snapshot();
    let thread_root = vm
        .rows
        .iter()
        .find_map(|row| row.thread.as_ref())
        .ok_or("the root does not link to its thread")?
        .root
        .clone();
    let session = subject.signed_in();
    subject
        .block_on(subject.open_thread(&session, &thread_root))
        .map_err(|error| format!("open_thread failed: {error}"))?;
    let opened = subject.thread().snapshot();
    expect_eq("root", &opened.root, &Some(thread_root))?;
    expect_eq(
        "room",
        &opened.room.as_ref().map(|id| id.as_str().to_owned()),
        &Some(room.clone()),
    )?;
    subject.pump();
    Ok(room)
}

fn thread_shown<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    open_a_thread(subject)?;
    let vm = subject.thread().snapshot();
    expect_eq(
        "bodies",
        &bodies(&vm.rows),
        &vec!["plans?", "friday", "saturday"],
    )?;
    expect_eq("loading", &vm.loading, &false)?;
    expect_eq("failure", &vm.failure, &None)?;
    if vm.rows.iter().any(|row| row.thread.is_some()) {
        return Err("a row inside the thread links to a thread".to_owned());
    }
    Ok(())
}

fn expect_no_thread<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    let vm = subject.thread().snapshot();
    expect_eq("root", &vm.root, &None)?;
    expect_eq("room", &vm.room, &None)?;
    expect_eq("row count", &vm.rows.len(), &0)
}

fn thread_closed<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    open_a_thread(subject)?;
    subject.close_thread();
    expect_no_thread(subject)?;
    subject.pump();
    expect_no_thread(subject)
}

fn room_closes_thread<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    open_a_thread(subject)?;
    let other = subject.open_room(&["elsewhere"], &[]);
    subject.show_room(Some(&other));
    subject.pump();
    expect_no_thread(subject)
}

fn thread_needs_a_room<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    let session = subject.signed_in();
    let root = subject
        .parse_event_id("$root:example.org")
        .ok_or("a plain event id does not parse")?;
    expect_eq(
        "open_thread",
        &subject.block_on(subject.open_thread(&session, &root)),
        &Err(ThreadFailed::NoRoomOpen),
    )?;
    expect_no_thread(subject)
}

fn thread_refused<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    let room = subject.open_room_with_thread("plans?", &["friday"]);
    subject.show_room(Some(&room));
    subject.pump();
    let thread_root = subject
        .timeline()
        .snapshot()
        .rows
        .iter()
        .find_map(|row| row.thread.as_ref().map(|link| link.root.clone()))
        .ok_or("the root does not link to its thread")?;
    subject.refuse_next_thread();
    let session = subject.signed_in();
    let opening = subject.open_thread(&session, &thread_root);
    expect_eq(
        "loading while opening",
        &subject.thread().snapshot().loading,
        &true,
    )?;
    expect_eq(
        "open_thread",
        &subject.block_on(opening),
        &Err(ThreadFailed::Failed),
    )?;
    let vm = subject.thread().snapshot();
    expect_eq("failure", &vm.failure, &Some(ThreadFailed::Failed))?;
    expect_eq("loading", &vm.loading, &false)
}

/// The body of the row the "New messages" line goes above, and how many are new.
fn line<C: TimelineSubject>(subject: &C) -> (Option<String>, usize) {
    let vm = subject.timeline().snapshot();
    let body = vm.new_messages_line.as_ref().map(|line| {
        vm.rows
            .iter()
            .find(|row| row.event_id.as_ref() == Some(line))
            .map_or_else(|| format!("<no row {line}>"), |row| row.body.to_string())
    });
    (body, vm.new_messages)
}

fn no_line_when_read<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    show(subject, &["one", "two"], &[]);
    expect_eq("line", &line(subject), &(None, 0))
}

fn show_unread<C: TimelineSubject>(subject: &C, messages: &[&str], unread: u64) -> String {
    let room = subject.open_unread_room(messages, unread);
    subject.show_room(Some(&room));
    subject.pump();
    room
}

fn unread_room_lined<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    show_unread(subject, &["one", "two"], 2);
    expect_eq("line", &line(subject), &(Some("one".to_owned()), 2))
}

fn line_kept_when_read<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    show_unread(subject, &["one", "two"], 2);
    let MarkRead::Send(sending) = subject.mark_read(Millis(0)) else {
        return Err("mark_read did not send a receipt for an unread room".to_owned());
    };
    subject.block_on(sending);
    subject.pump();
    expect_eq("line", &line(subject), &(Some("one".to_owned()), 2))
}

fn arrivals_while_unfocused<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    let room = show(subject, &["one"], &[]);
    subject.focus_changed(false);
    expect_eq("line on blur", &line(subject), &(None, 0))?;
    subject.others_say(&room, "two");
    subject.pump();
    expect_eq("line after", &line(subject), &(Some("two".to_owned()), 1))?;
    subject.focus_changed(true);
    expect_eq(
        "line on focus",
        &line(subject),
        &(Some("two".to_owned()), 1),
    )
}

fn blur_keeps_line<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    show_unread(subject, &["one", "two"], 2);
    subject.focus_changed(false);
    subject.focus_changed(true);
    expect_eq("line", &line(subject), &(Some("one".to_owned()), 2))
}

fn another_room_starts_again<C: TimelineSubject>(subject: &C) -> Result<(), String> {
    show_unread(subject, &["one", "two"], 2);
    show(subject, &["three"], &[]);
    expect_eq("line", &line(subject), &(None, 0))
}
