//! Keeps how much of a voice is waiting to be played at what the network calls for.
//!
//! What waits is how late a packet may come without being missed, and also how late everyone is
//! heard. When the depth asked for changes, the sound is made a little longer or shorter: a few
//! milliseconds are played twice or left out, where the sound repeats itself anyway. This runs
//! in the callback that fills the speaker, so it allocates nothing beyond what the buffer grows.

use std::collections::VecDeque;

/// How long the depth is watched before it is judged, in milliseconds.
const WATCHED_MS: usize = 500;
/// Packets that have to come in that time. Fewer say nothing about the depth.
const ENOUGH_PACKETS: usize = 10;
/// Deeper than asked for by this much is made shorter.
const TOO_DEEP_MS: usize = 30;
/// Shallower than asked for by this much is made longer.
const TOO_SHALLOW_MS: usize = 15;
/// What is played between two changes of the sound.
const BETWEEN_MS: usize = 40;
/// The least and the most that is left out or played twice at once: the turns of a voice.
const SHORTEST_MS: usize = 5;
const LONGEST_MS: usize = 15;
/// How long one sound fades into the other.
const FADE_MS: usize = 5;
/// Every so many frames are compared, which is enough to find the place.
const STEP: usize = 4;

/// The shape of the sound in a buffer.
#[derive(Debug, Clone, Copy)]
pub struct Shape {
    pub channels: usize,
    /// Numbers of all channels in a millisecond.
    pub per_ms: usize,
}

impl Shape {
    const fn numbers(self, ms: usize) -> usize {
        self.per_ms.saturating_mul(ms)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Owed {
    #[default]
    Nothing,
    Shorter(usize),
    Longer(usize),
}

/// Watches one track's depth and corrects it. All amounts are numbers of all channels.
#[derive(Debug, Default)]
pub struct DepthKeeper {
    /// The most that waited right after a packet came: the packet that was the least late.
    deepest: usize,
    packets: usize,
    /// Played since the watch began, or since the last change.
    played: usize,
    owed: Owed,
}

impl DepthKeeper {
    /// Start over, as the track does.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// A packet came, and now `waiting` numbers wait.
    pub fn arrived(&mut self, waiting: usize) {
        self.deepest = self.deepest.max(waiting);
        self.packets = self.packets.saturating_add(1);
    }

    /// `sound` is about to play `next` numbers, and `asked` should wait.
    pub fn about_to_play(
        &mut self,
        sound: &mut VecDeque<f32>,
        next: usize,
        asked: usize,
        shape: Shape,
    ) {
        self.played = self.played.saturating_add(next);
        match self.owed {
            Owed::Nothing => {
                if self.played >= shape.numbers(WATCHED_MS) {
                    self.owed = self.judge(asked, shape);
                    self.deepest = 0;
                    self.packets = 0;
                    self.played = 0;
                }
            }
            Owed::Shorter(by) | Owed::Longer(by) => {
                if self.played < shape.numbers(BETWEEN_MS) {
                    return;
                }
                self.played = 0;
                let longer = matches!(self.owed, Owed::Longer(_));
                let changed = if longer {
                    play_twice(sound, shape)
                } else {
                    leave_out(sound, shape)
                };
                let left = by.saturating_sub(changed);
                self.owed = if changed == 0 || left < shape.numbers(SHORTEST_MS) {
                    // Packets that came meanwhile say nothing about the depth there is now.
                    self.deepest = 0;
                    self.packets = 0;
                    Owed::Nothing
                } else if longer {
                    Owed::Longer(left)
                } else {
                    Owed::Shorter(left)
                };
            }
        }
    }

    const fn judge(&self, asked: usize, shape: Shape) -> Owed {
        if self.packets < ENOUGH_PACKETS {
            return Owed::Nothing;
        }
        let over = self.deepest.saturating_sub(asked);
        let under = asked.saturating_sub(self.deepest);
        if over > shape.numbers(TOO_DEEP_MS) {
            Owed::Shorter(over)
        } else if under > shape.numbers(TOO_SHALLOW_MS) {
            Owed::Longer(under)
        } else {
            Owed::Nothing
        }
    }
}

/// Leave a few milliseconds at the front of `sound` out. Returns how many numbers.
fn leave_out(sound: &mut VecDeque<f32>, shape: Shape) -> usize {
    let Some(turn) = turn(sound, shape) else {
        return 0;
    };
    let fade = shape.numbers(FADE_MS);
    for at in 0..fade {
        let faded = share(at, shape);
        let old = sound.get(at).copied().unwrap_or(0.0);
        if let Some(new) = sound.get_mut(turn.saturating_add(at)) {
            *new = new.mul_add(faded, old * (1.0 - faded));
        }
    }
    drop(sound.drain(..turn));
    turn
}

/// Play a few milliseconds at the front of `sound` twice. Returns how many numbers.
fn play_twice(sound: &mut VecDeque<f32>, shape: Shape) -> usize {
    let Some(turn) = turn(sound, shape) else {
        return 0;
    };
    // Each one put in front moves the next to be put there to the same place.
    let last = turn.saturating_sub(1);
    for _ in 0..turn {
        let number = sound.get(last).copied().unwrap_or(0.0);
        sound.push_front(number);
    }
    // What followed the first time fades into the beginning again. `FADE_MS` is no longer than
    // a turn, so what is read here was not written here.
    for at in 0..shape.numbers(FADE_MS) {
        let faded = share(at, shape);
        let there = turn.saturating_add(at);
        let old = sound.get(there.saturating_add(turn)).copied().unwrap_or(0.0);
        if let Some(new) = sound.get_mut(there) {
            *new = new.mul_add(faded, old * (1.0 - faded));
        }
    }
    turn
}

/// How much of the later sound is heard at number `at` of a fade.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a few hundred frames"
)]
fn share(at: usize, shape: Shape) -> f32 {
    let frame = at.checked_div(shape.channels).unwrap_or(0);
    let frames = shape.numbers(FADE_MS).checked_div(shape.channels).unwrap_or(0);
    frame as f32 / frames.max(1) as f32
}

/// After how many numbers the front of `sound` repeats itself best, or `None` if too little
/// waits to tell.
fn turn(sound: &mut VecDeque<f32>, shape: Shape) -> Option<usize> {
    let fade = shape.numbers(FADE_MS);
    let longest = shape.numbers(LONGEST_MS);
    let sound = &*sound.make_contiguous();
    let front = sound.get(..fade)?;
    sound.get(..longest.checked_add(fade)?)?;
    let stride = shape.channels.saturating_mul(STEP).max(1);
    let likeness = |turn: usize| {
        let there = sound.get(turn..).unwrap_or_default();
        let pairs = front.iter().step_by(stride).zip(there.iter().step_by(stride));
        let (same, loud) = pairs.fold((0.0_f32, 1e-6_f32), |(same, loud), (a, b)| {
            (a.mul_add(*b, same), b.mul_add(*b, loud))
        });
        same / loud.sqrt()
    };
    // From the longest, which silence then takes.
    let turns = (shape.numbers(SHORTEST_MS)..=longest).rev().step_by(stride);
    let turns = turns.map(|turn| turn.saturating_sub(turn.checked_rem(shape.channels).unwrap_or(0)));
    turns
        .map(|turn| (turn, likeness(turn)))
        .reduce(|best, now| if now.1 > best.1 { now } else { best })
        .map(|(turn, _)| turn)
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::cast_precision_loss,
    clippy::unwrap_used
)]
mod tests {
    use super::*;

    const STEREO: Shape = Shape {
        channels: 2,
        per_ms: 96,
    };

    /// `ms` of a tone of `hz`, the right channel the left one turned over.
    fn tone(hz: f32, ms: usize) -> VecDeque<f32> {
        (0..ms * 48)
            .flat_map(|at| {
                let left = (std::f32::consts::TAU * hz * at as f32 / 48_000.0).sin();
                [left, -left]
            })
            .collect()
    }

    /// The largest jump from one frame to the next, and the channels are still each other's
    /// opposite.
    fn roughest(sound: &VecDeque<f32>) -> f32 {
        let frames: Vec<_> = sound.iter().copied().collect();
        let frames = frames.as_chunks::<2>().0;
        assert!(frames.iter().all(|[left, right]| (left + right).abs() < 1e-5));
        let jumps = frames.iter().zip(frames.iter().skip(1));
        jumps.map(|(a, b)| (a[0] - b[0]).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn a_change_is_a_whole_number_of_turns_of_the_voice_and_makes_no_click() {
        for hz in [90.0, 150.0, 240.0] {
            let whole = tone(hz, 100);
            let smooth = roughest(&whole);

            let mut shorter = whole.clone();
            let left_out = leave_out(&mut shorter, STEREO);
            assert!((480..=1440).contains(&left_out), "{left_out}");
            assert_eq!(shorter.len(), whole.len() - left_out);
            assert!(roughest(&shorter) < smooth * 1.2, "{hz}");

            let mut longer = whole.clone();
            let twice = play_twice(&mut longer, STEREO);
            assert!((480..=1440).contains(&twice), "{twice}");
            assert_eq!(longer.len(), whole.len() + twice);
            assert!(roughest(&longer) < smooth * 1.2, "{hz}");
            let (beginning, end) = (twice, longer.len() - twice - 480);
            assert!(longer.iter().take(beginning).eq(whole.iter().take(beginning)));
            assert!(longer.iter().rev().take(end).eq(whole.iter().rev().take(end)));
        }
    }

    #[test]
    fn too_little_sound_is_left_alone() {
        let mut short = tone(150.0, 19);
        assert_eq!((leave_out(&mut short, STEREO), play_twice(&mut short, STEREO)), (0, 0));
        assert_eq!(short, tone(150.0, 19));
    }

    /// Plays for `seconds` while packets of 20 ms come on time, with `asked` ms asked for, and
    /// returns how many ms wait right after a packet.
    fn settled(waiting: usize, asked: usize, seconds: usize) -> usize {
        let mut sound = tone(150.0, waiting);
        let mut keeper = DepthKeeper::default();
        for _ in 0..seconds * 50 {
            keeper.about_to_play(&mut sound, 1920, asked * 96, STEREO);
            drop(sound.drain(..1920.min(sound.len())));
            sound.extend(tone(150.0, 20));
            keeper.arrived(sound.len());
        }
        sound.len() / 96
    }

    #[test]
    fn the_depth_goes_where_it_is_asked_to() {
        for (from, to) in [(60, 200), (60, 90), (300, 60), (120, 60)] {
            let got = settled(from, to, 6);
            assert!((to - 15..=to + 30).contains(&got), "from {from} to {to}: {got}");
        }
    }

    #[test]
    fn a_depth_about_right_is_left_alone() {
        for waiting in [50, 60, 85] {
            assert_eq!(settled(waiting, 60, 5), waiting);
        }
    }

    #[test]
    fn a_microphone_that_sends_little_is_left_alone() {
        let mut keeper = DepthKeeper::default();
        let mut sound = tone(150.0, 300);
        for _ in 0..ENOUGH_PACKETS - 1 {
            keeper.arrived(sound.len());
        }
        keeper.about_to_play(&mut sound, 96 * WATCHED_MS, 5_760, STEREO);
        keeper.about_to_play(&mut sound, 96 * BETWEEN_MS, 5_760, STEREO);
        assert_eq!(sound, tone(150.0, 300));
    }
}
