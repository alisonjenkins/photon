//! What one log line costs with the console and the lines kept for "Save diagnostics", as a
//! layer each and as one layer for both.
//!
//! `cargo run --release -p photon-native --example log_cost`

#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::print_stdout,
    reason = "a measuring tool"
)]

use std::hint::black_box;
use std::time::Instant;

use photon_native::diagnostics_buffer::{self, DiagnosticsBuffer};
use photon_native::logging::{redact, redacting_layer};
use tracing::Subscriber;
use tracing_subscriber::fmt::writer::MakeWriterExt as _;
use tracing_subscriber::layer::SubscriberExt as _;

const LINES: u32 = 20_000;
const ROUNDS: usize = 7;

/// The middle one of [`ROUNDS`] runs, in microseconds for each of [`LINES`].
fn each(mut run: impl FnMut()) -> f64 {
    let mut took: Vec<f64> = (0..ROUNDS)
        .map(|_| {
            let started = Instant::now();
            (0..LINES).for_each(|_| run());
            started.elapsed().as_secs_f64() * 1e6 / f64::from(LINES)
        })
        .collect();
    took.sort_by(f64::total_cmp);
    took.get(ROUNDS / 2).copied().unwrap_or_default()
}

fn lines(subscriber: impl Subscriber + Send + Sync) -> f64 {
    tracing::subscriber::with_default(subscriber, || {
        let span = tracing::info_span!("rooms.open", room = "!abcdefghijkl:example.org");
        let _entered = span.enter();
        each(|| {
            tracing::info!(
                elapsed_ms = black_box(41),
                rows = 120,
                "the room gave its timeline"
            );
        })
    })
}

fn main() {
    let kept = DiagnosticsBuffer::new(2_000);
    let apart = tracing_subscriber::registry()
        .with(redacting_layer(std::io::sink))
        .with(diagnostics_buffer::layer(&kept));
    println!("a layer each: {:.2} us a line", lines(apart));
    let both = std::io::sink.and(diagnostics_buffer::sink(&kept));
    let shared = tracing_subscriber::registry().with(redacting_layer(both));
    println!("one layer:    {:.2} us a line", lines(shared));

    let clean = "2026-12-27T09:00:00.000000Z  INFO rooms.open{room=!abcdefghijkl:example.org}: \
                 photon_core::rooms: the room gave its timeline elapsed_ms=41 rows=120";
    let secret = format!("{clean} token=syt_YWxpY2U_AbCdEfGhIjKl");
    for (name, line) in [("clean", clean), ("with a token", secret.as_str())] {
        let took = each(|| {
            black_box(redact(black_box(line)));
        });
        println!("redacting a line, {name}: {took:.2} us");
    }
}
