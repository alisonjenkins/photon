//! Plays a stereo track from a place between the speakers.

/// How much of the far speaker's sound is taken away at the very edge. Not all of it: a voice
/// in one ear only is tiring, and lost to someone with one earphone in.
const DEPTH: f32 = 0.75;

/// One track's place. It moves over one frame rather than at once, so a move does not click.
#[derive(Debug, Default)]
pub struct Panner {
    /// Left and right gain at the end of the last frame.
    last: Option<(f32, f32)>,
}

impl Panner {
    /// Move `interleaved`, one frame in stereo, to `place`: -1 is the far left, 0 the middle
    /// and 1 the far right. The near side stays as it is, so nothing gets louder.
    pub fn apply(&mut self, interleaved: &mut [f32], place: f32) {
        let to = gains(place);
        let from = self.last.replace(to).unwrap_or(to);
        if from == (1.0, 1.0) && to == (1.0, 1.0) {
            return;
        }
        let pairs = u16::try_from(interleaved.len().div_euclid(2)).unwrap_or(u16::MAX);
        let step = f32::from(pairs.max(1)).recip();
        let mut way = 0.0_f32;
        for pair in interleaved.chunks_exact_mut(2) {
            way = (way + step).min(1.0);
            if let [left, right] = pair {
                *left *= (to.0 - from.0).mul_add(way, from.0);
                *right *= (to.1 - from.1).mul_add(way, from.1);
            }
        }
    }
}

/// The left and right gain at `place`.
fn gains(place: f32) -> (f32, f32) {
    let left = DEPTH.mul_add(-place.clamp(0.0, 1.0), 1.0);
    let right = DEPTH.mul_add(place.clamp(-1.0, 0.0), 1.0);
    (left, right)
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::float_cmp)]
mod tests {
    use super::*;

    fn frame() -> Vec<f32> {
        vec![0.5; 1_920]
    }

    /// The last sample of each side after `place`.
    fn end(panner: &mut Panner, place: f32) -> (f32, f32) {
        let mut data = frame();
        panner.apply(&mut data, place);
        let mut last = data.iter().rev();
        let right = *last.next().expect("a right sample");
        (*last.next().expect("a left sample"), right)
    }

    fn near(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 1.0e-3 && (a.1 - b.1).abs() < 1.0e-3
    }

    #[test]
    fn the_middle_leaves_a_track_as_it_is() {
        let mut data = frame();
        Panner::default().apply(&mut data, 0.0);
        assert_eq!(data, frame());
    }

    #[test]
    fn a_side_quietens_the_other_and_keeps_both() {
        assert!(near(end(&mut Panner::default(), -1.0), (0.5, 0.125)));
        assert!(near(end(&mut Panner::default(), 1.0), (0.125, 0.5)));
        let (left, right) = end(&mut Panner::default(), 0.5);
        assert!(left < right && left > 0.125);
    }

    #[test]
    fn a_move_is_gradual_and_ends_where_it_should() {
        let mut panner = Panner::default();
        end(&mut panner, -1.0);
        let mut data = frame();
        panner.apply(&mut data, 1.0);
        let jumps = data
            .chunks_exact(2)
            .zip(data.chunks_exact(2).skip(1))
            .filter_map(|(a, b)| Some((a.first()? - b.first()?).abs()))
            .fold(0.0_f32, f32::max);
        assert!(jumps < 0.001, "{jumps}");
        assert!(near(end(&mut panner, 1.0), (0.125, 0.5)));
        end(&mut panner, 0.0);
        let mut still = frame();
        panner.apply(&mut still, 0.0);
        assert_eq!(still, frame(), "back in the middle it is untouched");
    }

    #[test]
    fn an_empty_frame_is_harmless() {
        Panner::default().apply(&mut [], 1.0);
    }
}
