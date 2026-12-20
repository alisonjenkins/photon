//! Constitution VI: the app reaches platform back-ends through `PlatformBackends`, which
//! builds them without touching hardware and wraps every one in `Traced`.
#![cfg(target_os = "linux")]
// A test that cannot set itself up should stop loudly.
#![allow(clippy::expect_used)]

use std::process::Command;

use elementium_observability_test::LogCapture;
use elementium_platform::SecretGetError;
use elementium_types::CorrelationId;
use photon_bevy::platform::PlatformBackends;

#[test]
fn building_opens_nothing() {
    let capture = LogCapture::new();
    capture.run(|| {
        let _backends = PlatformBackends::builder()
            .correlation_id(CorrelationId::new())
            .build();
    });

    // Every platform call opens a span; none open means no back-end was asked anything, so
    // no portal, camera, microphone or keyring was reached.
    assert!(
        capture.spans().is_empty(),
        "building made platform calls: {:?}",
        capture.spans()
    );
}

#[test]
fn every_backend_it_returns_is_traced() {
    let backends = PlatformBackends::builder()
        .correlation_id(CorrelationId::new())
        .build();
    let capture = LogCapture::new();
    capture.run(|| {
        backends.screen.as_ref().expect("screen").capabilities();
        backends
            .share_audio
            .as_ref()
            .expect("share audio")
            .capabilities();
        backends.audio.as_ref().expect("audio").capabilities();
        backends.camera.as_ref().expect("camera").capabilities();
        backends.encoders.as_ref().expect("encoders").capabilities();
        backends.decoders.as_ref().expect("decoders").capabilities();
        backends.secrets.as_ref().expect("secrets").capabilities();
        backends
            .call_media
            .as_ref()
            .expect("call media")
            .capabilities();
    });

    for span in [
        "screen.capabilities",
        "share_audio.capabilities",
        "audio_devices.capabilities",
        "camera.capabilities",
        "encoder_factory.capabilities",
        "decoder_factory.capabilities",
        "secret.capabilities",
        "call_media.capabilities",
    ] {
        assert!(capture.find_span(span).is_some(), "no span named {span}");
    }
}

const NO_KEYRING_ENV: &str = "PHOTON_PLATFORM_NO_KEYRING_CHILD";
const NO_KEYRING_TEST: &str = "secret_store_without_secret_service_in_child";
/// A session bus address nothing listens on, so Secret Service cannot answer.
const DEAD_BUS: &str = "unix:path=/nonexistent";

// The store is real, so the check runs in a child process whose session bus points nowhere:
// however the tests are started, they never reach the user's keyring. An unreachable keyring
// is a backend failure with its cause, not "locked": calling it locked hid the real cause
// from the log.
#[test]
fn without_secret_service_the_secret_store_reports_the_keyring_as_unavailable() {
    if std::env::var_os(NO_KEYRING_ENV).is_some() {
        return;
    }
    let data = tempfile::tempdir().expect("tempdir");
    let output = Command::new(std::env::current_exe().expect("test binary path"))
        .args([
            "--exact",
            NO_KEYRING_TEST,
            "--nocapture",
            "--test-threads=1",
        ])
        .env(NO_KEYRING_ENV, "1")
        .env("DBUS_SESSION_BUS_ADDRESS", DEAD_BUS)
        .env("XDG_DATA_HOME", data.path())
        .output()
        .expect("run child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "child failed:\nstdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        stdout.contains(&format!("test {NO_KEYRING_TEST} ... ok")),
        "the child ran no check:\n{stdout}"
    );
}

#[test]
fn secret_store_without_secret_service_in_child() {
    // Runs only inside the child process started above.
    if std::env::var_os(NO_KEYRING_ENV).is_none() {
        return;
    }
    assert_eq!(
        std::env::var("DBUS_SESSION_BUS_ADDRESS").as_deref(),
        Ok(DEAD_BUS),
        "the child must not see a live session bus"
    );
    let backends = PlatformBackends::builder()
        .correlation_id(CorrelationId::new())
        .build();
    let secrets = backends.secrets.as_ref().expect("secrets");
    let capture = LogCapture::new();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");

    let result = capture.run(|| runtime.block_on(secrets.get("session")));

    assert!(
        matches!(result, Err(SecretGetError::Backend { .. })),
        "expected a backend failure, got {result:?}"
    );
    assert!(capture.find_span("secret.get").is_some());
}

#[test]
fn builder_debug_hides_the_passphrase() {
    let builder = PlatformBackends::builder().secret_passphrase("hunter2-passphrase".to_owned());
    let shown = format!("{builder:?}");
    assert!(
        !shown.contains("hunter2-passphrase"),
        "passphrase in Debug: {shown}"
    );
}
