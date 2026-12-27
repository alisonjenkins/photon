//! A decoder child that dies under a running call. In a test program of its own, because it
//! kills every video child of this process.
#![cfg(any(
    target_os = "freebsd",
    target_os = "linux",
    target_os = "macos",
    target_os = "openbsd",
    windows
))]
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use photon_codec::Vp8Encoder;
use photon_decoder::host::{
    CrashCause, DecoderHost, Output, SandboxError, TrackDecoder, TrackState,
};
use photon_decoder::link::ChildEnd;
#[cfg(target_os = "linux")]
use photon_decoder::linux::LinuxSandbox as Sandbox;
#[cfg(any(target_os = "freebsd", target_os = "macos", target_os = "openbsd"))]
use photon_decoder::unix::UnixSandbox as Sandbox;
#[cfg(windows)]
use photon_decoder::windows::WindowsSandbox as Sandbox;
use photon_decoder::wire::{MediaKind, TrackCodec};
use photon_types::I420Frame;

/// Kill the child under a running call, as a crash would.
#[cfg(any(target_os = "freebsd", target_os = "macos", target_os = "openbsd"))]
fn kill_child() {
    let own = std::process::id().to_string();
    let killed = Command::new("pkill")
        .args(["-9", "-P", &own, "decoder-probe"])
        .status()
        .unwrap();
    assert!(killed.success());
}

/// Kill the child under a running call, as a crash would.
#[cfg(windows)]
fn kill_child() {
    let killed = Command::new("taskkill")
        .args(["/F", "/IM", "decoder-probe.exe"])
        .status()
        .unwrap();
    assert!(killed.success());
}

/// Kill the child under a running call, as a crash would.
#[cfg(target_os = "linux")]
fn kill_child() {
    let own = std::process::id().to_string();
    for entry in std::fs::read_dir("/proc").unwrap().flatten() {
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        // "pid (name) state parent ..."
        let Some((head, tail)) = stat.rsplit_once(") ") else {
            continue;
        };
        let parent = tail.split(' ').nth(1);
        if head.ends_with("(photon-video") && parent == Some(own.as_str()) {
            let pid = entry.file_name().into_string().unwrap();
            Command::new("kill").args(["-9", &pid]).status().unwrap();
        }
    }
}

/// Outcome 3 of the spec: pictures again within 2 seconds of a crash.
#[test]
fn pictures_are_back_soon_after_a_crash() {
    let picture = I420Frame::from_planes(
        320,
        180,
        &vec![90; 57_600],
        &vec![120; 14_400],
        &vec![130; 14_400],
        0,
    )
    .expect("the planes fit");
    let packets = Vp8Encoder::new(320, 180, 800, 30)
        .and_then(|mut encoder| encoder.encode(&picture))
        .expect("it encodes");
    let keyframe = packets.first().expect("a keyframe").data.as_bytes();
    let sandbox = Sandbox::with_program(
        env!("CARGO_BIN_EXE_decoder-probe"),
        [photon_decoder::DECODER_ARGUMENT],
    );
    let mut track = DecoderHost::new(Arc::new(sandbox), MediaKind::Video).track(TrackCodec::Vp8);
    assert!(matches!(track.decode(keyframe), Ok(Output::Picture(_))));

    kill_child();
    let crashed = Instant::now();
    let failure = track.decode(keyframe);
    assert!(
        matches!(
            failure,
            Err(SandboxError::Crashed(CrashCause::Ended(
                ChildEnd::Signalled { signal: 9 } | ChildEnd::Exited { code: 1 }
            )))
        ),
        "{failure:?}"
    );
    assert!(shown_again(&mut track, keyframe) && crashed.elapsed() < Duration::from_secs(2));
    assert_eq!(track.state(), TrackState::Shared);
}

fn shown_again(track: &mut TrackDecoder, keyframe: &[u8]) -> bool {
    for _ in 0..100 {
        if matches!(track.decode(keyframe), Ok(Output::Picture(_))) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}
