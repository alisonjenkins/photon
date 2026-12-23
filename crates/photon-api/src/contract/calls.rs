//! The contract of [`CallApi`]: joining, a failed join that hands the idle call back, one
//! call at a time, the controls, and leaving.

use super::{Contract, Failures, expect_eq};
use crate::{Millis, RoomId};
use crate::calls::{CallApi, CallFailure, CallStatus};
use crate::ringing::CallKind;
use crate::session::{BoxFuture, Session, SignedIn};

/// A core to test, plus what a suite needs that the contract cannot say.
pub trait CallSubject: CallApi + Sized {
    /// A signed-in session on this core.
    fn signed_in(&self) -> Session<SignedIn>;
    /// Run `future` to completion. The subject's futures need no timers or I/O.
    fn block_on<T>(&self, future: BoxFuture<T>) -> T;
    /// A room to call in; the same `n` gives the same room, different `n` different rooms.
    fn room(&self, n: u8) -> RoomId;
    /// Make the next join fail with `failure`.
    fn fail_next_join(&self, failure: CallFailure);
    /// Wait until the call has applied every control sent so far. A core whose call runs as
    /// a task of its own applies a control after the setter returns; one that applies it in
    /// the setter keeps this default.
    fn settle(&self) {}
}

/// Run the checks every `CallApi` must pass, each on its own `make()`.
///
/// # Errors
///
/// [`Failures`] listing each check that failed.
pub fn calls_contract<C: CallSubject>(make: impl Fn() -> C) -> Result<(), Failures> {
    suite().run(make)
}

fn suite<C: CallSubject>() -> Contract<C> {
    Contract::new("calls")
        .check("a_new_core_has_no_call", starts_idle)
        .check("join_connects_and_names_the_room", join_connects)
        .check(
            "a_failed_join_hands_the_idle_call_back",
            failed_join_hands_back,
        )
        .check("a_second_join_is_busy", second_join_is_busy)
        .check("the_controls_show_in_the_view_model", controls_show)
        .check("leave_goes_idle_and_allows_a_new_join", leave_goes_idle)
        .check(
            "watch_controls_calm_once_the_mouse_rests",
            watch_calms_after_rest,
        )
        .check("input_brings_the_watch_controls_back", watch_input_wakes)
        .check("out_of_a_watch_party_nothing_calms", watch_off_never_calm)
}

/// When the watch party in these checks starts.
const START: Millis = Millis(1_000);

/// `ms` after [`START`].
const fn after(ms: u64) -> Millis {
    Millis(START.0.saturating_add(ms))
}

/// The rest a watch party waits for, as the core answers when it starts.
fn calm_after<C: CallSubject>(subject: &C) -> Result<Millis, String> {
    subject
        .watch_activity(true, false, START)
        .ok_or_else(|| "a watch party that just started gave no time to hide".to_owned())
}

fn watch_calms_after_rest<C: CallSubject>(subject: &C) -> Result<(), String> {
    let wait = calm_after(subject)?;
    expect_eq("calm at the start", &subject.watch().snapshot().calm, &false)?;
    let almost = after(wait.0.saturating_sub(1));
    expect_eq(
        "time left just before",
        &subject.watch_activity(true, false, almost),
        &Some(Millis(1)),
    )?;
    expect_eq("calm just before", &subject.watch().snapshot().calm, &false)?;
    expect_eq(
        "time left once due",
        &subject.watch_activity(true, false, after(wait.0)),
        &None,
    )?;
    expect_eq("calm once due", &subject.watch().snapshot().calm, &true)
}

fn watch_input_wakes<C: CallSubject>(subject: &C) -> Result<(), String> {
    let wait = calm_after(subject)?;
    let due = after(wait.0);
    subject.watch_activity(true, false, due);
    expect_eq("calm", &subject.watch().snapshot().calm, &true)?;
    expect_eq(
        "time left after input",
        &subject.watch_activity(true, true, due),
        &Some(wait),
    )?;
    expect_eq("calm after input", &subject.watch().snapshot().calm, &false)
}

fn watch_off_never_calm<C: CallSubject>(subject: &C) -> Result<(), String> {
    expect_eq(
        "time left",
        &subject.watch_activity(false, false, Millis(1_000_000)),
        &None,
    )?;
    expect_eq("calm", &subject.watch().snapshot().calm, &false)?;
    let wait = calm_after(subject)?;
    subject.watch_activity(true, false, after(wait.0));
    subject.watch_activity(false, false, after(wait.0.saturating_add(1)));
    expect_eq(
        "calm after the party ended",
        &subject.watch().snapshot().calm,
        &false,
    )
}

fn starts_idle<C: CallSubject>(subject: &C) -> Result<(), String> {
    let vm = subject.call().snapshot();
    expect_eq("status", &vm.status, &CallStatus::Idle)?;
    expect_eq("room", &vm.room, &None)
}

fn join_connects<C: CallSubject>(subject: &C) -> Result<(), String> {
    let session = subject.signed_in();
    let joined = subject
        .block_on(subject.join(&session, subject.idle_call(), subject.room(0), CallKind::Video))
        .map_err(|failed| format!("the join failed: {}", failed.failure))?;
    expect_eq("joined room", joined.room(), &subject.room(0))?;
    let vm = subject.call().snapshot();
    expect_eq("status", &vm.status, &CallStatus::Connected)?;
    expect_eq("room", &vm.room, &Some(subject.room(0)))
}

fn failed_join_hands_back<C: CallSubject>(subject: &C) -> Result<(), String> {
    let session = subject.signed_in();
    subject.fail_next_join(CallFailure::TokenRefused);
    let Err(failed) =
        subject.block_on(subject.join(&session, subject.idle_call(), subject.room(0), CallKind::Video))
    else {
        return Err("a join the back-end refused connected".to_owned());
    };
    expect_eq("failure", &failed.failure, &CallFailure::TokenRefused)?;
    expect_eq(
        "status",
        &subject.call().snapshot().status,
        &CallStatus::Failed(CallFailure::TokenRefused),
    )?;
    subject
        .block_on(subject.join(&session, failed.call, subject.room(0), CallKind::Video))
        .map(|_| ())
        .map_err(|again| {
            format!(
                "the idle call handed back could not join: {}",
                again.failure
            )
        })
}

fn second_join_is_busy<C: CallSubject>(subject: &C) -> Result<(), String> {
    let session = subject.signed_in();
    let _joined = subject
        .block_on(subject.join(&session, subject.idle_call(), subject.room(0), CallKind::Video))
        .map_err(|failed| format!("the join failed: {}", failed.failure))?;
    let Err(failed) =
        subject.block_on(subject.join(&session, subject.idle_call(), subject.room(1), CallKind::Video))
    else {
        return Err("a second call joined while the first ran".to_owned());
    };
    expect_eq("failure", &failed.failure, &CallFailure::Busy)?;
    expect_eq(
        "status",
        &subject.call().snapshot().status,
        &CallStatus::Connected,
    )?;
    expect_eq(
        "room",
        &subject.call().snapshot().room,
        &Some(subject.room(0)),
    )
}

fn controls_show<C: CallSubject>(subject: &C) -> Result<(), String> {
    let session = subject.signed_in();
    let joined = subject
        .block_on(subject.join(&session, subject.idle_call(), subject.room(0), CallKind::Video))
        .map_err(|failed| format!("the join failed: {}", failed.failure))?;
    subject.set_microphone_muted(&joined, true);
    subject.set_camera_on(&joined, true);
    subject.settle();
    let mute = subject.call().snapshot().mute;
    expect_eq("microphone muted", &mute.microphone_muted, &true)?;
    expect_eq("camera on", &mute.camera_on, &true)?;
    subject.set_microphone_muted(&joined, false);
    subject.settle();
    expect_eq(
        "microphone muted",
        &subject.call().snapshot().mute.microphone_muted,
        &false,
    )
}

fn leave_goes_idle<C: CallSubject>(subject: &C) -> Result<(), String> {
    let session = subject.signed_in();
    let joined = subject
        .block_on(subject.join(&session, subject.idle_call(), subject.room(0), CallKind::Video))
        .map_err(|failed| format!("the join failed: {}", failed.failure))?;
    let idle = subject.block_on(subject.leave(joined));
    expect_eq(
        "status",
        &subject.call().snapshot().status,
        &CallStatus::Idle,
    )?;
    subject
        .block_on(subject.join(&session, idle, subject.room(0), CallKind::Video))
        .map(|_| ())
        .map_err(|failed| format!("a join after leaving failed: {}", failed.failure))
}
