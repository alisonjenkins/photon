//! Test signals made in code: a fan, a voice-like sound, and how loud each is.

#![allow(
    clippy::cast_precision_loss,
    clippy::as_conversions,
    clippy::arithmetic_side_effects,
    clippy::suboptimal_flops,
    reason = "test signals are made from small sample counts, written as the formulas read"
)]

use elementium_platform::voice::{STAGE_FRAME, STAGE_RATE};

/// A fan's noise at about -40 dBFS: mostly low rumble (white noise from a fixed
/// generator, smoothed hard) with a little hiss on top.
pub fn fan(frames: usize) -> Vec<f32> {
    let mut seed: u32 = 0x1234_5678;
    let mut rumble = 0.0_f32;
    (0..frames * STAGE_FRAME)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let white = (seed as f32 / u32::MAX as f32) - 0.5;
            rumble = 0.98_f32.mul_add(rumble, 0.02 * white);
            0.02_f32.mul_add(white, rumble * 0.25)
        })
        .collect()
}

/// A voice-like sound: a 140 Hz buzz with its harmonics, shaped by a vowel's formants
/// and opened and closed four times a second like syllables, at about -20 dBFS.
pub fn vowels(frames: usize) -> Vec<f32> {
    let rate = STAGE_RATE as f32;
    (0..frames * STAGE_FRAME)
        .map(|n| {
            let t = n as f32 / rate;
            let buzz: f32 = (1..=25)
                .map(|h| {
                    let f = 140.0 * h as f32;
                    let formant = (-((f - 700.0) / 300.0).powi(2)).exp()
                        + 0.5 * (-((f - 1200.0) / 300.0).powi(2)).exp();
                    formant * (std::f32::consts::TAU * f * t).sin()
                })
                .sum();
            let syllable = (std::f32::consts::TAU * 4.0 * t).sin().max(0.0);
            0.15 * syllable * buzz
        })
        .collect()
}

pub fn energy(samples: &[f32]) -> f32 {
    samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32
}

pub fn decibels(ratio: f32) -> f32 {
    10.0 * ratio.max(f32::MIN_POSITIVE).log10()
}
