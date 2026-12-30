//! Folding interleaved audio to fewer channels. Pure sample arithmetic, shared by the
//! capture code and the call pipeline, so a crate that cannot link the audio backends can
//! still mix.

#[must_use]
pub fn downmix_to_mono(interleaved: &[f32], channels: u16) -> Vec<f32> {
    let ch = usize::from(channels);
    if ch <= 1 {
        return interleaved.to_vec();
    }
    // Channel counts are tiny (1..=32 in practice) and f32 represents every integer up to
    // 2^24 exactly, so this is lossless; `f32::from(u16)` would be exact but `ch` is a
    // usize by this point and `u16::try_from` cannot fail for a value we just widened.
    let divisor = f32::from(channels.max(1));
    interleaved
        .chunks_exact(ch)
        .map(|frame| frame.iter().sum::<f32>() / divisor)
        .collect()
}

/// How loud a centre, rear or side speaker is in the stereo mix: -3 dB, as ITU-R BS.775 does.
const SURROUND_GAIN: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// (left, right) gain of each channel, in `PipeWire`'s default order for that count.
const STEREO: [(f32, f32); 2] = [(1.0, 0.0), (0.0, 1.0)];
/// FL FR RL RR.
const QUAD: [(f32, f32); 4] = [
    (1.0, 0.0),
    (0.0, 1.0),
    (SURROUND_GAIN, 0.0),
    (0.0, SURROUND_GAIN),
];
/// FL FR FC LFE RL RR. The LFE is left out: speakers that can play it get it from the mains.
const SURROUND_51: [(f32, f32); 6] = [
    (1.0, 0.0),
    (0.0, 1.0),
    (SURROUND_GAIN, SURROUND_GAIN),
    (0.0, 0.0),
    (SURROUND_GAIN, 0.0),
    (0.0, SURROUND_GAIN),
];
/// FL FR FC LFE RL RR SL SR.
const SURROUND_71: [(f32, f32); 8] = [
    (1.0, 0.0),
    (0.0, 1.0),
    (SURROUND_GAIN, SURROUND_GAIN),
    (0.0, 0.0),
    (SURROUND_GAIN, 0.0),
    (0.0, SURROUND_GAIN),
    (SURROUND_GAIN, 0.0),
    (0.0, SURROUND_GAIN),
];

/// Folds 2, 4 (quad), 6 (5.1) or 8 (7.1) interleaved channels to stereo, keeping each
/// speaker on its side. `None` for any other count: its channel order is not known, so a
/// side could be swapped.
///
/// The mix is scaled so that every speaker at full scale is full scale, never over it.
#[must_use]
pub fn downmix_to_stereo(interleaved: &[f32], channels: u16) -> Option<Vec<f32>> {
    let gains: &[(f32, f32)] = match channels {
        2 => &STEREO,
        4 => &QUAD,
        6 => &SURROUND_51,
        8 => &SURROUND_71,
        _ => return None,
    };
    if channels == 2 {
        return Some(
            interleaved
                .as_chunks::<2>()
                .0
                .iter()
                .flatten()
                .copied()
                .collect(),
        );
    }
    let headroom = gains.iter().map(|(left, _)| left).sum::<f32>();
    Some(
        interleaved
            .chunks_exact(gains.len())
            .flat_map(|frame| {
                let (left, right) = frame.iter().zip(gains).fold(
                    (0.0_f32, 0.0_f32),
                    |(left, right), (sample, (to_left, to_right))| {
                        (
                            sample.mul_add(*to_left, left),
                            sample.mul_add(*to_right, right),
                        )
                    },
                );
                [
                    (left / headroom).clamp(-1.0, 1.0),
                    (right / headroom).clamp(-1.0, 1.0),
                ]
            })
            .collect(),
    )
}

#[cfg(test)]
mod mono_tests {
    use super::downmix_to_mono;

    #[test]
    fn averages_the_channels_of_each_frame() {
        // Two frames of stereo: (1.0, 0.0) and (0.5, -0.5).
        let out = downmix_to_mono(&[1.0, 0.0, 0.5, -0.5], 2);
        assert_eq!(out, vec![0.5, 0.0]);
    }

    #[test]
    fn leaves_mono_input_untouched() {
        let mono = [0.25f32, -0.75, 1.0];
        assert_eq!(downmix_to_mono(&mono, 1), mono.to_vec());
        assert_eq!(downmix_to_mono(&mono, 0), mono.to_vec());
    }

    #[test]
    fn handles_more_than_two_channels() {
        let out = downmix_to_mono(&[1.0, 1.0, 1.0, 1.0], 4);
        assert_eq!(out, vec![1.0]);
    }

    #[test]
    fn drops_a_trailing_partial_frame_rather_than_emitting_a_wrong_sample() {
        // A partial frame averaged over the full channel count would be attenuated, which
        // is an audible click rather than an honest omission.
        let out = downmix_to_mono(&[1.0, 1.0, 1.0], 2);
        assert_eq!(out, vec![1.0]);
    }

    #[test]
    fn output_length_is_the_input_divided_by_the_channel_count() {
        let input = vec![0.1f32; 960 * 2];
        assert_eq!(downmix_to_mono(&input, 2).len(), 960);
    }

    #[test]
    fn a_full_scale_signal_cannot_clip() {
        let out = downmix_to_mono(&[1.0, 1.0, -1.0, -1.0], 2);
        assert!(out.iter().all(|s| (-1.0..=1.0).contains(s)), "{out:?}");
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod stereo_tests {
    use super::downmix_to_stereo;

    // PipeWire's default channel orders.
    const SURROUND_51: [&str; 6] = ["FL", "FR", "FC", "LFE", "RL", "RR"];
    const SURROUND_71: [&str; 8] = ["FL", "FR", "FC", "LFE", "RL", "RR", "SL", "SR"];

    /// One frame with `level` on the channel named `name` and silence elsewhere.
    fn only(layout: &[&str], name: &str, level: f32) -> Vec<f32> {
        layout
            .iter()
            .map(|channel| if *channel == name { level } else { 0.0 })
            .collect()
    }

    fn stereo_of(layout: &[&str], name: &str) -> (f32, f32) {
        let channels = u16::try_from(layout.len()).unwrap_or(u16::MAX);
        let out = downmix_to_stereo(&only(layout, name, 1.0), channels).unwrap_or_default();
        assert_eq!(out.len(), 2, "one stereo frame from {name}");
        (out[0], out[1])
    }

    #[test]
    fn stereo_passes_through_untouched() {
        let input = [0.5, -0.25, 0.1, 0.2];
        assert_eq!(downmix_to_stereo(&input, 2), Some(input.to_vec()));
    }

    #[test]
    fn each_left_speaker_lands_on_the_left_only() {
        for name in ["FL", "RL", "SL"] {
            let (left, right) = stereo_of(&SURROUND_71, name);
            assert!(left > 0.0 && right == 0.0, "{name}: ({left}, {right})");
        }
        for name in ["FL", "RL"] {
            let (left, right) = stereo_of(&SURROUND_51, name);
            assert!(left > 0.0 && right == 0.0, "5.1 {name}: ({left}, {right})");
        }
    }

    #[test]
    fn each_right_speaker_lands_on_the_right_only() {
        for name in ["FR", "RR", "SR"] {
            let (left, right) = stereo_of(&SURROUND_71, name);
            assert!(right > 0.0 && left == 0.0, "{name}: ({left}, {right})");
        }
    }

    #[test]
    fn the_centre_is_shared_equally_and_sits_below_the_fronts() {
        let (left, right) = stereo_of(&SURROUND_71, "FC");
        let (front, _) = stereo_of(&SURROUND_71, "FL");
        assert!(left > 0.0 && (left - right).abs() < f32::EPSILON);
        assert!(left < front, "centre {left} vs front {front}");
    }

    #[test]
    fn the_lfe_is_left_out() {
        assert_eq!(stereo_of(&SURROUND_51, "LFE"), (0.0, 0.0));
        assert_eq!(stereo_of(&SURROUND_71, "LFE"), (0.0, 0.0));
    }

    #[test]
    fn every_speaker_at_full_scale_cannot_clip() {
        for channels in [4_u16, 6, 8] {
            let loud = vec![1.0; usize::from(channels) * 3];
            let out = downmix_to_stereo(&loud, channels).unwrap_or_default();
            assert_eq!(out.len(), 6, "{channels} channels");
            assert!(out.iter().all(|s| (-1.0..=1.0).contains(s)), "{out:?}");
        }
    }

    #[test]
    fn quad_keeps_its_rears_on_their_sides() {
        let quad = ["FL", "FR", "RL", "RR"];
        assert!(stereo_of(&quad, "RL").1.abs() < f32::EPSILON);
        assert!(stereo_of(&quad, "RR").0.abs() < f32::EPSILON);
    }

    #[test]
    fn a_layout_without_a_known_order_is_refused() {
        for channels in [0_u16, 1, 3, 5, 7, 9] {
            let input = vec![0.5; usize::from(channels.max(1)) * 2];
            assert_eq!(downmix_to_stereo(&input, channels), None, "{channels}");
        }
    }

    #[test]
    fn a_trailing_partial_frame_is_dropped() {
        let out = downmix_to_stereo(&[0.5; 8 + 3], 8).unwrap_or_default();
        assert_eq!(out.len(), 2);
    }
}
