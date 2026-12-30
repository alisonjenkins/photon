//! The core executor (spec 016 R9): work spawned on it publishes state and asks the UI for a
//! frame; nothing receives a `&mut World`.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::expect_used)]

use std::future::Future;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use photon_api::Observable;
use photon_core::request_ui_wake;
use photon_core::runtime::{Executor, LineHandler};

#[test]
fn spawned_work_publishes_state_and_requests_a_ui_wake() {
    let wakes = Arc::new(AtomicU64::new(0));
    let hook = Arc::clone(&wakes);
    photon_platform::ui_wake::install(move || {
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

    photon_platform::ui_wake::uninstall();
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

/// The request-line limit, written out so a change to `MAX_LINE_BYTES` moves nothing here.
const LINE_LIMIT: usize = 65_536;
/// Most reply bytes a test reads, so a server that never closes cannot hang or exhaust memory.
const REPLY_CAP: u64 = 1_048_576;

fn echo_handler() -> LineHandler {
    Arc::new(
        |line: String| -> Pin<Box<dyn Future<Output = String> + Send>> {
            Box::pin(async move { line })
        },
    )
}

fn serve_echo(executor: &Executor) -> SocketAddr {
    executor
        .serve_lines(
            "127.0.0.1:0".parse().expect("a loopback address"),
            echo_handler(),
        )
        .expect("the line server binds a loopback port")
}

/// Sends `request`, closes the write side, and returns the bytes the server wrote back.
fn exchange(addr: SocketAddr, request: &[u8]) -> Vec<u8> {
    let mut stream = TcpStream::connect(addr).expect("the line server accepts");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("the read timeout is set");
    // A failed write means the server dropped the connection on a refused line; the caller
    // judges the reply that came before that.
    let _ = stream.write_all(request);
    let _ = stream.shutdown(Shutdown::Write);
    let mut reply = Vec::new();
    // A reset ends the read early and keeps the bytes already read.
    let _ = (&mut stream).take(REPLY_CAP).read_to_end(&mut reply);
    reply
}

#[test]
fn each_request_line_gets_one_reply_line_and_the_connection_ends_at_end_of_stream() {
    let executor = Executor::new().expect("the executor starts");
    let addr = serve_echo(&executor);
    let reply = exchange(addr, b"ping\npong\n");
    assert_eq!(
        reply,
        b"ping\npong\n".to_vec(),
        "the request lines were not answered one reply line each"
    );
}

#[test]
fn a_connection_that_sends_nothing_gets_no_reply() {
    let executor = Executor::new().expect("the executor starts");
    let addr = serve_echo(&executor);
    let reply = exchange(addr, b"");
    assert!(
        reply.is_empty(),
        "a connection that sent nothing was answered with {} bytes",
        reply.len()
    );
}

#[test]
fn an_unterminated_request_line_is_answered_at_end_of_stream() {
    let executor = Executor::new().expect("the executor starts");
    let addr = serve_echo(&executor);
    let reply = exchange(addr, b"tail");
    assert_eq!(
        reply,
        b"tail\n".to_vec(),
        "a request line ended by end of stream was not answered"
    );
}

#[test]
fn a_full_line_whose_newline_is_the_last_byte_within_the_limit_is_answered() {
    let executor = Executor::new().expect("the executor starts");
    let addr = serve_echo(&executor);
    let mut request = vec![b'a'; LINE_LIMIT];
    request.push(b'\n');
    let reply = exchange(addr, &request);
    assert!(
        reply == request,
        "a request line of {} bytes with its newline was not echoed back whole (got {} bytes)",
        request.len(),
        reply.len()
    );
}

#[test]
fn a_line_of_exactly_the_limit_without_a_newline_is_answered() {
    let executor = Executor::new().expect("the executor starts");
    let addr = serve_echo(&executor);
    let content = vec![b'a'; LINE_LIMIT];
    let mut expected = content.clone();
    expected.push(b'\n');
    let reply = exchange(addr, &content);
    assert!(
        reply == expected,
        "a request line of exactly the limit was not answered (got {} bytes)",
        reply.len()
    );
}

#[test]
fn a_line_one_byte_over_the_limit_without_a_newline_is_dropped() {
    let executor = Executor::new().expect("the executor starts");
    let addr = serve_echo(&executor);
    let request = vec![b'a'; LINE_LIMIT.saturating_add(1)];
    let reply = exchange(addr, &request);
    assert!(
        reply.is_empty(),
        "a request line one byte over the limit was answered with {} bytes",
        reply.len()
    );
}

#[test]
fn open_in_browser_refuses_what_is_not_a_web_page() {
    for address in [
        "file:///C:/Windows/System32/calc.exe",
        "calc.exe",
        "ms-settings:",
        "",
    ] {
        let error = photon_core::runtime::open_in_browser(address).expect_err(address);
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput, "{address}");
    }
}

/// Set on the re-run that does the opening; see the test below.
#[cfg(not(windows))]
const OPEN_CHILD_ENV: &str = "PHOTON_RUNTIME_OPEN_CHILD";

// Windows opens a page itself, without a program found through PATH.
#[cfg(not(windows))]
#[test]
fn open_in_browser_reports_failure_when_no_opener_can_run() {
    if std::env::var_os(OPEN_CHILD_ENV).is_some() {
        let result = photon_core::runtime::open_in_browser("https://example.invalid/");
        assert!(
            result.is_err(),
            "open_in_browser reported success with no opener on PATH: {result:?}"
        );
        return;
    }
    // The opener is found through PATH. This process cannot change its own PATH (set_var is
    // unsafe, and unsafe code is denied), so the test re-runs itself with an empty PATH.
    let empty_path = tempfile::tempdir().expect("a temp dir");
    let output = std::process::Command::new(std::env::current_exe().expect("the test binary path"))
        .args([
            "--exact",
            "open_in_browser_reports_failure_when_no_opener_can_run",
            "--test-threads=1",
        ])
        .env(OPEN_CHILD_ENV, "1")
        .env("PATH", empty_path.path())
        .output()
        .expect("the test binary re-runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "the re-run with an empty PATH failed ({}):\n{stdout}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}
