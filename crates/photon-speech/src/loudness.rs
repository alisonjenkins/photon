//! Tells speech from quiet, so that the model rests while nobody speaks.

/// Samples judged at a time: 20 ms.
const PIECE: usize = 320;
/// The power of the quietest speech that counts, about -50 dB of full. Photon sends voices
/// with the noise taken out, so quiet is far below this.
const SPEECH: f32 = 1e-5;
/// Loud pieces in a row that make speech: a click alone is shorter.
const STARTS: u32 = 3;

/// How long it has been quiet.
#[derive(Debug, Default)]
pub struct Loudness {
    power: f32,
    samples: usize,
    loud: u32,
    quiet: usize,
}

impl Loudness {
    /// Takes `sound`, and says whether speech was in it.
    pub fn take(&mut self, sound: &[f32]) -> bool {
        let mut speech = false;
        for sample in sound {
            self.power += sample * sample;
            self.samples = self.samples.saturating_add(1);
            if self.samples < PIECE {
                continue;
            }
            // PIECE as a real number.
            if self.power / 320.0 > SPEECH {
                self.loud = self.loud.saturating_add(1);
            } else {
                self.loud = 0;
            }
            if self.loud >= STARTS {
                speech = true;
                self.quiet = 0;
            } else {
                self.quiet = self.quiet.saturating_add(PIECE);
            }
            self.power = 0.0;
            self.samples = 0;
        }
        speech
    }

    /// Samples since speech was last heard.
    pub const fn quiet(&self) -> usize {
        self.quiet
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_is_speech_and_a_click_is_not() {
        let mut loudness = Loudness::default();
        assert!(!loudness.take(&[0.0; 3_200]));
        assert_eq!(loudness.quiet(), 3_200);
        assert!(!loudness.take(&[0.5; 400]));
        assert!(!loudness.take(&[0.0; 3_200]));
        assert!(loudness.take(&[0.01; 1_600]));
        assert_eq!(loudness.quiet(), 0);
    }
}
