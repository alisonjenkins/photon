//! Turning pictures that a phone recorded lying on their side.
//!
//! It is here, among what is optimised in development builds too: a turned 1080p picture takes
//! 2 ms then, and 45 ms otherwise, which is too slow to watch.

use photon_platform::video_player::Turn;
use photon_types::I420Frame;

/// How many rows are read, and columns written, before going on to the next. What a square of
/// these takes stays in the processor's nearest memory.
const SQUARE: usize = 32;

/// `picture` turned by `turn`.
#[must_use]
pub fn turned(picture: I420Frame, turn: Turn) -> I420Frame {
    if turn == Turn::None {
        return picture;
    }
    let (width, height) = (picture.width(), picture.height());
    let sideways = turn != Turn::Half;
    let (to_width, to_height) = if sideways { (height, width) } else { (width, height) };
    let plane = |data: &[u8], stride: usize, width: u32, height: u32| {
        turned_plane(data, stride, width, height, turn)
    };
    let (half_width, half_height) = (width.div_ceil(2), height.div_ceil(2));
    let made = I420Frame::from_planes(
        to_width,
        to_height,
        &plane(picture.y(), picture.y_stride(), width, height),
        &plane(picture.u(), picture.uv_stride(), half_width, half_height),
        &plane(picture.v(), picture.uv_stride(), half_width, half_height),
        0,
    );
    // Lying on its side is better than not there; the sizes above always fit, though.
    made.unwrap_or(picture)
}

fn turned_plane(data: &[u8], stride: usize, width: u32, height: u32, turn: Turn) -> Vec<u8> {
    let side = |side: u32| usize::try_from(side).unwrap_or(0);
    let (width, height) = (side(width), side(height));
    if stride == 0 || width == 0 || height == 0 {
        return Vec::new();
    }
    let rows = data.chunks(stride).take(height);
    let mut rows: Vec<&[u8]> = rows.map(|row| row.get(..width).unwrap_or(row)).collect();
    let last = width.saturating_sub(1);
    match turn {
        Turn::None => rows.concat(),
        Turn::Half => rows.iter().rev().flat_map(|row| row.iter().rev()).copied().collect(),
        Turn::Quarter => {
            rows.reverse();
            columns(&rows, width, |line| line)
        }
        Turn::ThreeQuarters => columns(&rows, width, |line| last.saturating_sub(line)),
    }
}

/// The columns of `rows` as rows, square by square. Row `line` is the column `of(line)`.
fn columns(rows: &[&[u8]], width: usize, of: impl Fn(usize) -> usize) -> Vec<u8> {
    let height = rows.len();
    let mut out = vec![0; width.saturating_mul(height)];
    let mut lines: Vec<_> = out.chunks_exact_mut(height).enumerate().collect();
    for lines in lines.chunks_mut(SQUARE) {
        for (at, rows) in (0..).step_by(SQUARE).zip(rows.chunks(SQUARE)) {
            for (line, out) in &mut *lines {
                let column = of(*line);
                for (to, row) in out.iter_mut().skip(at).zip(rows) {
                    *to = row.get(column).copied().unwrap_or_default();
                }
            }
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_turned_upright() {
        // 3x2, with an odd width whose colour planes are 2x1.
        let lying = || {
            I420Frame::from_planes(3, 2, &[1, 2, 3, 4, 5, 6], &[7, 8], &[9, 10], 0).expect("fits")
        };
        let seen = |turn| {
            let picture = turned(lying(), turn);
            let size = (picture.width(), picture.height());
            (size, picture.y().to_vec(), picture.u().to_vec())
        };
        assert_eq!(seen(Turn::None), ((3, 2), vec![1, 2, 3, 4, 5, 6], vec![7, 8]));
        assert_eq!(seen(Turn::Quarter), ((2, 3), vec![4, 1, 5, 2, 6, 3], vec![7, 8]));
        assert_eq!(seen(Turn::Half), ((3, 2), vec![6, 5, 4, 3, 2, 1], vec![8, 7]));
        assert_eq!(seen(Turn::ThreeQuarters), ((2, 3), vec![3, 6, 2, 5, 1, 4], vec![8, 7]));
    }

    #[test]
    fn a_picture_of_many_squares_turned_and_turned_back_is_the_same() {
        let (width, height) = (70_u32, 101_u32);
        let bytes = |many: u32| (0..many).map(|at| u8::try_from(at % 251).unwrap_or(0)).collect::<Vec<_>>();
        let colour = bytes(width.div_ceil(2) * height.div_ceil(2));
        let lying = I420Frame::from_planes(width, height, &bytes(width * height), &colour, &colour, 0);
        let lying = lying.expect("fits");
        let back = turned(turned(lying.clone(), Turn::Quarter), Turn::ThreeQuarters);
        assert!(back.y() == lying.y() && back.u() == lying.u());
        let half = turned(turned(lying.clone(), Turn::Quarter), Turn::Quarter);
        assert_eq!(half.y(), turned(lying, Turn::Half).y());
    }
}
