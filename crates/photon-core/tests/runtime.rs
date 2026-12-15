//! The core executor (spec 016 R9): work spawned on it publishes state and asks the UI for a
//! frame; nothing receives a `&mut World`.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::expect_used)]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use photon_api::Observable;
use photon_core::request_ui_wake;
use photon_core::runtime::Executor;

#[test]
fn spawned_work_publishes_state_and_requests_a_ui_wake() {
    let wakes = Arc::new(AtomicU64::new(0));
    let hook = Arc::clone(&wakes);
    elementium_platform::ui_wake::install(move || {
        hook.fetch_add(1, Ordering::SeqCst);
    });

    let state = Arc::new(Observable::new(0_u8, request_ui_wake));
    let executor = Executor::new().expect("the executor starts");
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let published = Arc::clone(&state);
    executor.spawn(async move {
        published.publish(7);
        let _ = done_tx.send(());
    });
    done_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the spawned work never ran");

    elementium_platform::ui_wake::uninstall();
    assert_eq!(*state.snapshot(), 7, "the state was not published");
    assert_eq!(state.version(), 1);
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "publishing from the executor did not request a UI wake"
    );
}

#[test]
fn dropping_the_executor_does_not_wait_for_a_blocked_task() {
    let executor = Executor::new().expect("the executor starts");
    let (started_tx, started_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    executor.spawn(async move {
        let _ = started_tx.send(());
        let _ = release_rx.recv();
    });
    started_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the task never started");

    let (dropped_tx, dropped_rx) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        drop(executor);
        let _ = dropped_tx.send(());
    });
    let finished = dropped_rx.recv_timeout(Duration::from_secs(2)).is_ok();
    let _ = release_tx.send(());
    assert!(
        finished,
        "dropping the executor waited for a task that was still blocked"
    );
}

#[test]
fn a_spawner_runs_work_on_its_executor_after_the_borrow_ends() {
    let executor = Executor::new().expect("the executor starts");
    let spawner = executor.spawner();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        spawner.spawn(async move {
            let _ = done_tx.send(());
        });
    })
    .join()
    .expect("the spawning thread ran");
    done_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the spawned work never ran");
}

#[test]
fn a_spawner_outliving_its_executor_drops_new_work() {
    let executor = Executor::new().expect("the executor starts");
    let spawner = executor.spawner();
    drop(executor);
    let (done_tx, done_rx) = mpsc::channel::<()>();
    spawner.spawn(async move {
        let _ = done_tx.send(());
    });
    assert!(
        done_rx.recv_timeout(Duration::from_millis(200)).is_err(),
        "work spawned after the executor stopped ran"
    );
}
