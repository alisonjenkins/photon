//! A call key's send is traced under the call it belongs to, so a log line says which call sent it.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

#[path = "support/call_harness.rs"]
mod call_harness;
use call_harness::Call;

use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use photon_core::call::owner::fake::FakeCallHarness;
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
fn a_key_sent_on_join_is_traced_with_the_call_id() {
    let sink = Sink::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(sink.clone())
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let harness = FakeCallHarness::with_default_peer();
        let _call = Call::connected(&harness);
    });
    let text = {
        let bytes = sink.0.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&bytes).into_owned()
    };
    assert!(
        text.contains("call_key.send{call_id="),
        "no key send traced under a call id: {text}"
    );
}
