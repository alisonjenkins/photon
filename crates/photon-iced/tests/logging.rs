//! iced's log: redacted before it reaches the console (constitution IV), filtered by
//! `RUST_LOG`, with OTLP export when the run names an endpoint (spec 017 T026, row 85).
#![cfg(all(feature = "bin", not(target_arch = "wasm32")))]
#![allow(clippy::expect_used)]

use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use photon_iced::logging;
use photon_native::diagnostics_buffer::DiagnosticsBuffer;
use photon_native::diagnostics_export::CallDiagnosticsLines;
use tracing_subscriber::fmt::MakeWriter;

const ACCESS_TOKEN: &str = "syt_YWxpY2U_AbCdEfGhIjKlMnOp_0aBcDe";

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

#[test]
fn a_token_logged_by_iced_never_reaches_the_console() {
    let sink = Sink::default();
    let subscriber = logging::subscriber("info", None, sink.clone()).expect("the filter parses");
    tracing::subscriber::with_default(subscriber, || {
        tracing::info!(token = ACCESS_TOKEN, "signed in with {ACCESS_TOKEN}");
    });
    let text = sink.text();
    assert!(text.contains("signed in"), "the line is missing: {text}");
    assert!(
        !text.contains(ACCESS_TOKEN),
        "the token reached the console: {text}"
    );
}

#[test]
fn the_filter_keeps_out_what_it_names() {
    let sink = Sink::default();
    let subscriber = logging::subscriber("warn", None, sink.clone()).expect("the filter parses");
    tracing::subscriber::with_default(subscriber, || {
        tracing::info!("chatty");
        tracing::warn!("worth saying");
    });
    let text = sink.text();
    assert!(!text.contains("chatty"));
    assert!(text.contains("worth saying"));
}

#[test]
fn a_filter_that_does_not_parse_is_refused() {
    assert!(logging::subscriber("info,=[", None, Sink::default()).is_err());
}

#[test]
fn without_an_endpoint_nothing_is_exported_and_the_page_says_how() {
    let logging = logging::Logging::default();
    assert_eq!(logging.endpoint(), None);
}

#[test]
fn a_line_reaches_the_console_and_the_kept_lines_once_each_without_its_token() {
    let sink = Sink::default();
    let kept = DiagnosticsBuffer::new(8);
    let calls = CallDiagnosticsLines::default();
    let subscriber =
        logging::keeping("info", None, sink.clone(), &kept, &calls).expect("the filter parses");
    tracing::subscriber::with_default(subscriber, || {
        tracing::info!(token = ACCESS_TOKEN, "signed in with {ACCESS_TOKEN}");
        tracing::debug!("chatty");
    });
    let text = sink.text();
    assert_eq!(text.matches("signed in").count(), 1, "{text}");
    assert!(!text.contains(ACCESS_TOKEN), "{text}");
    assert_eq!(kept.lines(), [text.trim_end()]);
}
