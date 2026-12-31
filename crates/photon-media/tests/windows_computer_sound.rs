//! Hearing on a real Windows what another program plays through the speakers.

#![cfg(target_os = "windows")]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::panic,
    reason = "tests fail by panicking"
)]

use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use photon_media::computer_sound::ComputerSound;

const PLAYS_SOUND: &str = "PHOTON_TEST_PLAYS_SOUND";

/// The tone peaks at a quarter, and Windows may turn it down a little.
const AUDIBLE: f32 = 0.05;

const PATIENCE: Duration = Duration::from_secs(20);

/// A program that is killed when dropped.
struct Program(Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Another program that plays a tone.
fn tone() -> Program {
    let this = std::env::current_exe().expect("this program has a path");
    Program(
        Command::new(this)
            .args(["play_a_tone", "--exact", "--ignored"])
            .stdout(Stdio::null())
            .spawn()
            .expect("the tone starts"),
    )
}

/// Waits until something told satisfies `wanted`, where `None` is "nothing plays".
fn wait_for(told: &Receiver<Option<f32>>, what: &str, wanted: impl Fn(Option<f32>) -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match told.recv_timeout(left) {
            Ok(peak) if wanted(peak) => return,
            Ok(_) => {}
            Err(error) => panic!("never heard {what}: {error}"),
        }
    }
    panic!("never heard {what}");
}

#[test]
fn another_programs_sound_is_heard_until_it_stops() {
    if std::env::var_os(PLAYS_SOUND).is_none() {
        eprintln!("skipped: it plays sound, set {PLAYS_SOUND} to run it");
        return;
    }
    let (tell, told) = channel();
    let _listening = ComputerSound::listen(move |frame| {
        let peak = frame.map(|frame| frame.data.iter().fold(0.0_f32, |peak, s| peak.max(s.abs())));
        let _ = tell.send(peak);
    })
    .expect("listening starts");

    for _ in 0..2 {
        let playing = tone();
        wait_for(&told, "the tone", |peak| {
            peak.is_some_and(|peak| peak > AUDIBLE)
        });
        drop(playing);
        wait_for(&told, "nothing", |peak| peak.is_none());
    }
}

#[test]
#[ignore = "plays sound, started by the test above"]
fn play_a_tone() {
    let speaker = cpal::default_host()
        .default_output_device()
        .expect("there is a speaker");
    let config = speaker
        .default_output_config()
        .expect("the speaker says what it plays")
        .config();
    let channels = usize::from(config.channels);
    let step = 440.0 * std::f32::consts::TAU / f32::from(48_000_u16);
    let mut phase = 0.0_f32;
    let stream = speaker
        .build_output_stream(
            config,
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                for frame in data.chunks_mut(channels) {
                    phase = (phase + step) % std::f32::consts::TAU;
                    frame.fill(phase.sin() * 0.25);
                }
            },
            |error| eprintln!("the tone: {error}"),
            None,
        )
        .expect("the speaker opens");
    stream.play().expect("the tone plays");
    std::thread::sleep(Duration::from_secs(60));
}
