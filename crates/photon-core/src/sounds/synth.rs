//! The sounds themselves, made from a few sine tones as the app starts.
//!
//! Synthesised rather than recorded, so there are no sound files to license or ship: each sound
//! is a short list of [`Note`]s rendered into samples once, about 600 KB in all.
//!
//! - Someone joins: two soft notes going up (G5 to C6).
//! - Someone leaves: the same two going down (C6 to G5).
//! - A mention: two brighter, bell-like notes (E6 then A6), so it stands out from call sounds.
//! - Someone the user calls is rung: one low, long tone, as a telephone gives.
//! - Someone calls: three warm notes going up (C5, E5, G5), twice.

use std::f32::consts::TAU;
use std::sync::Arc;

use photon_platform::sound::SoundClip;

use photon_api::sounds::BoardSound;
use photon_api::sounds::SoundId as Sound;

/// The rate every sound is made at: the output's usual rate, so it plays without resampling.
pub const SAMPLE_RATE: u32 = 48_000;

/// The loudest sample of any sound, leaving headroom under call audio.
pub const PEAK: f32 = 0.5;

/// Ramp at the very end, so the last sample is silence and the output does not click.
const FADE_OUT_S: f32 = 0.01;

/// One tone in a sound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Note {
    /// Pitch in Hz.
    pub freq: f32,
    /// When it starts, in seconds from the start of the sound.
    pub start: f32,
    /// How quickly it dies away: the time for it to fall to about a third, in seconds.
    pub decay: f32,
    /// Its loudness against the other notes, before the whole sound is scaled to [`PEAK`].
    pub gain: f32,
    /// How much of a bell-like overtone (2.76 times the pitch) it carries, 0 for none.
    pub shimmer: f32,
}

/// Seconds each sound lasts.
#[must_use]
pub const fn length(sound: Sound) -> f32 {
    match sound {
        Sound::Mute | Sound::Unmute => 0.25,
        Sound::CallJoin | Sound::CallLeave | Sound::ShareEnded | Sound::ClipSaved => 0.45,
        Sound::CallDropped => 0.8,
        Sound::Mention => 0.6,
        Sound::Ringback => 1.0,
        Sound::Ring => 1.6,
        Sound::Board(sound) => board_length(sound),
    }
}

const fn board_length(sound: BoardSound) -> f32 {
    match sound {
        BoardSound::RightAnswer => 0.9,
        BoardSound::Buzzer | BoardSound::AirHorn => 1.0,
        BoardSound::TaDa => 1.2,
        BoardSound::SadTrombone => 2.0,
        BoardSound::Suspense => 2.4,
        BoardSound::Own(_) => 0.0,
    }
}

const fn note(freq: f32, start: f32, decay: f32, shimmer: f32) -> Note {
    Note {
        freq,
        start,
        decay,
        gain: 1.0,
        shimmer,
    }
}

const C4: f32 = 261.63;
const G4: f32 = 392.00;
const C5: f32 = 523.25;
const E5: f32 = 659.26;
const G5: f32 = 783.99;
const C6: f32 = 1046.50;
const E6: f32 = 1318.51;
const A6: f32 = 1760.00;

/// The notes of `sound`.
#[must_use]
pub const fn notes(sound: Sound) -> &'static [Note] {
    const JOIN: [Note; 2] = [note(G5, 0.0, 0.09, 0.0), note(C6, 0.09, 0.12, 0.0)];
    const LEAVE: [Note; 2] = [note(C6, 0.0, 0.09, 0.0), note(G5, 0.09, 0.12, 0.0)];
    const DROPPED: [Note; 3] = [
        note(C5, 0.0, 0.12, 0.0),
        note(G4, 0.16, 0.12, 0.0),
        note(C4, 0.32, 0.18, 0.0),
    ];
    const SHARE_ENDED: [Note; 2] = [note(G5, 0.0, 0.09, 0.1), note(E5, 0.09, 0.12, 0.1)];
    const CLIP_SAVED: [Note; 2] = [note(C6, 0.0, 0.05, 0.2), note(E6, 0.07, 0.12, 0.2)];
    const MUTE: [Note; 2] = [note(E5, 0.0, 0.05, 0.0), note(C5, 0.06, 0.06, 0.0)];
    const UNMUTE: [Note; 2] = [note(C5, 0.0, 0.05, 0.0), note(E5, 0.06, 0.06, 0.0)];
    const MENTION: [Note; 2] = [note(E6, 0.0, 0.08, 0.25), note(A6, 0.08, 0.16, 0.25)];
    const RINGBACK: [Note; 2] = [note(C4, 0.0, 0.5, 0.0), note(G4, 0.0, 0.5, 0.0)];
    const RING: [Note; 6] = [
        note(C5, 0.0, 0.16, 0.1),
        note(E5, 0.14, 0.16, 0.1),
        note(G5, 0.28, 0.22, 0.1),
        note(C5, 0.7, 0.16, 0.1),
        note(E5, 0.84, 0.16, 0.1),
        note(G5, 0.98, 0.22, 0.1),
    ];
    match sound {
        Sound::CallJoin => &JOIN,
        Sound::CallLeave => &LEAVE,
        Sound::CallDropped => &DROPPED,
        Sound::ShareEnded => &SHARE_ENDED,
        Sound::ClipSaved => &CLIP_SAVED,
        Sound::Mute => &MUTE,
        Sound::Unmute => &UNMUTE,
        Sound::Mention => &MENTION,
        Sound::Ringback => &RINGBACK,
        Sound::Ring => &RING,
        Sound::Board(sound) => board(sound),
    }
}

/// The notes of a sound the user plays into a call.
const fn board(sound: BoardSound) -> &'static [Note] {
    const TA_DA: [Note; 5] = [
        note(G4, 0.0, 0.08, 0.1),
        note(C5, 0.16, 0.5, 0.1),
        note(E5, 0.16, 0.5, 0.1),
        note(G5, 0.16, 0.5, 0.1),
        note(C6, 0.16, 0.5, 0.1),
    ];
    const RIGHT: [Note; 2] = [note(E6, 0.0, 0.1, 0.3), note(C6, 0.12, 0.25, 0.3)];
    // Low notes a little apart beat against each other, which is the rasp.
    const BUZZER: [Note; 4] = [
        note(110.0, 0.0, 1.5, 0.6),
        note(117.0, 0.0, 1.5, 0.6),
        note(220.0, 0.0, 1.5, 0.6),
        note(331.0, 0.0, 1.5, 0.6),
    ];
    const TROMBONE: [Note; 8] = [
        note(293.66, 0.0, 0.3, 0.0),
        note(587.33, 0.0, 0.2, 0.0),
        note(277.18, 0.4, 0.3, 0.0),
        note(554.37, 0.4, 0.2, 0.0),
        note(C4, 0.8, 0.3, 0.0),
        note(C5, 0.8, 0.2, 0.0),
        note(246.94, 1.2, 0.5, 0.0),
        note(493.88, 1.2, 0.35, 0.0),
    ];
    const HORN: [Note; 5] = [
        note(466.16, 0.0, 0.05, 0.4),
        note(466.16, 0.14, 0.05, 0.4),
        note(466.16, 0.28, 0.9, 0.4),
        note(474.0, 0.28, 0.9, 0.4),
        note(698.46, 0.28, 0.9, 0.4),
    ];
    const SUSPENSE: [Note; 5] = [
        note(146.83, 0.0, 0.25, 0.2),
        note(146.83, 0.4, 0.25, 0.2),
        note(146.83, 0.8, 0.7, 0.2),
        note(207.65, 0.8, 0.7, 0.2),
        note(293.66, 0.8, 0.7, 0.2),
    ];
    match sound {
        BoardSound::TaDa => &TA_DA,
        BoardSound::RightAnswer => &RIGHT,
        BoardSound::Buzzer => &BUZZER,
        BoardSound::SadTrombone => &TROMBONE,
        BoardSound::AirHorn => &HORN,
        BoardSound::Suspense => &SUSPENSE,
        // The user's file is the sound; there is nothing built in to stand in for it.
        BoardSound::Own(_) => &[],
    }
}

/// `notes` as samples, `seconds` long, scaled so the loudest sample is [`PEAK`].
#[must_use]
pub fn render(notes: &[Note], seconds: f32) -> Vec<f32> {
    #[allow(clippy::as_conversions, clippy::cast_precision_loss)]
    let rate = SAMPLE_RATE as f32;
    #[allow(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    let len = (seconds.max(0.0) * rate) as usize;
    let mut out = vec![0.0_f32; len];
    // A few milliseconds of rise, so a note starts without a click.
    let attack = 0.004_f32;
    for note in notes {
        for (index, sample) in out.iter_mut().enumerate() {
            #[allow(clippy::as_conversions, clippy::cast_precision_loss)]
            let t = index as f32 / rate - note.start;
            if t < 0.0 {
                continue;
            }
            let rise = (t / attack).min(1.0);
            let envelope = rise * (-t / note.decay.max(1e-3)).exp();
            let tone = note.shimmer.mul_add(
                (TAU * note.freq * 2.76 * t).sin(),
                (TAU * note.freq * t).sin(),
            );
            *sample = (note.gain * envelope).mul_add(tone, *sample);
        }
    }
    #[allow(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    let fade = ((FADE_OUT_S * rate) as usize).min(len);
    for (step, sample) in out.iter_mut().rev().take(fade).enumerate() {
        #[allow(clippy::as_conversions, clippy::cast_precision_loss)]
        let scale = step as f32 / fade.max(1) as f32;
        *sample *= scale;
    }
    let loudest = out.iter().fold(0.0_f32, |max, s| max.max(s.abs()));
    if loudest > 0.0 {
        let scale = PEAK / loudest;
        for sample in &mut out {
            *sample *= scale;
        }
    }
    out
}

/// `sound`, ready to play.
#[must_use]
pub fn clip(sound: Sound) -> SoundClip {
    SoundClip {
        sample_rate: SAMPLE_RATE,
        samples: Arc::from(render(notes(sound), length(sound))),
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
mod tests {
    use super::*;

    /// The pitch of `samples`, from how often they cross zero.
    fn pitch(samples: &[f32]) -> f32 {
        let crossings = samples
            .windows(2)
            .filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0))
            .count();
        #[allow(clippy::as_conversions, clippy::cast_precision_loss)]
        let seconds = samples.len() as f32 / SAMPLE_RATE as f32;
        #[allow(clippy::as_conversions, clippy::cast_precision_loss)]
        let hz = crossings as f32 / 2.0 / seconds;
        hz
    }

    #[test]
    fn a_rendered_note_sounds_at_its_pitch() {
        let samples = render(&[note(440.0, 0.0, 10.0, 0.0)], 0.5);
        assert!((pitch(&samples) - 440.0).abs() < 5.0, "{}", pitch(&samples));
    }

    #[test]
    fn a_note_starts_when_it_says() {
        let samples = render(&[note(440.0, 0.1, 1.0, 0.0)], 0.3);
        assert!(samples[..4_800].iter().all(|s| *s == 0.0));
        assert!(samples[4_800..6_000].iter().any(|s| s.abs() > 0.1));
    }

    #[test]
    fn joining_goes_up_and_leaving_comes_down() {
        let join = notes(Sound::CallJoin);
        let leave = notes(Sound::CallLeave);
        assert!(join.windows(2).all(|pair| pair[1].freq > pair[0].freq));
        assert!(leave.windows(2).all(|pair| pair[1].freq < pair[0].freq));
    }

    #[test]
    fn unmuting_goes_up_and_what_ends_comes_down() {
        let steps = |sound| {
            let of = notes(sound);
            of.windows(2).map(|pair| pair[1].freq > pair[0].freq).collect::<Vec<_>>()
        };
        assert_eq!(steps(Sound::Unmute), [true]);
        assert_eq!(steps(Sound::Mute), [false]);
        assert_eq!(steps(Sound::ShareEnded), [false]);
        assert_eq!(steps(Sound::CallDropped), [false, false]);
    }

    #[test]
    fn a_mention_is_higher_and_brighter_than_call_sounds() {
        let lowest_mention = notes(Sound::Mention)
            .iter()
            .map(|n| n.freq)
            .fold(f32::MAX, f32::min);
        let highest_call = notes(Sound::CallJoin)
            .iter()
            .chain(notes(Sound::CallLeave))
            .map(|n| n.freq)
            .fold(0.0, f32::max);
        assert!(lowest_mention > highest_call);
        assert!(notes(Sound::Mention).iter().all(|n| n.shimmer > 0.0));
    }

    #[test]
    fn every_sound_is_short_peaks_at_the_limit_and_starts_and_ends_silent() {
        for sound in Sound::ALL.iter().copied() {
            let clip = clip(sound);
            assert_eq!(clip.sample_rate, SAMPLE_RATE);
            let seconds = clip.duration().as_secs_f32();
            // The ringtone repeats every few seconds, and a sound from the board is played to
            // be heard, so those may last longer than a cue.
            let longest = match sound {
                Sound::Board(_) => 2.5,
                Sound::Ring => 2.0,
                _ => 1.0,
            };
            assert!((0.2..=longest).contains(&seconds), "{sound:?}: {seconds}");
            let loudest = clip.samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
            assert!((loudest - PEAK).abs() < 1e-4, "{sound:?}: {loudest}");
            assert!(
                clip.samples[0].abs() < 1e-3,
                "{sound:?} clicks at the start"
            );
            assert!(
                clip.samples.last().is_some_and(|s| s.abs() < 1e-6),
                "{sound:?} clicks at the end"
            );
        }
    }

    #[test]
    fn an_empty_sound_renders_nothing() {
        assert!(render(&[], 0.0).is_empty());
        assert!(render(&[], 0.1).iter().all(|s| *s == 0.0));
    }
}
