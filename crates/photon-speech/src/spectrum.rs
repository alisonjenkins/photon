//! What the model hears of the sound: how loud each of 80 bands is, 100 times a second.

use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};

/// Bands of one step.
pub const BANDS: usize = 80;
/// Samples from one step to the next.
pub const STEP: usize = 160;
/// Samples one step looks at.
const WINDOW: usize = 400;
/// Samples of the transform, the window with quiet behind it.
const POINTS: usize = 512;
/// How much of the sample before is taken off each sample, which lifts the high sounds.
const LIFT: f32 = 0.97;
/// Added to each band, so that silence has a logarithm.
const FLOOR: f32 = 5.960_464_5e-8;

/// Turns sound into steps of [`BANDS`] numbers, as the model was taught with.
pub struct Spectrum {
    transform: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    /// For each band, its first line of the transform and the weights from there on.
    bands: Vec<(usize, Vec<f32>)>,
    /// Sound that later steps still look at, lifted.
    kept: Vec<f32>,
    last: f32,
    points: Vec<f32>,
    lines: Vec<Complex<f32>>,
}

impl Spectrum {
    pub fn new() -> Self {
        let transform = RealFftPlanner::<f32>::new().plan_fft_forward(POINTS);
        let turn = std::f32::consts::TAU / real(WINDOW.saturating_sub(1));
        Self {
            window: (0..WINDOW)
                .map(|at| (real(at) * turn).cos().mul_add(-0.5, 0.5))
                .collect(),
            bands: bands(),
            kept: Vec::new(),
            last: 0.0,
            points: transform.make_input_vec(),
            lines: transform.make_output_vec(),
            transform,
        }
    }

    /// Takes `sound` and adds the steps it completes to `steps`.
    pub fn take(&mut self, sound: &[f32], steps: &mut Vec<[f32; BANDS]>) {
        for &sample in sound {
            self.kept.push(LIFT.mul_add(-self.last, sample));
            self.last = sample;
        }
        let mut done = 0;
        while let Some(look) = self.kept.get(done..).and_then(|rest| rest.get(..WINDOW)) {
            self.points.fill(0.0);
            for ((point, sample), weight) in self.points.iter_mut().zip(look).zip(&self.window) {
                *point = sample * weight;
            }
            // It fails only for buffers of a wrong length, and these are its own.
            if self
                .transform
                .process(&mut self.points, &mut self.lines)
                .is_err()
            {
                self.lines.fill(Complex::default());
            }
            let mut step = [0.0; BANDS];
            for (value, (first, weights)) in step.iter_mut().zip(&self.bands) {
                let lines = self.lines.iter().skip(*first);
                let power: f32 = lines.zip(weights).map(|(l, w)| l.norm_sqr() * w).sum();
                *value = (power + FLOOR).ln();
            }
            steps.push(step);
            done = done.saturating_add(STEP);
        }
        self.kept.drain(..done.min(self.kept.len()));
    }
}

/// The weights of the bands: triangles that are as wide as the ear tells sounds apart, each
/// with the same area (the "Slaney" kind).
fn bands() -> Vec<(usize, Vec<f32>)> {
    let top = mel(8_000.0);
    let edge = |at: usize| hertz(top * real(at) / real(BANDS.saturating_add(1)));
    let line_width = 16_000.0 / real(POINTS);
    (0..BANDS)
        .map(|band| {
            let [low, middle, high] = [0, 1, 2].map(|on| edge(band.saturating_add(on)));
            let area = 2.0 / (high - low);
            let weights = (0..=POINTS / 2).map(|line| {
                let at = real(line) * line_width;
                let rise = (at - low) / (middle - low);
                let fall = (high - at) / (high - middle);
                rise.min(fall).max(0.0) * area
            });
            let mut weights: Vec<f32> = weights.collect();
            let first = weights.iter().take_while(|weight| **weight <= 0.0).count();
            weights.drain(..first);
            while weights.last().is_some_and(|weight| *weight <= 0.0) {
                weights.pop();
            }
            (first, weights)
        })
        .collect()
}

/// Even steps up to 1000 Hz, and even ratios above.
const BEND: f32 = 1_000.0;
const HERTZ_A_MEL: f32 = 200.0 / 3.0;
const MEL_AT_BEND: f32 = BEND / HERTZ_A_MEL;

/// How much the logarithm of the pitch grows for each mel above the bend.
fn growth() -> f32 {
    6.4_f32.ln() / 27.0
}

fn mel(hertz: f32) -> f32 {
    if hertz < BEND {
        hertz / HERTZ_A_MEL
    } else {
        (hertz / BEND).ln() / growth() + MEL_AT_BEND
    }
}

fn hertz(mel: f32) -> f32 {
    if mel < MEL_AT_BEND {
        mel * HERTZ_A_MEL
    } else {
        ((mel - MEL_AT_BEND) * growth()).exp() * BEND
    }
}

/// A small count as a real number.
fn real(count: usize) -> f32 {
    u16::try_from(count).unwrap_or(u16::MAX).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(pitch: f32, samples: usize) -> Vec<f32> {
        (0..samples)
            .map(|at| (real(at) * pitch * std::f32::consts::TAU / 16_000.0).sin() * 0.5)
            .collect()
    }

    /// The band that is loudest in the fifth step of a tone.
    fn loudest(pitch: f32) -> Option<usize> {
        let mut steps = Vec::new();
        Spectrum::new().take(&tone(pitch, 4_000), &mut steps);
        let step = steps.get(4)?;
        (0..BANDS).max_by(|a, b| {
            let [a, b] = [a, b].map(|at| step.get(*at).copied().unwrap_or(f32::MIN));
            a.total_cmp(&b)
        })
    }

    #[test]
    fn a_tone_is_loudest_in_the_band_of_its_pitch() {
        // 8000 Hz is 45.2 mel, so each of the 81 edges is 0.558 mel apart.
        assert_eq!(loudest(1_000.0), Some(26));
        assert_eq!(loudest(4_000.0), Some(62));
    }

    #[test]
    fn sound_gives_the_same_steps_in_any_pieces() {
        let sound = tone(440.0, 3_000);
        let mut whole = Vec::new();
        Spectrum::new().take(&sound, &mut whole);
        let mut pieces = Vec::new();
        let mut spectrum = Spectrum::new();
        for piece in sound.chunks(77) {
            spectrum.take(piece, &mut pieces);
        }
        assert_eq!(whole.len(), 17);
        assert_eq!(whole, pieces);
    }

    #[test]
    fn silence_is_the_floor() {
        let mut steps = Vec::new();
        Spectrum::new().take(&[0.0; WINDOW], &mut steps);
        assert_eq!(steps, [[FLOOR.ln(); BANDS]]);
    }
}
