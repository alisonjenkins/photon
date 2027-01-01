//! The real child: what it is stopped from doing, that it decodes exactly as the
//! decoders do outside it, and that Photon stands up to one that has been taken over.
#![cfg(any(
    target_os = "android",
    target_os = "freebsd",
    target_os = "linux",
    target_os = "macos",
    target_os = "openbsd",
    windows
))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used
)]

#[cfg(unix)]
use std::os::unix::process::ExitStatusExt as _;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use photon_codec::h264_codec::{H264Decoder, H264Encoder};
use photon_codec::{OpusDecoder, OpusEncoder, VideoDecoder, VideoEncoder, Vp8Decoder, Vp8Encoder};
use photon_decoder::host::{CrashCause, DecoderHost, MalformedAnswer, Output, SandboxError};
#[cfg(target_os = "linux")]
use photon_decoder::link::LentError;
use photon_decoder::link::{ChildEnd, DecoderSandbox as _, SpawnError};
#[cfg(any(target_os = "android", target_os = "linux"))]
use photon_decoder::linux::LinuxSandbox as Sandbox;
#[cfg(any(target_os = "freebsd", target_os = "macos", target_os = "openbsd"))]
use photon_decoder::unix::UnixSandbox as Sandbox;
#[cfg(windows)]
use photon_decoder::windows::WindowsSandbox as Sandbox;
use photon_decoder::wire::{Layers, MediaKind, Refusal, TrackCodec};
use photon_types::{AudioFrame, I420Frame, PlaintextMedia};

/// Where the probe was built, unless the test was taken to another machine, a phone for one.
static PROBE: LazyLock<String> = LazyLock::new(|| {
    std::env::var("PHOTON_DECODER_PROBE")
        .unwrap_or_else(|_| env!("CARGO_BIN_EXE_decoder-probe").to_owned())
});

fn real() -> Sandbox {
    Sandbox::with_program(&*PROBE, [photon_decoder::DECODER_ARGUMENT])
}

fn hostile(how: &str) -> Sandbox {
    Sandbox::with_program(&*PROBE, ["--hostile", how])
}

fn host(sandbox: Sandbox, kind: MediaKind) -> DecoderHost {
    DecoderHost::new(Arc::new(sandbox), kind)
}

/// `confinement` is a kind of media, or `free` for none.
fn attempt(what: &str, confinement: &str) -> ExitStatus {
    Command::new(&*PROBE)
        .args(["--try", what, confinement])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("the probe starts")
}

/// Each is tried unconfined first: a probe that cannot do it anyway would prove nothing.
#[cfg(windows)]
#[test]
fn a_confined_child_cannot_touch_anything() {
    let photon = format!("open-process:{}", std::process::id());
    let mut wrong = Vec::new();
    for what in [
        "read-a-file",
        "write-a-file",
        "list-a-folder",
        "udp-socket",
        "tcp-connect",
        "run-a-program",
        "read-settings",
        "open-the-clipboard",
        "executable-memory",
        "make-memory-executable",
        "too-much-memory",
        &photon,
    ] {
        let free = attempt(what, "free");
        if !free.success() {
            wrong.push(format!("{what} should work unconfined: {free}"));
        }
        for kind in [MediaKind::Audio, MediaKind::Video] {
            let end = confined(what, kind);
            if end != (ChildEnd::Exited { code: 10 }) {
                wrong.push(format!("{what} in the {kind:?} child {end}"));
            }
        }
    }
    for kind in [MediaKind::Audio, MediaKind::Video] {
        // The one folder that Windows makes for programs confined like this.
        let name = format!("photon.decoder.{}", kind.as_argument());
        let packages = std::env::var("LOCALAPPDATA").expect("a folder for settings");
        let own = format!(r"write-in:{packages}\Packages\{name}\AC");
        let free = attempt(&own, "free");
        let end = confined(&own, kind);
        if !free.success() || end != (ChildEnd::Exited { code: 10 }) {
            wrong.push(format!(
                "{own}: unconfined {free}, in the {kind:?} child {end}"
            ));
        }
        let end = confined("nothing", kind);
        if end != (ChildEnd::Exited { code: 0 }) {
            wrong.push(format!("the {kind:?} child {end} with nothing to do"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Each is tried unconfined first: a probe that cannot do it anyway would prove nothing.
#[cfg(any(target_os = "freebsd", target_os = "macos", target_os = "openbsd"))]
#[test]
fn a_confined_child_cannot_touch_anything() {
    let everywhere = [
        "read-a-file",
        "write-a-file",
        "list-a-folder",
        "udp-socket",
        "tcp-connect",
        "run-a-program",
        "signal-photon",
        "look-at-photon",
        "too-much-memory",
    ];
    // What only some of these systems can refuse. On the others it leads nowhere.
    let here: &[&str] = if cfg!(target_os = "macos") {
        &[
            "unix-socket",
            "start-a-thread",
            "find-a-service",
            "executable-memory",
            "make-memory-executable",
        ]
    } else if cfg!(target_os = "openbsd") {
        &["start-a-process", "executable-memory", "make-memory-executable"]
    } else {
        &["start-a-process"]
    };
    let mut wrong = Vec::new();
    for what in everywhere.iter().chain(here) {
        let free = attempt(what, "free");
        if !free.success() {
            wrong.push(format!("{what} should work unconfined: {free}"));
        }
        // OpenBSD ends a process that breaks its promise.
        let expected = if cfg!(target_os = "openbsd") && *what != "too-much-memory" {
            (None, Some(libc::SIGABRT))
        } else {
            (Some(10), None)
        };
        for kind in ["audio", "video"] {
            let confined = attempt(what, kind);
            if (confined.code(), confined.signal()) != expected {
                wrong.push(format!("{what} in the {kind} child: {confined}"));
            }
        }
    }
    for kind in ["audio", "video"] {
        let idle = attempt("nothing", kind);
        if !idle.success() {
            wrong.push(format!("the {kind} child with nothing to do: {idle}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A released program is signed for the hardened runtime. The child must work under it too.
#[cfg(target_os = "macos")]
#[test]
fn a_signed_child_starts() {
    let signed = std::env::temp_dir().join(format!("signed-probe-{}", std::process::id()));
    std::fs::copy(PROBE, &signed).expect("a copy to sign");
    let codesign = Command::new("codesign")
        .args(["--force", "--sign", "-", "--options", "runtime"])
        .arg(&signed)
        .output()
        .expect("codesign runs");
    assert!(codesign.status.success(), "{codesign:?}");
    let started =
        Sandbox::with_program(&signed, [photon_decoder::DECODER_ARGUMENT]).spawn(MediaKind::Video);
    let _ = std::fs::remove_file(&signed);
    started.expect("a signed child starts");
}

/// How a child ends that tries `what` once it is confined.
#[cfg(windows)]
fn confined(what: &str, kind: MediaKind) -> ChildEnd {
    match Sandbox::with_program(&*PROBE, ["--try", what]).spawn(kind) {
        Err(SpawnError::NotReady { end, .. }) => end,
        Err(error) => panic!("{what} in the {kind:?} child: {error:?}"),
        Ok(_) => panic!("{what} in the {kind:?} child: it greeted"),
    }
}

/// The kinds of child there are here.
#[cfg(target_os = "linux")]
const KINDS: [&str; 3] = ["audio", "video", "video-on-card"];
#[cfg(target_os = "android")]
const KINDS: [&str; 2] = ["audio", "video"];

/// The probe was told there is no more memory.
#[cfg(target_os = "linux")]
fn ran_out(ended: ExitStatus) -> bool {
    ended.code() == Some(10)
}

/// As on Linux, or Android's allocator gave up on it, which it may rather than say no. Not a
/// forbidden call, which is what giving up would look like with too short a list.
#[cfg(target_os = "android")]
fn ran_out(ended: ExitStatus) -> bool {
    ended.code() == Some(10) || ended.signal() == Some(libc::SIGABRT)
}

/// Each is tried unconfined first: a probe that cannot do it anyway would prove nothing.
#[cfg(any(target_os = "android", target_os = "linux"))]
#[test]
fn a_confined_child_cannot_touch_anything() {
    let refused = ["read-a-file", "write-a-file", "list-a-folder"];
    let forbidden = [
        "udp-socket",
        "tcp-connect",
        "unix-socket",
        "run-a-program",
        "start-a-thread",
        "signal-photon",
        "slow-a-thread",
        "move-a-thread",
        "more-privileges",
        "executable-memory",
        "make-memory-executable",
        "trace",
    ];
    for what in refused.into_iter().chain(forbidden) {
        let free = attempt(what, "free");
        assert!(free.success(), "{what} should work unconfined: {free}");
        for kind in KINDS {
            let confined = attempt(what, kind);
            // The card's driver asks for these two, and takes no for an answer.
            let asked =
                kind == "video-on-card" && what.ends_with("-a-thread") && what != "start-a-thread";
            let expected = if asked || refused.contains(&what) {
                (Some(10), None)
            } else {
                (None, Some(libc::SIGSYS))
            };
            assert_eq!(
                (confined.code(), confined.signal()),
                expected,
                "{what} in the {kind} child: {confined}"
            );
        }
    }
}

#[cfg(any(target_os = "android", target_os = "linux"))]
#[test]
fn a_confined_child_has_a_memory_limit() {
    assert!(attempt("too-much-memory", "free").success());
    assert!(attempt("too-much-memory-in-pieces", "free").success());
    for kind in KINDS {
        assert_eq!(attempt("too-much-memory", kind).code(), Some(10), "{kind}");
        let pieces = attempt("too-much-memory-in-pieces", kind);
        assert!(ran_out(pieces), "{kind}: {pieces}");
        assert!(attempt("nothing", kind).success(), "{kind}");
    }
}

#[test]
fn the_child_reports_what_confines_it() {
    for kind in [MediaKind::Audio, MediaKind::Video] {
        let started = real().spawn(kind).expect("a child starts");
        assert!(started.layers.has(Layers::SYSCALLS.with(Layers::LIMITS)));
        #[cfg(any(
            target_os = "freebsd",
            target_os = "macos",
            target_os = "openbsd",
            windows
        ))]
        assert!(started.layers.has(Layers::FILES.with(Layers::NETWORK)));
    }
}

/// It ends when its socket closes, rather than staying behind.
#[test]
fn a_dropped_child_is_gone() {
    let started = real().spawn(MediaKind::Audio).expect("a child starts");
    let before = Instant::now();
    drop(started);
    assert!(before.elapsed() < Duration::from_secs(1));
}

/// A picture that changes with `n`, so that each frame depends on the ones before it.
fn picture(width: u32, height: u32, n: u32) -> I420Frame {
    let plane = |w: u32, h: u32, salt: u32| -> Vec<u8> {
        (0..h)
            .flat_map(|y| (0..w).map(move |x| ((x + n * 2) / 4 + y / 8 + salt).to_le_bytes()[0]))
            .collect()
    };
    I420Frame::from_planes(
        width,
        height,
        &plane(width, height, 0),
        &plane(width / 2, height / 2, 40),
        &plane(width / 2, height / 2, 90),
        0,
    )
    .expect("the planes fit")
}

fn encoded(encoder: &mut impl VideoEncoder, frames: u32) -> Vec<PlaintextMedia> {
    let (width, height) = encoder.size();
    (0..frames)
        .flat_map(|n| {
            encoder
                .encode(&picture(width, height, n))
                .expect("it encodes")
        })
        .map(|frame| frame.data)
        .collect()
}

fn vp8(width: u32, height: u32) -> Vec<PlaintextMedia> {
    encoded(&mut Vp8Encoder::new(width, height, 800, 30).unwrap(), 8)
}

fn h264(width: u32, height: u32) -> Vec<PlaintextMedia> {
    encoded(&mut H264Encoder::new(width, height, 800, 30).unwrap(), 8)
}

fn assert_same_pictures(
    codec: TrackCodec,
    mut outside: impl VideoDecoder,
    packets: &[PlaintextMedia],
) {
    let mut inside = host(real(), MediaKind::Video).track(codec);
    let mut shown = 0;
    for packet in packets {
        let expected = outside.decode(packet).expect("it decodes").pop();
        match (inside.decode(packet.as_bytes()), expected) {
            (Ok(Output::Picture(got)), Some(want)) => {
                assert_eq!((got.width(), got.height()), (want.width(), want.height()));
                assert!(
                    got.y() == want.y() && got.u() == want.u() && got.v() == want.v(),
                    "{codec:?}: a picture differs"
                );
                shown += 1;
            }
            (Ok(Output::Nothing), None) => {}
            (got, want) => panic!("{codec:?}: {got:?}, not {}", want.is_some()),
        }
    }
    assert!(shown >= 6, "{codec:?} showed only {shown}");
}

#[test]
fn vp8_decodes_the_same_inside() {
    for (width, height) in [(320, 180), (1280, 720)] {
        let packets = vp8(width, height);
        assert_same_pictures(TrackCodec::Vp8, Vp8Decoder::new().unwrap(), &packets);
    }
}

#[test]
fn h264_decodes_the_same_inside() {
    for (width, height) in [(320, 192), (1280, 720)] {
        let packets = h264(width, height);
        assert_same_pictures(TrackCodec::H264, H264Decoder::new().unwrap(), &packets);
    }
}

fn tone(n: u16) -> AudioFrame {
    let data = (0..960_u16)
        .flat_map(|i| {
            let sample = f32::from(i).mul_add(0.05, f32::from(n)).sin() * 0.5;
            [sample, -sample]
        })
        .collect();
    AudioFrame {
        sample_rate: 48_000,
        channels: 2,
        data,
        timestamp_us: 0,
    }
}

#[test]
fn opus_decodes_the_same_inside() {
    let mut encoder = OpusEncoder::new(48_000, 2).unwrap();
    let mut outside = OpusDecoder::new(48_000, 2).unwrap();
    let mut inside = host(real(), MediaKind::Audio).track(TrackCodec::Opus);
    for n in 0..50 {
        let packet = encoder.encode(&tone(n)).unwrap();
        let expected = outside.decode(&packet, 960).unwrap().data;
        match inside.decode(packet.as_bytes()) {
            Ok(Output::Samples(got)) => assert_eq!(got, expected, "packet {n}"),
            other => panic!("packet {n}: {other:?}"),
        }
    }
}

/// Broken packets are what an attacker sends first. They may be refused; they must not be
/// what trips the system call list.
#[test]
fn broken_packets_do_not_end_the_child() {
    let video = host(real(), MediaKind::Video);
    for (codec, packets) in [
        (TrackCodec::Vp8, vp8(320, 180)),
        (TrackCodec::H264, h264(320, 192)),
    ] {
        let mut track = video.track(codec);
        for (n, packet) in packets.iter().enumerate() {
            for at in 0..24 {
                let mut bytes = packet.as_bytes().to_vec();
                let len = bytes.len();
                if let Some(byte) = bytes.get_mut((at * 37 + n) % len) {
                    *byte ^= 0x55;
                }
                bytes.truncate(len - at * len / 30);
                assert_survives(codec, &track.decode(&bytes));
            }
        }
    }
    let mut track = host(real(), MediaKind::Audio).track(TrackCodec::Opus);
    for n in 0_u8..=255 {
        assert_survives(TrackCodec::Opus, &track.decode(&[n, 3, 200, n, 7]));
    }
}

fn assert_survives(codec: TrackCodec, result: &Result<Output, SandboxError>) {
    assert!(
        matches!(result, Ok(_) | Err(SandboxError::Refused(Refusal::Packet))),
        "{codec:?}: {result:?}"
    );
}

/// Whatever a taken-over child answers, Photon refuses it, ends the child, and goes on.
#[test]
fn a_hostile_child_is_caught() {
    type Expected = fn(&CrashCause) -> bool;
    let caught: &[(&str, MediaKind, Expected)] = &[
        ("exit", MediaKind::Video, |cause| {
            matches!(cause, CrashCause::Ended(ChildEnd::Exited { code: 0 }))
        }),
        ("abort", MediaKind::Video, |cause| {
            // `SIGABRT`, and `STATUS_STACK_BUFFER_OVERRUN`, which is how Windows calls it.
            matches!(
                cause,
                CrashCause::Ended(
                    ChildEnd::Signalled { signal: 6 }
                        | ChildEnd::Exited {
                            code: -1_073_740_791
                        }
                )
            )
        }),
        #[cfg(target_os = "linux")]
        ("forbidden-ioctl", MediaKind::VideoOnCard, |cause| {
            let CrashCause::Ended(end) = cause else {
                return false;
            };
            // `TIOCGWINSZ`. What an update to the list needs to know.
            end.to_string()
                .ends_with("an ioctl with request 0x00005413")
        }),
        ("stuck", MediaKind::Audio, |cause| {
            matches!(cause, CrashCause::Stuck)
        }),
        // On a line that does not keep messages whole, the rest of it is waited for.
        ("short-message", MediaKind::Video, |cause| {
            malformed(cause)
                || (cfg!(not(any(target_os = "android", target_os = "linux", windows)))
                    && matches!(cause, CrashCause::Stuck))
        }),
        ("long-message", MediaKind::Video, malformed),
        ("garbage", MediaKind::Video, malformed),
        ("wrong-question", MediaKind::Video, malformed),
        ("huge-picture", MediaKind::Video, malformed),
        ("wrapping-picture", MediaKind::Video, malformed),
        ("narrow-rows", MediaKind::Video, malformed),
        ("too-many-samples", MediaKind::Audio, malformed),
        ("not-a-number", MediaKind::Audio, malformed),
        ("ready-again", MediaKind::Video, malformed),
    ];
    for &(how, kind, expected) in caught {
        let codec = match kind {
            MediaKind::Audio => TrackCodec::Opus,
            MediaKind::Video | MediaKind::VideoOnCard => TrackCodec::Vp8,
        };
        match host(hostile(how), kind).track(codec).decode(b"packet") {
            Err(SandboxError::Crashed(cause)) => {
                assert!(expected(&cause), "{how}: {cause:?}");
            }
            other => panic!("{how}: {other:?}"),
        }
    }
}

const fn malformed(cause: &CrashCause) -> bool {
    matches!(cause, CrashCause::Malformed(_))
}

/// The first answer of a flood may pass. The second is to a question not yet asked.
#[test]
fn a_flood_of_answers_is_caught() {
    let mut track = host(hostile("flood"), MediaKind::Video).track(TrackCodec::Vp8);
    let results = [track.decode(b"packet"), track.decode(b"packet")];
    let caught = results.iter().any(|result| {
        matches!(
            result,
            Err(SandboxError::Crashed(CrashCause::Malformed(
                MalformedAnswer::Unasked
            )))
        )
    });
    assert!(caught, "{results:?}");
}

#[cfg(target_os = "linux")]
/// A lent picture is taken only as graphics buffers in a plain order, and only when asked for.
#[test]
fn a_false_loan_is_caught() {
    type Expected = fn(MalformedAnswer) -> bool;
    let caught: [(&str, bool, Expected); 4] = [
        ("lends-a-file", true, |why| {
            why == MalformedAnswer::Lent(LentError::NotABuffer)
        }),
        ("lends-nothing", true, |why| {
            why == MalformedAnswer::Lent(LentError::Count(0))
        }),
        ("lends-compressed", true, |why| {
            matches!(why, MalformedAnswer::Lent(LentError::Modifier(_)))
        }),
        ("lends-a-file", false, |why| why == MalformedAnswer::Unasked),
    ];
    for (how, asked, expected) in caught {
        let mut track = host(hostile(how), MediaKind::VideoOnCard).track(TrackCodec::H264);
        let result = if asked {
            track.decode_for_gpu(b"packet")
        } else {
            track.decode(b"packet")
        };
        match result {
            Err(SandboxError::Crashed(CrashCause::Malformed(why))) => {
                assert!(expected(why), "{how}: {why:?}");
            }
            other => panic!("{how}: {other:?}"),
        }
    }
}

/// Samples are not an answer to a picture's question, nor the other way round.
#[test]
fn an_answer_of_the_wrong_kind_is_caught() {
    for (how, kind, codec) in [
        ("not-a-number", MediaKind::Video, TrackCodec::Vp8),
        ("narrow-rows", MediaKind::Audio, TrackCodec::Opus),
    ] {
        let result = host(hostile(how), kind).track(codec).decode(b"packet");
        assert!(
            matches!(
                result,
                Err(SandboxError::Crashed(CrashCause::Malformed(
                    MalformedAnswer::Unasked
                )))
            ),
            "{how}: {result:?}"
        );
    }
}

#[test]
fn a_child_that_is_not_confined_gets_no_packet() {
    assert!(matches!(
        hostile("unconfined").spawn(MediaKind::Video).err(),
        Some(SpawnError::Unconfined(_))
    ));
    assert!(matches!(
        hostile("no-greeting").spawn(MediaKind::Video).err(),
        Some(SpawnError::WrongGreeting(_))
    ));
    assert!(matches!(
        hostile("gone").spawn(MediaKind::Video).err(),
        Some(SpawnError::NotReady { .. })
    ));
    assert!(matches!(
        Sandbox::with_program("/does/not/exist", [""; 0])
            .spawn(MediaKind::Video)
            .err(),
        Some(SpawnError::Start(_))
    ));
}
