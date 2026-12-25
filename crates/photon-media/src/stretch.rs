//! Plays speech faster without raising its pitch.
//!
//! The sound is cut into pieces that overlap, which are put back together closer to each other
//! than they were (WSOLA). Each piece begins where it goes on best from the one before, looked
//! for within a few milliseconds.

use photon_types::AudioFrame;

/// The rate the lengths below are for.
const RATE: u32 = 48_000;
/// How long a piece is, in frames: 40 ms, a few turns of the lowest voice.
const PIECE: usize = 1_920;
/// How much of a piece the next one fades in over: 10 ms.
const OVERLAP: usize = 480;
/// How far a piece may begin after its place: 12 ms, a turn of a low voice.
const SEEK: usize = 576;
/// Every so many frames are compared, which is enough to find the place.
const STEP: usize = 4;

/// Speeds up sound of 48 kHz.
#[derive(Debug)]
pub struct Stretcher {
    speed: f32,
    channels: usize,
    /// What came and is not used up, with its channels in turn.
    waiting: Vec<f32>,
    /// The end of the last piece, which the next one fades in over.
    tail: Vec<f32>,
    /// The part of a frame by which the next piece is late.
    late: f32,
}

impl Stretcher {
    /// Plays `channels` channels `speed` times as fast. Slower than they came is not done.
    #[must_use]
    pub fn new(speed: f32, channels: u16) -> Self {
        Self {
            speed: speed.clamp(1.0, 4.0),
            channels: usize::from(channels.max(1)),
            waiting: Vec::new(),
            tail: Vec::new(),
            late: 0.0,
        }
    }

    /// Whether `frame` is sound this can speed up.
    #[must_use]
    pub fn takes(&self, frame: &AudioFrame) -> bool {
        frame.sample_rate == RATE && usize::from(frame.channels) == self.channels
    }

    /// Takes `sound` and gives what of it, and of what came before, is ready.
    #[must_use]
    pub fn take(&mut self, sound: &[f32]) -> Vec<f32> {
        self.waiting.extend_from_slice(sound);
        let mut ready = Vec::new();
        let mut from = 0_usize;
        while let Some(piece) = self.next_piece(from) {
            let begins = self.numbers(self.best_start(&piece));
            let kept = self.numbers(PIECE.saturating_sub(OVERLAP));
            let fade = self.numbers(OVERLAP);
            let piece = piece.get(begins..).unwrap_or_default();
            let (body, tail) = piece.split_at(kept.min(piece.len()));
            if self.tail.is_empty() {
                ready.extend_from_slice(body);
            } else {
                let (over, rest) = body.split_at(fade.min(body.len()));
                ready.extend(cross_fade(&self.tail, over, self.channels));
                ready.extend_from_slice(rest);
            }
            let tail = tail.get(..fade).unwrap_or(tail).to_vec();
            self.tail = tail;
            let step = self.step();
            from = from.saturating_add(self.numbers(step));
        }
        self.waiting.drain(..from.min(self.waiting.len()));
        ready
    }

    /// The end of the sound: what is still waiting.
    #[must_use]
    pub fn finish(&mut self) -> Vec<f32> {
        // Enough silence for the last of it to be in a whole piece.
        let silence = self.numbers(PIECE.saturating_add(SEEK));
        self.take(&vec![0.0; silence])
    }

    /// `frames` frames in numbers of all channels.
    const fn numbers(&self, frames: usize) -> usize {
        frames.saturating_mul(self.channels)
    }

    /// The room the next piece is looked for in, once all of it is here.
    fn next_piece(&self, from: usize) -> Option<Vec<f32>> {
        let room = self.numbers(PIECE.saturating_add(SEEK));
        self.waiting.get(from..from.checked_add(room)?).map(<[f32]>::to_vec)
    }

    /// How many frames of the sound a piece uses up, which is more than it plays.
    #[allow(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "a few thousand frames, and never below nought"
    )]
    const fn step(&mut self) -> usize {
        let exact = (PIECE.saturating_sub(OVERLAP) as f32).mul_add(self.speed, self.late);
        self.late = exact.fract();
        exact as usize
    }

    /// The frame in `room` at which the sound goes on best from the last piece.
    fn best_start(&self, room: &[f32]) -> usize {
        if self.tail.is_empty() {
            return 0;
        }
        let stride = self.numbers(STEP);
        let likeness = |start: usize| {
            let there = room.get(self.numbers(start)..).unwrap_or_default();
            let pairs = self.tail.iter().step_by(stride).zip(there.iter().step_by(stride));
            let (same, loud) = pairs.fold((0.0_f32, 1e-6_f32), |(same, loud), (a, b)| {
                (a.mul_add(*b, same), b.mul_add(*b, loud))
            });
            same / loud.sqrt()
        };
        let starts = (0..SEEK).step_by(STEP).map(|start| (start, likeness(start)));
        let best = starts.fold((0, f32::MIN), |best, now| if now.1 > best.1 { now } else { best });
        best.0
    }
}

/// `before` fading out as `after` fades in.
fn cross_fade<'a>(
    before: &'a [f32],
    after: &'a [f32],
    channels: usize,
) -> impl Iterator<Item = f32> + 'a {
    let mut share = 0.0_f32;
    let step = 1.0 / f32::from(u16::try_from(OVERLAP).unwrap_or(u16::MAX));
    let pairs = before.chunks(channels).zip(after.chunks(channels));
    pairs.flat_map(move |(old, new)| {
        let part = share;
        share += step;
        old.iter().zip(new).map(move |(old, new)| new.mul_add(part, old * (1.0 - part)))
    })
}

#[cfg(test)]
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    clippy::indexing_slicing,
    reason = "a small, fixed sound"
)]
mod tests {
    use super::*;

    /// A second of a 200 Hz tone on the left, and silence on the right.
    fn tone() -> Vec<f32> {
        let turn = std::f32::consts::TAU * 200.0 / RATE as f32;
        (0..RATE).flat_map(|at| [(turn * at as f32).sin() * 0.5, 0.0]).collect()
    }

    fn sped_up(speed: f32) -> Vec<f32> {
        let mut stretcher = Stretcher::new(speed, 2);
        let mut out = Vec::new();
        // In pieces of 20 ms, as a decoder gives them.
        for frame in tone().chunks(1_920) {
            out.extend(stretcher.take(frame));
        }
        out.extend(stretcher.finish());
        out
    }

    #[test]
    fn it_is_shorter_by_the_speed() {
        for speed in [1.0, 1.5, 2.0] {
            let seconds = sped_up(speed).len() as f32 / 2.0 / RATE as f32;
            assert!((seconds - 1.0 / speed).abs() < 0.05, "{speed}: {seconds} s");
        }
    }

    #[test]
    fn the_pitch_and_the_channels_stay() {
        let out = sped_up(2.0);
        assert!(out.iter().skip(1).step_by(2).all(|right| *right == 0.0));
        let left: Vec<f32> = out.iter().step_by(2).take(RATE as usize * 2 / 5).copied().collect();
        let ups = left.windows(2).filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0).count();
        // 200 a second for 400 ms.
        assert!((78..=82).contains(&ups), "{ups} turns");
    }

    #[test]
    fn the_pieces_meet_without_a_click() {
        let steepest = std::f32::consts::TAU * 200.0 / RATE as f32 * 0.5;
        let out = sped_up(1.5);
        let left: Vec<f32> = out.iter().step_by(2).take(RATE as usize / 2).copied().collect();
        let jump = left.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max);
        assert!(jump < steepest * 2.0, "a jump of {jump}");
    }
}
