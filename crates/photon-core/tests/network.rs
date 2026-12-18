//! The network-settle rule over a run of frames: a burst of changes settles once.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing
)]

use std::time::Duration;

use photon_core::network::{NetworkSettle, SETTLE, Settle};

#[cfg(feature = "fake")]
mod support;

/// One frame of the app's clock.
const TICK: Duration = Duration::from_millis(250);

#[test]
fn a_burst_of_changes_settles_once_after_the_last_one() {
    let mut settle = NetworkSettle::default();
    let mut now = Duration::ZERO;
    let mut last_change = now;

    for _ in 0..3 {
        settle.changed(now);
        last_change = now;
        assert_ne!(settle.poll(now), Settle::Settled, "not while it is moving");
        now += TICK;
    }

    let mut settled_at = Vec::new();
    for _ in 0..(SETTLE.as_millis() / TICK.as_millis()) * 4 + 8 {
        if settle.poll(now) == Settle::Settled {
            settled_at.push(now);
        }
        now += TICK;
    }

    assert_eq!(settled_at.len(), 1, "one reconnect for the whole burst");
    assert!(
        settled_at[0] >= last_change + SETTLE,
        "waited the settle time after the last change"
    );
    assert_eq!(settle.poll(now), Settle::Idle);
}

/// What the core does once the network has settled, over its fakes.
#[cfg(feature = "fake")]
mod reaction {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use photon_core::Core;
    use photon_core::FakePort;
    use photon_core::call::owner::fake::FakeCallHarness;

    use super::support::{block_on, fake_client, signed_in_core};

    const ROOM: &str = "!call:example.test";
    const DEADLINE: Duration = Duration::from_secs(8);

    /// A runtime running the call task, and a call on `harness` connected through `core`.
    fn connected_call(core: &Core<FakePort>, harness: &FakeCallHarness) -> tokio::runtime::Runtime {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime for the call task");
        let handle = runtime.handle().clone();
        core.calls().wire(
            Arc::new(harness.clone()),
            Arc::new(move |task| {
                handle.spawn(task);
            }),
        );
        core.calls().start(ROOM).expect("the call starts");
        assert!(wait_for(|| harness.connects() == 1), "the call connects");
        runtime
    }

    fn wait_for(done: impl Fn() -> bool) -> bool {
        let deadline = Instant::now() + DEADLINE;
        while Instant::now() < deadline {
            if done() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        false
    }

    #[test]
    fn signed_in_a_settled_network_restarts_sync() {
        let client = fake_client();
        let (core, _session) = signed_in_core(&client);
        assert_eq!(client.sync_restarts(), 0);

        block_on(core.network_settled());

        assert_eq!(client.sync_restarts(), 1);
    }

    #[test]
    fn signed_out_there_is_no_sync_to_restart() {
        let client = fake_client();
        let (core, _entry) = Core::new(FakePort::new(client.clone()));

        block_on(core.network_settled());

        assert_eq!(client.sync_restarts(), 0);
    }

    #[test]
    fn a_settled_network_reconnects_the_call_even_when_signed_out() {
        let (core, _entry) = Core::new(FakePort::new(fake_client()));
        let harness = FakeCallHarness::new(Vec::new());
        let _runtime = connected_call(&core, &harness);

        block_on(core.network_settled());

        assert!(
            wait_for(|| harness.connects() == 2),
            "the call should be on a second media session"
        );
        block_on(core.calls().leave());
    }
}

/// The settle log line, read back from the thread that logged it.
#[cfg(feature = "fake")]
mod settled_log {
    use std::cell::RefCell;
    use std::io;
    use std::sync::Once;

    use photon_core::Core;
    use photon_core::FakePort;

    use super::support::{block_on, fake_client};

    thread_local! {
        static LOGS: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }

    /// Appends into the calling thread's buffer, so parallel tests never see each other's logs.
    struct ThreadBuf;

    impl io::Write for ThreadBuf {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            LOGS.with(|logs| logs.borrow_mut().extend_from_slice(buf));
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn capture_logs() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let subscriber = tracing_subscriber::fmt()
                .with_max_level(tracing::Level::TRACE)
                .with_ansi(false)
                .with_writer(|| ThreadBuf)
                .finish();
            let _ = tracing::subscriber::set_global_default(subscriber);
        });
    }

    fn take_logs() -> String {
        LOGS.with(|logs| {
            String::from_utf8_lossy(&std::mem::take(&mut *logs.borrow_mut())).into_owned()
        })
    }

    #[test]
    fn a_settled_network_is_logged_with_whether_anyone_is_signed_in() {
        capture_logs();
        let (core, _entry) = Core::new(FakePort::new(fake_client()));

        block_on(core.network_settled());

        let logs = take_logs();
        assert!(
            logs.contains("the network settled after a change; reconnecting"),
            "the settle is logged: {logs}"
        );
        assert!(
            logs.contains("signed_in=false"),
            "whether anyone is signed in is logged: {logs}"
        );
    }
}
