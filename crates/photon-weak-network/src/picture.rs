//! What the clients' cameras show: a moving pattern with the time it was taken written on it.

use std::time::Duration;

use photon_types::I420Frame;

const WIDTH: usize = 1280;
const HEIGHT: usize = 720;
/// The time is written as a row of this many black or white squares along the top.
const SQUARES: usize = 32;
const TIME_BITS: u32 = 24;

/// Draws the pictures of one camera.
#[derive(Debug)]
pub struct Painter {
    /// Twice as wide as a picture, which shows a part that moves along it.
    pattern: Vec<u8>,
}

impl Painter {
    pub fn new() -> Self {
        // Patches with soft edges and some grain: as hard to compress as a room, not as noise.
        let pattern = (0..WIDTH * 2 * HEIGHT)
            .map(|at| {
                let (x, y) = (at % (WIDTH * 2), at / (WIDTH * 2));
                let turn = std::f64::consts::TAU / (WIDTH * 2) as f64;
                let across = (x as f64 * turn * 24.0).sin() * (y as f64 * 0.031).cos();
                let fine = (x as f64 * turn * 160.0 + y as f64 * 0.21).sin();
                let grain = (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)) >> 7 & 15;
                (110.0 + 60.0 * across + 20.0 * fine + grain as f64) as u8
            })
            .collect();
        Self { pattern }
    }

    /// The picture taken at `at`.
    pub fn picture(&self, at: Duration) -> Option<I420Frame> {
        let ms = at.as_millis() as u32 & ((1 << TIME_BITS) - 1);
        let shift = (ms as usize / 8) % WIDTH;
        let mut luma: Vec<u8> = self
            .pattern
            .as_chunks::<{ WIDTH * 2 }>()
            .0
            .iter()
            .flat_map(|row| &row[shift..shift + WIDTH])
            .copied()
            .collect();
        let square = WIDTH / SQUARES;
        let written = ms | check(ms) << TIME_BITS;
        for row in luma.as_chunks_mut::<WIDTH>().0.iter_mut().take(square) {
            for (bit, part) in row.chunks_exact_mut(square).enumerate() {
                part.fill(if written >> bit & 1 == 1 { 230 } else { 20 });
            }
        }
        let chroma = vec![128; WIDTH * HEIGHT / 4];
        I420Frame::from_planes(WIDTH as u32, HEIGHT as u32, &luma, &chroma, &chroma, 0)
    }
}

const fn check(ms: u32) -> u32 {
    (ms.wrapping_mul(0x9E37_79B1) >> 24) & 0xff
}

/// When the picture with this luma plane was taken, if that can still be read.
pub fn taken_at(luma: &[u8], width: usize, stride: usize) -> Option<Duration> {
    let square = width / SQUARES;
    let mut written = 0_u32;
    for bit in 0..SQUARES {
        // The middle of the square, clear of its blurred edges.
        let (mut sum, mut count) = (0_u32, 0_u32);
        for y in square / 3..(square * 2).div_ceil(3) {
            for x in square / 3..(square * 2).div_ceil(3) {
                sum += u32::from(*luma.get(y * stride + bit * square + x)?);
                count += 1;
            }
        }
        if sum > 125 * count {
            written |= 1 << bit;
        }
    }
    let ms = written & ((1 << TIME_BITS) - 1);
    (written >> TIME_BITS == check(ms)).then(|| Duration::from_millis(u64::from(ms)))
}

/// A picture that was shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    pub at: Duration,
    pub taken: Option<Duration>,
    pub width: u32,
}

/// How a camera was seen for a while.
#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Sight {
    pub pictures_per_second: f64,
    pub longest_freeze_ms: u64,
    /// From the camera to the screen.
    pub delay_ms: Option<u64>,
    /// How wide most of the pictures were.
    pub width: Option<u32>,
}

/// How the camera was seen from `from` to `to`.
pub fn sight(shown: &[Shown], from: Duration, to: Duration) -> Sight {
    let shown: Vec<&Shown> = shown
        .iter()
        .filter(|shown| (from..to).contains(&shown.at))
        .collect();
    let mut last = from;
    let mut freeze = Duration::ZERO;
    for at in shown.iter().map(|shown| shown.at).chain([to]) {
        freeze = freeze.max(at.saturating_sub(last));
        last = at;
    }
    let mut delays: Vec<u64> = shown
        .iter()
        .filter_map(|shown| Some(shown.at.checked_sub(shown.taken?)?.as_millis() as u64))
        .collect();
    delays.sort_unstable();
    let mut widths: Vec<u32> = shown.iter().map(|shown| shown.width).collect();
    widths.sort_unstable();
    Sight {
        pictures_per_second: shown.len() as f64 / (to - from).as_secs_f64(),
        longest_freeze_ms: freeze.as_millis() as u64,
        delay_ms: crate::voice::share_of(&delays, 0.5),
        width: crate::voice::share_of(&widths, 0.5),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn the_time_is_read_back_at_every_size_the_call_sends() {
        let painter = Painter::new();
        for at in [0, 1, 4_711, 123_456, 16_000_000] {
            let picture = painter.picture(ms(at)).expect("a picture");
            for part in [1, 2, 4] {
                let (width, height) = (WIDTH / part, HEIGHT / part);
                let small: Vec<u8> = (0..width * height)
                    .map(|n| {
                        picture.y()[(n / width) * part * picture.y_stride() + (n % width) * part]
                    })
                    .collect();
                assert_eq!(taken_at(&small, width, width), Some(ms(at)), "1/{part}");
            }
        }
    }

    #[test]
    fn a_picture_with_no_time_on_it_has_none() {
        assert_eq!(taken_at(&vec![200; 320 * 180], 320, 320), None);
        assert_eq!(taken_at(&[], 320, 320), None);
    }

    #[test]
    fn a_freeze_counts_up_to_the_end() {
        let shown: Vec<Shown> = (0..30)
            .map(|n| Shown {
                at: ms(1000 + n * 33),
                taken: Some(ms(900 + n * 33)),
                width: 1280,
            })
            .collect();
        let sight = sight(&shown, ms(1000), ms(3000));
        assert_eq!(sight.longest_freeze_ms, 2000 - 29 * 33);
        assert_eq!(sight.delay_ms, Some(100));
        assert_eq!(sight.width, Some(1280));
        assert!((sight.pictures_per_second - 15.0).abs() < 0.01);
    }
}
