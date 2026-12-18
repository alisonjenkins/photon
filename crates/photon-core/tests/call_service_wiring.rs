//! The call service's own bookkeeping: whether it is wired, whether a join may start, what
//! happens when a call task ends, and whether a control with no call running is logged.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::{Call, ROOM};

use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use elementium_platform::BoxFuture;
use futures_channel::mpsc::UnboundedReceiver;
use photon_core::CallShared;
use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::CallBuilder;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::state::CallState;
use photon_core::call::status::{CallDetail, CallStatus};
use tracing_subscriber::fmt::MakeWriter;

/// A call that reports itself connected and then ends at once.
struct ConnectsThenEnds;

impl CallBuilder for ConnectsThenEnds {
    fn run(
        &self,
        room_id: String,
        _requests: UnboundedReceiver<CallControlRequest>,
        status: Arc<CallShared>,
    ) -> BoxFuture<'static, ()> {
        Box::pin(async move {
            status.publish_detail(CallDetail {
                call: CallStatus {
                    room_id: Some(room_id),
                    state: CallState::Connected,
                    participants: 0,
                },
                ..CallDetail::default()
            });
        })
    }
}

#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

impl Sink {
    fn text(&self) -> String {
        let bytes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

impl io::Write for Sink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl MakeWriter<'_> for Sink {
    type Writer = Self;

    fn make_writer(&self) -> Self {
        self.clone()
    }
}

fn current_thread_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .expect("a runtime")
}

fn settle_until(runtime: &tokio::runtime::Runtime, done: impl Fn() -> bool) -> bool {
    runtime.block_on(async {
        for _ in 0..2000 {
            if done() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        false
    })
}

#[test]
fn a_service_is_wired_only_once_it_is_given_what_runs_a_call() {
    let shared = CallShared::new();
    assert!(!shared.is_wired());
    let runtime = current_thread_runtime();
    let handle = runtime.handle().clone();
    shared.wire(
        Arc::new(FakeCallHarness::with_default_peer()),
        Arc::new(move |task| {
            handle.spawn(task);
        }),
    );
    assert!(shared.is_wired());
}

#[test]
fn a_join_may_start_only_while_no_call_task_runs() {
    let harness = FakeCallHarness::with_default_peer();
    let call = Call::connected(&harness);
    assert!(
        !call.shared.can_start(),
        "a connected call is still running"
    );
    call.send(CallControlRequest::Leave);
    assert!(call.run_until(|d| d.call.state == CallState::Idle));
    assert!(
        call.shared.can_start(),
        "no task runs once the call has left"
    );
}

#[test]
fn a_call_task_that_ends_while_connected_returns_the_service_to_idle() {
    let runtime = current_thread_runtime();
    let handle = runtime.handle().clone();
    let shared = Arc::new(CallShared::new());
    shared.wire(
        Arc::new(ConnectsThenEnds),
        Arc::new(move |task| {
            handle.spawn(task);
        }),
    );
    shared.start(ROOM).expect("the call starts");
    let ended = settle_until(&runtime, || {
        shared.detail().1.call.state == CallState::Idle && shared.can_start()
    });
    assert!(
        ended,
        "a task that ended left the call {:?}",
        shared.detail().1.call
    );
}

#[test]
fn a_control_with_no_call_running_is_logged_as_dropped() {
    let sink = Sink::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(sink.clone())
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .finish();
    let shared = CallShared::new();
    tracing::subscriber::with_default(subscriber, || {
        shared.send(CallControlRequest::SetMuted(true));
    });
    assert!(
        sink.text().contains("call control dropped"),
        "no line for the dropped control: {:?}",
        sink.text()
    );
}
