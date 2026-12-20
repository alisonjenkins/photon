//! `logging::start` installs a process-global subscriber and reads the environment, so each
//! check runs in a child process with the environment it needs (no `unsafe` `set_var`).
#![cfg(all(feature = "bin", not(target_arch = "wasm32")))]
// A test that cannot set itself up should stop loudly.
#![allow(clippy::expect_used, clippy::panic)]

use std::process::Command;

use photon_iced::logging;

const CHILD_ENV: &str = "PHOTON_ICED_LOGGING_CHILD";
/// An endpoint nothing listens on; nothing is exported within the test anyway.
const ENDPOINT: &str = "http://127.0.0.1:9";
const TOKEN: &str = "syt_YWxpY2U_AbCdEfGhIjKlMnOp_0aBcDe";

/// Run `test` from this binary in a child with `endpoint` as the OTLP endpoint, and return
/// what it printed to stderr.
fn child(test: &str, endpoint: Option<&str>) -> String {
    let mut command = Command::new(std::env::current_exe().expect("test binary path"));
    command
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, "1")
        .env("RUST_LOG", "info")
        .env_remove("OTEL_EXPORTER_OTLP_PROTOCOL");
    match endpoint {
        Some(endpoint) => command.env("OTEL_EXPORTER_OTLP_ENDPOINT", endpoint),
        None => command.env_remove("OTEL_EXPORTER_OTLP_ENDPOINT"),
    };
    let output = command.output().expect("run child");
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        output.status.success(),
        "child failed:\nstdout: {}\nstderr: {stderr}",
        String::from_utf8_lossy(&output.stdout),
    );
    stderr
}

#[test]
fn with_an_endpoint_the_run_exports_there_and_says_so() {
    let stderr = child("child_reports_its_endpoint", Some(ENDPOINT));
    assert!(
        stderr.contains("OTLP export on"),
        "no export line: {stderr}"
    );
    assert!(
        !stderr.contains(TOKEN),
        "the token reached the console: {stderr}"
    );
}

#[test]
fn without_an_endpoint_the_run_exports_nothing() {
    let stderr = child("child_reports_no_endpoint", None);
    assert!(
        stderr.contains("logging started"),
        "logging did not start: {stderr}"
    );
    assert!(
        !stderr.contains("OTLP export on"),
        "it exported anyway: {stderr}"
    );
}

#[test]
fn child_reports_its_endpoint() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    let logging = logging::start();
    assert_eq!(logging.endpoint(), Some(ENDPOINT));
    tracing::info!("signed in with {TOKEN}");
}

#[test]
fn child_reports_no_endpoint() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    assert_eq!(logging::start().endpoint(), None);
}
