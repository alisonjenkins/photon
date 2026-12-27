//! [`QuietMic`]: sends next to nothing while the microphone is silent.
//!
//! The gate and push to talk leave exact silence between phrases, and it went out like speech:
//! 50 packets a second, each encoded and encrypted here and decrypted and decoded by everyone
//! else in the call. Once the silence has lasted [`SENT_WHOLE`], a one-byte packet goes out
//! instead, which is how Opus itself says that nothing is being sent (RFC 6716, section 3.1:
//! a frame of no bytes is discontinuous transmission), and then only one every [`REMIND`].
//!
//! Only exact silence counts. Quiet sound, such as the hiss of a room with the gate off, is
//! sent as it is: leaving that out would have to be covered by made-up noise at the far end.

use photon_types::PlaintextMedia;

/// Frames of silence still sent whole, 200 ms, so that the encoder and every decoder have
/// settled on silence before they are left alone.
const SENT_WHOLE: u32 = 10;

/// One frame in this many says that the silence goes on, every 400 ms as libopus does. It
/// shows the server and the listeners that the microphone is still there.
const REMIND: u32 = 20;

/// The bits of an Opus packet's first byte that say how many frames it holds; none of them set
/// is one frame.
const FRAME_COUNT_BITS: u8 = 0b11;

/// What to do with one 20 ms frame.
#[derive(Debug)]
pub enum MicFrame {
    /// Encode it and send that.
    Encode,
    /// Send this instead.
    Silence(PlaintextMedia),
    /// Send nothing.
    Nothing,
}

/// How long one microphone track has been silent.
#[derive(Debug, Default)]
pub struct QuietMic {
    /// Silent frames in a row.
    silent: u32,
    /// The first byte of the packet encoded last: the mode and length that a packet of no
    /// frames must name too.
    header: Option<u8>,
}

impl QuietMic {
    /// What to do with the frame of `samples`, as it would be encoded.
    pub fn next(&mut self, samples: &[f32]) -> MicFrame {
        if samples.iter().any(|sample| *sample != 0.0) {
            self.silent = 0;
            return MicFrame::Encode;
        }
        let before = self.silent;
        self.silent = before.saturating_add(1);
        let Some(resting) = before.checked_sub(SENT_WHOLE) else {
            return MicFrame::Encode;
        };
        let Some(header) = self.header else {
            return MicFrame::Encode;
        };
        if resting.is_multiple_of(REMIND) {
            let packet = vec![header & !FRAME_COUNT_BITS];
            MicFrame::Silence(PlaintextMedia::from_encoder(packet))
        } else {
            MicFrame::Nothing
        }
    }

    /// `packet` was encoded.
    pub fn encoded(&mut self, packet: &PlaintextMedia) {
        self.header = packet.as_bytes().first().copied();
    }
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    const SILENCE: [f32; 960] = [0.0; 960];

    fn encoded() -> PlaintextMedia {
        PlaintextMedia::from_encoder(vec![0b0111_1011, 1, 2, 3])
    }

    /// What `frames` frames of silence turn into: `E`ncoded, `S`ilence packet or nothing (`.`).
    fn silence(mic: &mut QuietMic, frames: usize) -> String {
        (0..frames)
            .map(|_| match mic.next(&SILENCE) {
                MicFrame::Encode => {
                    mic.encoded(&encoded());
                    'E'
                }
                MicFrame::Silence(_) => 'S',
                MicFrame::Nothing => '.',
            })
            .collect()
    }

    #[test]
    fn a_pause_is_sent_whole_and_then_only_named_now_and_then() {
        let mut mic = QuietMic::default();
        let nothing = ".".repeat(19);
        assert_eq!(
            silence(&mut mic, 51),
            format!("EEEEEEEEEES{nothing}S{nothing}S")
        );
    }

    #[test]
    fn the_first_sound_is_encoded_and_the_next_pause_starts_over() {
        let mut mic = QuietMic::default();
        silence(&mut mic, 35);
        let mut sound = SILENCE;
        sound[959] = f32::MIN_POSITIVE;
        assert!(matches!(mic.next(&sound), MicFrame::Encode));
        assert_eq!(silence(&mut mic, 12), "EEEEEEEEEES.");
    }

    #[test]
    fn the_silence_packet_is_one_frame_of_the_same_mode_and_no_bytes() {
        let mut mic = QuietMic::default();
        silence(&mut mic, 10);
        let MicFrame::Silence(packet) = mic.next(&SILENCE) else {
            panic!("the eleventh silent frame is not a silence packet");
        };
        assert_eq!(packet.as_bytes(), [0b0111_1000]);
    }

    #[test]
    fn silence_is_encoded_until_a_packet_shows_the_mode() {
        let mut mic = QuietMic::default();
        for _ in 0..40 {
            assert!(matches!(mic.next(&SILENCE), MicFrame::Encode));
        }
    }
}
