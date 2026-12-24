//! Brings one remote voice to a common loudness, so a quiet person and a loud one in the same
//! call sound alike.
//!
//! [`crate::auto_gain`] does the like for our own microphone, by its peaks. This one goes by
//! the average level of speech, which is what an ear compares between two people, and moves
//! far more slowly: the far end has usually levelled its own words already, and what is left
//! is a steady difference between one person's setup and another's.
//!
//! - Only speech counts. Pauses neither move the level nor the gain, so the room behind a
//!   person who stops talking is not turned up.
//! - The gain moves a fraction of a decibel per frame, so it is not heard happening.
//! - It never makes a frame clip.

/// The average level speech is brought to, about -23 dBFS. Speech peaks some 15 dB above it.
const TARGET: f32 = 0.07;

/// How far a voice is turned up or down at most, 12 dB each way. Someone further out than
/// that has a broken microphone, and turning that up brings mostly noise.
const MAX_GAIN: f32 = 4.0;
const MIN_GAIN: f32 = 0.25;

/// A frame quieter than this is a pause, about -50 dBFS.
const SPEECH_FLOOR: f32 = 0.003;

/// How much each frame of speech counts in the average: about three seconds of memory at
/// 20 ms a frame.
const MEMORY: f32 = 1.0 / 150.0;

/// Frames of speech to hear before touching the gain, half a second.
const FRAMES_TO_JUDGE: u16 = 25;

/// The most the gain changes per frame: 2 dB a second up, 6 down.
const RISE: f32 = 1.0046;
const FALL: f32 = 0.9863;

/// The highest sample a raised frame may contain.
const CEILING: f32 = 0.98;

/// Over how many samples a changed gain is reached, so the step between frames is no click.
const RAMP: u8 = 240;

/// Follows one voice's loudness and evens it out.
#[derive(Debug)]
pub struct Leveller {
    /// The average power of the speech so far.
    power: f32,
    /// Frames of speech heard, until there are enough to judge by.
    heard: u16,
    /// What the voice's loudness asks for.
    gain: f32,
    /// What the last frame ended at.
    applied: f32,
}

impl Default for Leveller {
    fn default() -> Self {
        Self {
            power: 0.0,
            heard: 0,
            gain: 1.0,
            applied: 1.0,
        }
    }
}

impl Leveller {
    /// Even out one decoded frame, in place.
    pub fn apply(&mut self, samples: &mut [f32]) {
        let (count, sum, peak) = samples.iter().fold(
            (0.0_f32, 0.0_f32, 0.0_f32),
            |(count, sum, peak), sample| {
                (
                    count + 1.0,
                    sample.mul_add(*sample, sum),
                    peak.max(sample.abs()),
                )
            },
        );
        if count < 1.0 {
            return;
        }
        let power = sum / count;
        if power > SPEECH_FLOOR * SPEECH_FLOOR {
            self.hear(power);
        }
        // Turning up stops short of clipping; a frame that came in too hot is not our doing.
        let safe = if peak > 0.0 {
            (CEILING / peak).max(1.0)
        } else {
            MAX_GAIN
        };
        self.play_at(self.gain.min(safe), samples);
    }

    /// Take a frame of speech into account.
    fn hear(&mut self, power: f32) {
        self.heard = self.heard.saturating_add(1).min(FRAMES_TO_JUDGE);
        // The first frames average evenly, so the first word does not weigh for seconds.
        let share = if self.heard < FRAMES_TO_JUDGE {
            1.0 / f32::from(self.heard)
        } else {
            MEMORY
        };
        self.power = (power - self.power).mul_add(share, self.power);
        if self.heard < FRAMES_TO_JUDGE {
            return;
        }
        let wanted = (TARGET / self.power.sqrt()).clamp(MIN_GAIN, MAX_GAIN);
        self.gain = wanted.clamp(self.gain * FALL, self.gain * RISE);
    }

    fn play_at(&mut self, gain: f32, samples: &mut [f32]) {
        let step = (gain - self.applied) / f32::from(RAMP);
        let mut now = self.applied;
        let (ramped, rest) = samples.split_at_mut(samples.len().min(usize::from(RAMP)));
        for sample in ramped {
            now += step;
            *sample *= now;
        }
        for sample in rest {
            *sample *= gain;
        }
        self.applied = gain;
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::{CEILING, Leveller, MAX_GAIN, TARGET};

    /// 20 ms of stereo at a constant level.
    fn frame(level: f32) -> Vec<f32> {
        (0..1920)
            .map(|at| if at % 4 < 2 { level } else { -level })
            .collect()
    }

    /// The level that comes out after `count` frames at `level`.
    fn level_after(leveller: &mut Leveller, level: f32, count: usize) -> f32 {
        let mut last = 0.0;
        for _ in 0..count {
            let mut samples = frame(level);
            leveller.apply(&mut samples);
            last = samples.last().expect("a frame has samples").abs();
        }
        last
    }

    fn decibels(level: f32) -> f32 {
        20.0 * level.log10()
    }

    #[test]
    fn a_quiet_voice_and_a_loud_one_end_up_alike() {
        let quiet = level_after(&mut Leveller::default(), TARGET / 3.0, 1000);
        let loud = level_after(&mut Leveller::default(), TARGET * 3.0, 1000);
        assert!((decibels(quiet) - decibels(loud)).abs() < 1.0, "{quiet} {loud}");
        assert!((decibels(quiet) - decibels(TARGET)).abs() < 1.0, "{quiet}");
    }

    #[test]
    fn a_voice_at_the_right_level_is_left_alone() {
        let out = level_after(&mut Leveller::default(), TARGET, 1000);
        assert!((decibels(out) - decibels(TARGET)).abs() < 0.2, "{out}");
    }

    #[test]
    fn a_pause_does_not_turn_the_room_up() {
        let mut leveller = Leveller::default();
        level_after(&mut leveller, TARGET, 500);
        let room = level_after(&mut leveller, 0.001, 3000);
        assert!((room - 0.001).abs() < 0.0001, "{room}");
    }

    #[test]
    fn nothing_moves_before_there_is_enough_speech_to_judge() {
        let quiet = TARGET / 3.0;
        let out = level_after(&mut Leveller::default(), quiet, 24);
        assert!((out - quiet).abs() < f32::EPSILON, "{out}");
    }

    #[test]
    fn the_gain_moves_too_slowly_to_hear() {
        let mut leveller = Leveller::default();
        let mut before = level_after(&mut leveller, TARGET * 4.0, 25);
        for _ in 0..200 {
            let after = level_after(&mut leveller, TARGET * 4.0, 1);
            assert!((decibels(after) - decibels(before)).abs() < 0.13);
            before = after;
        }
    }

    #[test]
    fn a_very_quiet_voice_is_turned_up_only_so_far() {
        let out = level_after(&mut Leveller::default(), 0.005, 3000);
        assert!((out / 0.005 - MAX_GAIN).abs() < 0.1, "{out}");
    }

    #[test]
    fn a_shout_after_whispering_does_not_clip() {
        let mut leveller = Leveller::default();
        level_after(&mut leveller, 0.01, 1000);
        let shout = level_after(&mut leveller, 0.9, 1);
        assert!(shout <= CEILING + 0.001, "{shout}");
    }

    #[test]
    fn a_changed_gain_is_reached_without_a_jump() {
        let mut leveller = Leveller::default();
        level_after(&mut leveller, 0.01, 1000);
        // A frame that starts where the last ended and holds one steady value.
        let mut samples = vec![0.9_f32; 1920];
        leveller.apply(&mut samples);
        let steepest = samples
            .iter()
            .zip(samples.iter().skip(1))
            .map(|(one, next)| (next - one).abs())
            .fold(0.0_f32, f32::max);
        assert!(steepest < 0.02, "{steepest}");
    }

    #[test]
    fn an_empty_frame_is_nothing_to_do() {
        let mut leveller = Leveller::default();
        leveller.apply(&mut []);
        let out = level_after(&mut leveller, TARGET, 1);
        assert!((out - TARGET).abs() < f32::EPSILON);
    }
}
