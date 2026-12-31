//! Sending the sound of a shared window or screen on Windows, heard back from a real tone.
//! It plays through the default speakers, so it runs only where `PHOTON_TEST_PLAYS_SOUND` is
//! set: the Windows test machine, whose sound card goes nowhere.
#![cfg(target_os = "windows")]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::panic,
    reason = "tests fail by panicking"
)]

mod desktop;

use std::f32::consts::TAU;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use desktop::{PATIENCE, Program, is_notepad, pick, runtime};
use photon_platform::{
    AudioScope, CaptureHandle, ShareAudioBackend, ShareAudioError, SourceChooser,
};
use photon_screen::windows::WindowsScreenBackend;
use photon_screen::windows_audio::WindowsShareAudio;
use wasapi::{DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat};

const PLAYS_SOUND: &str = "PHOTON_TEST_PLAYS_SOUND";

/// The tone peaks at 0.25, and a capture of a quiet program gives exact silence.
const AUDIBLE: f32 = 0.05;

/// Long enough to be sure that a program is not in the capture.
const LISTEN: Duration = Duration::from_secs(1);

/// The loudest sample and the frame count since the last time it was asked.
#[derive(Clone, Default)]
struct Ear(Arc<Mutex<(f32, usize)>>);

impl Ear {
    fn take(&self) -> (f32, usize) {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    async fn after(&self, wait: Duration) -> (f32, usize) {
        self.take();
        tokio::time::sleep(wait).await;
        self.take()
    }

    async fn hears_a_tone(&self) -> bool {
        let deadline = Instant::now() + PATIENCE;
        while Instant::now() < deadline {
            if self.after(Duration::from_millis(100)).await.0 > AUDIBLE {
                return true;
            }
        }
        false
    }

    /// Whether sound keeps arriving and all of it is silence.
    async fn hears_silence(&self) -> bool {
        let (peak, frames) = self.after(LISTEN).await;
        peak <= AUDIBLE && frames > 0
    }
}

async fn listen(audio: &WindowsShareAudio, scope: AudioScope) -> (CaptureHandle, Ear) {
    let ear = Ear::default();
    let heard = ear.clone();
    let capture = audio
        .start(
            scope,
            Arc::new(move |frame| {
                let peak = frame
                    .data
                    .iter()
                    .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
                let mut heard = heard.0.lock().unwrap_or_else(PoisonError::into_inner);
                *heard = (heard.0.max(peak), heard.1.saturating_add(1));
            }),
        )
        .await
        .expect("start");
    (capture, ear)
}

fn program(pid: u32) -> AudioScope {
    AudioScope::Application {
        name: "a program".to_owned(),
        stream: Some(pid.to_string()),
    }
}

fn tone() -> Program {
    let this = std::env::current_exe().expect("the path of this test");
    Program(
        Command::new(this)
            .args(["play_a_tone", "--exact", "--ignored"])
            .stdout(Stdio::null())
            .spawn()
            .expect("start the tone"),
    )
}

/// One test, so that no tone of another test is heard.
#[test]
fn a_share_sends_the_sound_of_what_is_shared() {
    if std::env::var_os(PLAYS_SOUND).is_none() {
        eprintln!("skipped: it plays sound, set {PLAYS_SOUND} to run it");
        return;
    }
    runtime().block_on(async {
        let audio = WindowsShareAudio::new();
        let mut notepad = Program::notepad();
        let quiet = notepad.0.id();

        let chooser = SourceChooser::default();
        let window = pick(
            &WindowsScreenBackend::new(chooser.clone()),
            &chooser,
            is_notepad,
        )
        .await;
        let of_window = audio.scope_for(&window);
        assert!(
            matches!(&of_window, AudioScope::Application { stream: Some(pid), .. } if *pid == quiet.to_string()),
            "{of_window:?}, but Notepad is {quiet}"
        );

        let (_own, own) = listen(&audio, program(std::process::id())).await;
        assert!(own.hears_silence().await, "sound before the tone");

        let playing = tone();
        assert!(own.hears_a_tone().await, "a program started later is lost");

        let (shared, ear) = listen(&audio, program(playing.0.id())).await;
        assert!(ear.hears_a_tone().await, "the shared program is not heard");
        shared.stop().expect("stop");
        // Whatever was on its way when the share stopped.
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(ear.after(LISTEN).await, (0.0, 0), "sound after the stop");

        let (_window, ear) = listen(&audio, of_window.clone()).await;
        assert!(ear.hears_silence().await, "another program is heard");

        let (_screen, ear) = listen(&audio, AudioScope::SystemMix).await;
        assert!(ear.hears_silence().await, "Photon's own sound is sent back");

        let other = WindowsShareAudio::leaving_out(quiet);
        let (_screen, ear) = listen(&other, AudioScope::SystemMix).await;
        assert!(ear.hears_a_tone().await, "a screen share is silent");

        notepad.close();
        let gone = audio.start(of_window, Arc::new(|_| {})).await;
        assert!(
            matches!(gone, Err(ShareAudioError::ScopeUnavailable { .. })),
            "a closed program is captured"
        );
    });
}

/// The program that `tone` starts. It plays until it is stopped.
#[test]
#[ignore = "plays sound, started by the test above"]
fn play_a_tone() {
    const RATE: u16 = 48_000;
    windows_core::init_mta().expect("start COM");
    let format = WaveFormat::new(32, 32, SampleType::Float, usize::from(RATE), 2, None);
    let mut client = DeviceEnumerator::new()
        .and_then(|devices| devices.get_default_device(Direction::Render))
        .and_then(|speakers| speakers.get_iaudioclient())
        .expect("the default speakers");
    let mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: 200_000,
    };
    client
        .initialize_client(&format, Direction::Render, mode, None)
        .expect("open the speakers");
    let wants_more = client.set_get_eventhandle().expect("event");
    let speakers = client.get_audiorenderclient().expect("render client");
    client.start_stream().expect("play");
    // One second of 440 Hz ends where it began, so it repeats without a click.
    let mut samples = (0..RATE)
        .map(|index| (TAU * 440.0 * f32::from(index) / f32::from(RATE)).sin() * 0.25)
        .cycle();
    loop {
        let space = client.get_available_space_in_frames().expect("space");
        let bytes: Vec<u8> = samples
            .by_ref()
            .take(usize::try_from(space).expect("space"))
            .flat_map(|sample| [sample, sample])
            .flat_map(f32::to_le_bytes)
            .collect();
        if !bytes.is_empty() {
            speakers.write_to_device(&bytes, None).expect("write");
        }
        wants_more
            .wait_for_event(2000)
            .expect("the speakers stopped");
    }
}
