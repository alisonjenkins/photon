//! The per-call diagnostics line and its throttle (contracts/call-diagnostics.md, FR-025).
//!
//! `format_line` is pure, so the line is asserted exactly. The reporter's emission is read back
//! through `LogCapture::run`, which installs a thread-local subscriber for the closure.
#![allow(clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::time::Duration;

use photon_observability_test::LogCapture;
use photon_platform::AudioScope;
use photon_platform::DecodedMedia;
use photon_platform::DecoderLayers;
use photon_platform::DecoderStats;
use photon_platform::call_media::{
    AudioTrackSource, CallState, CallStats, InboundTrackStats, OutboundAudioStats,
    OutboundVideoStats, ParticipantId, Resuming, SfuSilence, TransportStats, VideoTrackSource,
};
use photon_platform::codec::CodecImpl;
use photon_core::call::diagnostics::{DiagnosticsReporter, format_line};

const GOLDEN_LINE: &str = "call final=false state=connected participants=2 own_key_index=1 \
    key_rotations=3 keys_sent=4 keys_received=5 reconnects=6 cameras_paused=7 \
    | video_out track=camera frames_captured=100 frames_encoded=90 frames_dropped_pacer=2 \
    keyframes_encoded=1 keyframe_requests_received=1 keyframe_requests_answered=1 \
    bitrate_target_kbps=1200 bitrate_actual_kbps=1100 encrypt_failures=0 write_failures=0 \
    encoder_kind=hardware:vaapi fps_sent=29.5 fps_captured=30.0 packet_loss_pct=2.5 rtt_ms=na \
    | audio_out source=microphone frames_captured=50 frames_encoded=49 encrypt_failures=0 \
    write_failures=0 capture_overruns=0 \
    | in participant=@alice:example.org/DEVICE_A frames_received=10 frames_decrypted=9 \
    frames_decoded=8 decrypt_failures_no_key=1 decrypt_failures_bad_key=0 \
    keyframe_requests_sent=2 fps_shown=24.0 jitter_ms=na packet_loss_pct=0.5 \
    playout_underruns=3";

const fn video(encoder_kind: CodecImpl) -> OutboundVideoStats {
    OutboundVideoStats {
        track: VideoTrackSource::Camera,
        frames_captured: 0,
        frames_encoded: 0,
        frames_dropped_pacer: 0,
        keyframes_encoded: 0,
        keyframe_requests_received: 0,
        keyframe_requests_answered: 0,
        bitrate_target_kbps: 0,
        bitrate_actual_kbps: 0,
        encrypt_failures: 0,
        write_failures: 0,
        encoder_kind,
        fps_sent: 0.0,
        fps_captured: 0.0,
        packet_loss_pct: None,
        rtt_ms: None,
    }
}

fn golden_stats() -> TransportStats {
    TransportStats {
        outbound_links: Vec::new(),
        call: CallStats {
            state: CallState::Connected,
            participants: 2,
            own_key_index: 1,
            key_rotations: 3,
            keys_sent: 4,
            keys_received: 5,
            reconnects: 6,
            cameras_paused: 7,
            silence: SfuSilence::default(),
            resuming: Resuming::default(),
        },
        outbound_video: vec![OutboundVideoStats {
            frames_captured: 100,
            frames_encoded: 90,
            frames_dropped_pacer: 2,
            keyframes_encoded: 1,
            keyframe_requests_received: 1,
            keyframe_requests_answered: 1,
            bitrate_target_kbps: 1200,
            bitrate_actual_kbps: 1100,
            encoder_kind: CodecImpl::Hardware {
                api: "vaapi".to_owned(),
            },
            fps_sent: 29.5,
            fps_captured: 30.0,
            packet_loss_pct: Some(2.5),
            ..video(CodecImpl::Software {
                codec: String::new(),
            })
        }],
        outbound_audio: vec![OutboundAudioStats {
            frames_captured: 50,
            frames_encoded: 49,
            encrypt_failures: 0,
            write_failures: 0,
            source: AudioTrackSource::Microphone,
            audio_scope: None,
            capture_overruns: 0,
        }],
        inbound: vec![inbound("@alice:example.org", "DEVICE_A", Some(3))],
        decoders: Vec::new(),
    }
}

fn inbound(user: &str, device: &str, playout_underruns: Option<u64>) -> InboundTrackStats {
    InboundTrackStats {
        participant: ParticipantId {
            user_id: user.to_owned(),
            device_id: device.to_owned(),
        },
        kind: None,
        bytes_received: None,
        frames_received: 10,
        frames_decrypted: 9,
        frames_decoded: 8,
        decrypt_failures_no_key: 1,
        decrypt_failures_bad_key: 0,
        keyframe_requests_sent: 2,
        fps_shown: Some(24.0),
        jitter_ms: None,
        packet_loss_pct: Some(0.5),
        rtt_ms: None,
        playout_underruns,
    }
}

fn audio_with_scope(scope: Option<AudioScope>) -> TransportStats {
    TransportStats {
        outbound_audio: vec![OutboundAudioStats {
            frames_captured: 0,
            frames_encoded: 0,
            encrypt_failures: 0,
            write_failures: 0,
            source: AudioTrackSource::ScreenAudio,
            audio_scope: scope,
            capture_overruns: 0,
        }],
        ..TransportStats::default()
    }
}

const fn reporter() -> DiagnosticsReporter {
    DiagnosticsReporter::new(Duration::from_secs(10))
}

#[test]
fn the_line_is_the_contract_text_for_a_full_snapshot() {
    assert_eq!(format_line(&golden_stats(), false), GOLDEN_LINE);
}

#[test]
fn the_closing_line_is_marked_final() {
    let line = format_line(&golden_stats(), true);
    assert!(
        line.starts_with("call final=true state=connected "),
        "{line}"
    );
}

#[test]
fn an_empty_snapshot_still_has_the_call_section() {
    let line = format_line(&TransportStats::default(), false);
    assert_eq!(
        line,
        "call final=false state=connecting participants=0 own_key_index=0 key_rotations=0 \
         keys_sent=0 keys_received=0 reconnects=0 cameras_paused=0"
    );
}

#[test]
fn every_call_state_has_its_contract_name() {
    for (state, name) in [
        (CallState::Connecting, "connecting"),
        (CallState::Connected, "connected"),
        (CallState::Reconnecting, "reconnecting"),
        (CallState::Ended, "ended"),
    ] {
        let stats = TransportStats {
            call: CallStats {
                state,
                ..CallStats::default()
            },
            ..TransportStats::default()
        };
        let expected = format!("call final=false state={name} ");
        assert!(
            format_line(&stats, false).starts_with(&expected),
            "{state:?} should read {name}"
        );
    }
}

#[test]
fn an_audio_scope_is_named_by_its_kind_only() {
    let cases = [
        (
            Some(AudioScope::Application {
                name: "Browser".to_owned(),
                stream: None,
            }),
            " audio_scope=application",
        ),
        (Some(AudioScope::SystemMix), " audio_scope=system_mix"),
        (Some(AudioScope::NoAudio), " audio_scope=no_audio"),
        (None, ""),
    ];
    for (scope, expected) in cases {
        let line = format_line(&audio_with_scope(scope), false);
        assert!(
            line.ends_with(expected),
            "{line} should end with {expected:?}"
        );
        assert!(
            !line.contains("Browser"),
            "the app name is not in the line: {line}"
        );
    }
}

#[test]
fn separators_and_whitespace_in_a_value_become_underscores() {
    let codec = CodecImpl::Software {
        codec: "vp8 a|b=c\"d".to_owned(),
    };
    let mut stats = TransportStats {
        outbound_video: vec![video(codec)],
        ..TransportStats::default()
    };
    stats.inbound.push(inbound("@a b|c", "d=\"e", None));

    let line = format_line(&stats, false);

    assert!(
        line.contains(" encoder_kind=software:vp8_a_b_c_d "),
        "{line}"
    );
    assert!(line.contains(" participant=@a_b_c/d__e "), "{line}");
}

#[test]
fn an_unmeasured_playout_count_is_na() {
    let stats = TransportStats {
        inbound: vec![inbound("@bob:example.org", "DEV", None)],
        ..TransportStats::default()
    };
    let line = format_line(&stats, false);
    assert!(line.ends_with(" playout_underruns=na"), "{line}");
}

#[test]
fn tick_stays_silent_until_one_interval_has_passed() {
    let capture = LogCapture::new();
    let mut reporter = reporter();
    let read = Cell::new(false);

    let emitted = capture.run(|| {
        reporter.tick(Duration::from_millis(9_999), || {
            read.set(true);
            TransportStats::default()
        })
    });

    assert!(!emitted, "a tick before the interval emits nothing");
    assert!(!read.get(), "stats are not read before a report is due");
    assert!(capture.find_event("call diagnostics").is_none());
}

#[test]
fn tick_reports_at_the_interval_and_then_once_per_interval() {
    let capture = LogCapture::new();
    let mut reporter = reporter();

    let (first, early, second) = capture.run(|| {
        let first = reporter.tick(Duration::from_secs(10), TransportStats::default);
        let early = reporter.tick(Duration::from_secs(15), TransportStats::default);
        let second = reporter.tick(Duration::from_secs(20), TransportStats::default);
        (first, early, second)
    });

    assert!(first, "a tick exactly one interval after the start reports");
    assert!(!early, "five seconds after a report is not due");
    assert!(
        second,
        "a tick one interval after the last report reports again"
    );
    assert_eq!(capture.events().len(), 2, "{:?}", capture.events());
}

#[test]
fn a_periodic_report_carries_the_line_for_its_snapshot() {
    let capture = LogCapture::new();
    let mut reporter = reporter();
    let stats = golden_stats();

    capture.run(|| reporter.tick(Duration::from_secs(10), || stats.clone()));

    let event = capture
        .find_event("call diagnostics")
        .expect("a diagnostics event");
    assert_eq!(event.field("final_report"), Some("false"));
    assert_eq!(
        event.field("line"),
        Some(format_line(&stats, false).as_str())
    );
}

#[test]
fn finish_emits_the_closing_line_once_and_stops_later_ticks() {
    let capture = LogCapture::new();
    let mut reporter = reporter();
    let stats = golden_stats();

    let (first, second, late_tick) = capture.run(|| {
        let first = reporter.finish(&stats);
        let second = reporter.finish(&stats);
        let late_tick = reporter.tick(Duration::from_secs(45), TransportStats::default);
        (first, second, late_tick)
    });

    assert!(first, "the first finish emits the closing line");
    assert!(!second, "a second finish emits nothing");
    assert!(!late_tick, "no periodic line follows the closing one");
    let events = capture.events();
    assert_eq!(events.len(), 1, "{events:?}");
    let event = events.first().expect("one event");
    assert_eq!(event.field("final_report"), Some("true"));
    assert_eq!(
        event.field("line"),
        Some(format_line(&stats, true).as_str())
    );
}

#[test]
fn the_confined_decoders_have_a_section_each() {
    let stats = TransportStats {
        decoders: vec![
            DecoderStats::default(),
            DecoderStats {
                media: DecodedMedia::Video,
                layers: Some(DecoderLayers {
                    syscalls: true,
                    limits: true,
                    files: true,
                    network: false,
                }),
                children: 2,
                crashes: 1,
                packets: 300,
                dropped: 4,
                round_trip_us: Some(1500),
            },
        ],
        ..TransportStats::default()
    };
    let line = format_line(&stats, false);
    let sections: Vec<&str> = line.split(" | ").skip(1).collect();
    assert_eq!(
        sections,
        [
            "decoder media=audio layers=na children=0 crashes=0 packets=0 packets_dropped=0 \
             round_trip_us=na",
            "decoder media=video layers=syscalls+limits+files children=2 crashes=1 packets=300 \
             packets_dropped=4 round_trip_us=1500",
        ]
    );
}
