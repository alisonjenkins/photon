//! Brings sound to the rate the model reads.

use std::collections::VecDeque;

use crate::RATE;

/// Samples the filter looks at, for each one it keeps out of `every`.
const TAPS: usize = 16;

/// Keeps one sample out of so many, with what is too high for the new rate taken out first.
#[derive(Debug)]
pub struct Thinner {
    every: usize,
    weights: Vec<f32>,
    kept: VecDeque<f32>,
}

impl Thinner {
    /// For sound of `rate` samples a second; `None` unless [`RATE`] goes into it evenly.
    #[must_use]
    pub fn from_rate(rate: u32) -> Option<Self> {
        let every = rate.checked_div(RATE).filter(|every| *every > 0)?;
        if every.checked_mul(RATE) != Some(rate) {
            return None;
        }
        let ratio = f32::from(u16::try_from(every).ok()?);
        let every = usize::try_from(every).ok()?;
        let taps = if every == 1 {
            1
        } else {
            every.checked_mul(TAPS)?
        };
        let last = f32::from(u16::try_from(taps.saturating_sub(1)).ok()?);
        let weights: Vec<f32> = (0..u16::try_from(taps).ok()?)
            .map(|tap| {
                // A sinc that stops a little under half the new rate, in a Hann window.
                let from_middle = f32::from(tap) - last / 2.0;
                let turn = std::f32::consts::PI * 0.9 * from_middle / ratio;
                let sinc = if turn == 0.0 { 1.0 } else { turn.sin() / turn };
                let window = std::f32::consts::TAU * (f32::from(tap) + 1.0) / (last + 2.0);
                sinc * window.cos().mul_add(-0.5, 0.5)
            })
            .collect();
        let sum: f32 = weights.iter().sum();
        Some(Self {
            every,
            kept: std::iter::repeat_n(0.0, taps.saturating_sub(1)).collect(),
            weights: weights.into_iter().map(|weight| weight / sum).collect(),
        })
    }

    /// `sound` at the new rate. What is left over waits for the next.
    pub fn thin(&mut self, sound: impl IntoIterator<Item = f32>) -> Vec<f32> {
        self.kept.extend(sound);
        let mut thin = Vec::new();
        while self.kept.len() >= self.weights.len().max(self.every) {
            let pairs = self.kept.iter().zip(&self.weights);
            thin.push(pairs.map(|(sample, weight)| sample * weight).sum());
            self.kept.drain(..self.every);
        }
        thin
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(pitch: f32) -> impl Iterator<Item = f32> {
        (0..9_600_u16)
            .map(move |at| (f32::from(at) * pitch * std::f32::consts::TAU / 48_000.0).sin())
    }

    fn loudest(pitch: f32) -> Option<f32> {
        let thin = Thinner::from_rate(48_000)?.thin(tone(pitch));
        assert!((3_190..=3_200).contains(&thin.len()), "{}", thin.len());
        let settled = thin.iter().skip(100);
        settled.map(|sample| sample.abs()).max_by(f32::total_cmp)
    }

    #[test]
    fn speech_stays_and_what_is_too_high_goes() {
        assert!(loudest(1_000.0).is_some_and(|loudest| (0.95..1.05).contains(&loudest)));
        assert!(loudest(12_000.0).is_some_and(|loudest| loudest < 0.02));
    }

    #[test]
    fn a_rate_that_fits_is_left_alone_and_an_odd_one_refused() {
        let same = Thinner::from_rate(16_000).map(|mut same| same.thin([0.1, 0.2]));
        assert_eq!(same, Some(vec![0.1, 0.2]));
        assert!(Thinner::from_rate(44_100).is_none());
        assert!(Thinner::from_rate(8_000).is_none());
    }
}
