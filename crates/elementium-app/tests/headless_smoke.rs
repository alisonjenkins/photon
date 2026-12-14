//! `photon-headless`, the client with no window and no renderer (spec 016, US1): over the
//! in-memory fakes it starts, restores the saved session, and exits 0 when its time is up.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::expect_used, clippy::panic)]

use std::process::Command;
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_photon-headless");
const LIMIT: Duration = Duration::from_secs(30);

fn headless(args: &[&str], home: &std::path::Path) -> std::process::Output {
    let mut child = Command::new(BIN)
        .args(args)
        .env("XDG_DATA_HOME", home)
        .env("XDG_CONFIG_HOME", home)
        .env("XDG_STATE_HOME", home)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn photon-headless");
    let start = Instant::now();
    while child.try_wait().expect("poll child").is_none() {
        if start.elapsed() > LIMIT {
            child.kill().expect("kill hung child");
            panic!("photon-headless did not exit within {LIMIT:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().expect("collect output")
}

#[test]
fn fake_run_starts_and_exits_zero_after_its_time() {
    let home = tempfile::tempdir().expect("tempdir");
    let started = Instant::now();
    let out = headless(&["--fake", "--exit-after", "2s"], home.path());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "exit {:?}: {stderr}", out.status);
    assert!(
        started.elapsed() >= Duration::from_secs(2),
        "left before --exit-after: {:?}",
        started.elapsed()
    );
}

#[test]
fn fake_run_joins_a_call_with_join() {
    let home = tempfile::tempdir().expect("tempdir");
    let out = headless(
        &[
            "--fake",
            "--exit-after",
            "2s",
            "--join",
            "!call:example.test",
        ],
        home.path(),
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "exit {:?}: {stderr}", out.status);
    assert!(
        stdout.contains("call connected"),
        "no connected call reported; stdout: {stdout} stderr: {stderr}"
    );
}

#[test]
fn unknown_flag_is_refused_with_its_name() {
    let home = tempfile::tempdir().expect("tempdir");
    let out = headless(&["--bogus"], home.path());
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--bogus"));
}
