//! The closing diagnostics line of a call reports the state the transport was in when it ended.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::Call;

use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use photon_core::call::controls::CallControlRequest;
use photon_core::call::owner::fake::FakeCallHarness;
use photon_core::call::state::CallState;
use tracing_subscriber::fmt::MakeWriter;

#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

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

#[test]
fn the_closing_line_reports_the_connected_transport() {
    let sink = Sink::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(sink.clone())
        .with_max_level(tracing::Level::INFO)
        .with_ansi(false)
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let harness = FakeCallHarness::with_default_peer();
        let call = Call::connected(&harness);
        call.send(CallControlRequest::Leave);
        assert!(call.run_until(|d| d.call.state == CallState::Idle));
    });
    let text = {
        let bytes = sink.0.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&bytes).into_owned()
    };
    assert!(
        text.contains("call final=true state=connected"),
        "no closing line for the connected call: {text}"
    );
}
