//! Constitution II: work spawned on the core executor runs inside a `core.runtime.task` span.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::expect_used)]

use std::sync::mpsc;
use std::time::Duration;

use elementium_observability_test::LogCapture;
use photon_core::runtime::Executor;

#[test]
fn spawned_work_runs_in_a_span() {
    let capture = LogCapture::new();
    capture.install_global();

    let executor = Executor::new().expect("the executor starts");
    let (tx, rx) = mpsc::channel::<()>();
    executor.spawn(async move {
        let _ = tx.send(());
    });
    rx.recv_timeout(Duration::from_secs(5))
        .expect("the spawned work never ran");
    drop(executor);

    assert!(
        capture.find_span("core.runtime.task").is_some(),
        "no core.runtime.task span: {:?}",
        capture.spans()
    );
}
