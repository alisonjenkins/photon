//! Push to talk: what the microphone sends while the key is up is silence.
//!
//! The capture and the track stay up, so talking starts within a frame; muting instead would
//! close the device and unpublish the track, which takes far too long for a key. To the
//! others, someone whose key is up is on but not speaking.

use std::time::Duration;

/// Samples each channel takes to go between silent and full, so a press does not click: 5 ms.
const RAMP: f32 = 240.0;

/// Opens and closes the microphone with the key, frame by frame.
#[derive(Debug, Clone, PartialEq)]
pub struct TalkGate {
    /// How much longer the microphone stays open with the key up.
    left: Duration,
    /// What the last sample was scaled by: 0 closed, 1 open.
    gain: f32,
}

impl Default for TalkGate {
    /// Open, as a microphone without push to talk is.
    fn default() -> Self {
        Self {
            left: Duration::ZERO,
            gain: 1.0,
        }
    }
}

impl TalkGate {
    /// Gate `interleaved`, `lasting` this long, in place. `release` is how long the microphone
    /// stays open after the key goes up; `None` leaves it always open.
    pub fn apply(
        &mut self,
        interleaved: &mut [f32],
        channels: usize,
        lasting: Duration,
        release: Option<Duration>,
        held: bool,
    ) {
        let open = match release {
            None => true,
            Some(release) if held => {
                self.left = release;
                true
            }
            Some(_) => {
                let open = !self.left.is_zero();
                self.left = self.left.saturating_sub(lasting);
                open
            }
        };
        let step = if open { 1.0 / RAMP } else { -1.0 / RAMP };
        if open && self.gain >= 1.0 {
            return;
        }
        for frame in interleaved.chunks_mut(channels.max(1)) {
            self.gain = (self.gain + step).clamp(0.0, 1.0);
            for sample in frame {
                *sample *= self.gain;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(20);
    const RELEASE: Option<Duration> = Some(Duration::from_millis(40));

    /// One 20 ms mono frame of full level through `gate`: its first and last samples.
    fn frame(gate: &mut TalkGate, release: Option<Duration>, held: bool) -> (f32, f32) {
        let mut samples = [1.0_f32; 960];
        gate.apply(&mut samples, 1, FRAME, release, held);
        (samples[0], samples[959])
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn without_push_to_talk_nothing_changes() {
        let mut gate = TalkGate::default();
        assert_eq!(frame(&mut gate, None, false), (1.0, 1.0));
        assert_eq!(frame(&mut gate, None, true), (1.0, 1.0));
    }

    #[test]
    fn it_is_silent_until_the_key_goes_down_and_opens_within_the_frame() {
        let mut gate = TalkGate::default();
        frame(&mut gate, RELEASE, false);
        assert_eq!(frame(&mut gate, RELEASE, false), (0.0, 0.0));
        let (first, last) = frame(&mut gate, RELEASE, true);
        assert!(near(first, 0.0), "fades in, no click: {first}");
        assert!(near(last, 1.0), "open by the frame's end: {last}");
    }

    #[test]
    fn it_stays_open_for_the_release_delay_then_fades_out() {
        let mut gate = TalkGate::default();
        frame(&mut gate, RELEASE, true);
        assert_eq!(frame(&mut gate, RELEASE, false), (1.0, 1.0));
        assert_eq!(frame(&mut gate, RELEASE, false), (1.0, 1.0));
        let (first, last) = frame(&mut gate, RELEASE, false);
        assert!(near(first, 1.0) && near(last, 0.0), "{first} {last}");
    }

    #[test]
    fn a_press_during_the_delay_starts_it_again() {
        let mut gate = TalkGate::default();
        frame(&mut gate, RELEASE, true);
        frame(&mut gate, RELEASE, false);
        frame(&mut gate, RELEASE, true);
        frame(&mut gate, RELEASE, false);
        assert_eq!(frame(&mut gate, RELEASE, false), (1.0, 1.0));
    }

    #[test]
    fn no_delay_closes_as_the_key_goes_up() {
        let mut gate = TalkGate::default();
        frame(&mut gate, Some(Duration::ZERO), true);
        assert!(near(frame(&mut gate, Some(Duration::ZERO), false).1, 0.0));
    }

    #[test]
    fn both_sides_of_a_stereo_frame_fade_together() {
        let mut gate = TalkGate::default();
        let mut samples = [1.0_f32; 1920];
        gate.apply(&mut samples, 2, FRAME, RELEASE, false);
        assert!(samples.chunks(2).all(|pair| match pair {
            [left, right] => near(*left, *right),
            _ => false,
        }));
        assert!(near(samples[1919], 0.0));
        assert!(samples[0] > 0.9);
    }

    #[test]
    fn turning_push_to_talk_off_opens_a_closed_microphone() {
        let mut gate = TalkGate::default();
        frame(&mut gate, RELEASE, false);
        assert!(near(frame(&mut gate, None, false).1, 1.0));
        assert_eq!(frame(&mut gate, None, false), (1.0, 1.0));
    }
}
