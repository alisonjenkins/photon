//! Brightens the camera's picture in a dark room (backlog B20).
//!
//! Each picture's average brightness decides how much its shadows are lifted, along a curve
//! that keeps black black and white white. The amount follows the room over about a second,
//! so a passing shadow or a screen changing colour does not make the picture flicker. A
//! picture that is bright enough is not touched.

use photon_types::I420Frame;

/// Brightness as video carries it: black and white sit inside the byte's range.
const BLACK: u8 = 16;
const WHITE: u8 = 235;
/// Pictures brighter than this on average, 0 black to 1 white, are left alone.
const BRIGHT_ENOUGH: f32 = 0.4;
/// How far a dark picture is taken towards [`BRIGHT_ENOUGH`]; the rest keeps night looking
/// like night.
const REACH: f32 = 0.75;
/// The most the darkest shades are multiplied by, less one. More shows mostly camera noise.
const MOST: f32 = 3.0;
/// The most colours are strengthened by: a lifted picture looks washed out without it.
const MOST_COLOUR: f32 = 1.7;
/// A change of amount smaller than this is not worth new tables.
const STEP: f32 = 0.02;
/// How long the amount takes to follow most of the way to a new room, in seconds.
const FOLLOWS_IN: f32 = 0.7;
/// One picture sample in this many is measured, across and down.
const MEASURED: usize = 8;

/// Shades in, shades out.
type Table = [u8; 256];

/// The brightening of one camera, from picture to picture.
#[derive(Debug, Clone, PartialEq)]
pub struct LowLight {
    /// How much shadows are lifted: 0 not at all, up to [`MOST`].
    amount: Option<f32>,
    /// When the last picture was taken, in microseconds on its own clock.
    last_us: u64,
    /// The amount `luma` and `chroma` are made for.
    made_for: f32,
    luma: Table,
    chroma: Table,
}

impl Default for LowLight {
    fn default() -> Self {
        Self {
            amount: None,
            last_us: 0,
            made_for: 0.0,
            luma: table(|shade| shade),
            chroma: table(|shade| shade),
        }
    }
}

impl LowLight {
    /// Brighten `frame` in place, as much as it and the ones before it call for.
    pub fn apply(&mut self, frame: &mut I420Frame) {
        let wanted = amount_for(brightness(frame));
        let taken = frame.timestamp_us();
        let amount = self.amount.map_or(wanted, |amount| {
            let since = seconds(taken.saturating_sub(self.last_us));
            (wanted - amount).mul_add(since / (since + FOLLOWS_IN), amount)
        });
        self.amount = Some(amount);
        self.last_us = taken;
        if amount < STEP {
            return;
        }
        if (amount - self.made_for).abs() >= STEP {
            self.make_tables(amount);
        }
        let (y, u, v) = frame.planes_mut();
        put_through(&self.luma, y);
        put_through(&self.chroma, u);
        put_through(&self.chroma, v);
    }

    fn make_tables(&mut self, amount: f32) {
        self.made_for = amount;
        let range = f32::from(WHITE) - f32::from(BLACK);
        self.luma = table(|shade| {
            if shade <= f32::from(BLACK) || shade >= f32::from(WHITE) {
                return shade;
            }
            let lifted = lift((shade - f32::from(BLACK)) / range, amount);
            lifted.mul_add(range, f32::from(BLACK))
        });
        let colour = (MOST_COLOUR - 1.0).mul_add(amount / MOST, 1.0);
        self.chroma = table(|shade| (shade - 128.0).mul_add(colour, 128.0));
    }
}

/// The curve: `shade`, 0 to 1, with its shadows lifted by `amount`. Steepest at black, where
/// it multiplies by `amount + 1`, and flat enough at white never to reach past it.
fn lift(shade: f32, amount: f32) -> f32 {
    (amount + 1.0) * shade / amount.mul_add(shade, 1.0)
}

/// The amount that takes a picture of average `brightness` most of the way to bright enough.
fn amount_for(brightness: f32) -> f32 {
    if brightness >= BRIGHT_ENOUGH {
        return 0.0;
    }
    let target = (BRIGHT_ENOUGH - brightness).mul_add(REACH, brightness);
    // `lift` solved for the amount that takes `brightness` to `target`. A black picture has
    // none, and asks for the most.
    let amount = (target - brightness) / (brightness * (1.0 - target)).max(f32::EPSILON);
    amount.clamp(0.0, MOST)
}

/// The average brightness of `frame`, 0 black to 1 white, from a sample of its shades.
fn brightness(frame: &I420Frame) -> f32 {
    let width = usize::try_from(frame.width()).unwrap_or_default();
    let (mut sum, mut count) = (0_u64, 0_u64);
    for row in frame.y().chunks(frame.y_stride().max(1)).step_by(MEASURED) {
        for shade in row.iter().take(width).step_by(MEASURED) {
            sum = sum.saturating_add(u64::from(*shade));
            count = count.saturating_add(1);
        }
    }
    let mean = sum.checked_div(count).unwrap_or_default();
    let mean = f32::from(u8::try_from(mean).unwrap_or(u8::MAX));
    let range = f32::from(WHITE) - f32::from(BLACK);
    ((mean - f32::from(BLACK)) / range).clamp(0.0, 1.0)
}

fn table(shade: impl Fn(f32) -> f32) -> Table {
    let mut table = [0; 256];
    for (from, to) in (0..=u8::MAX).zip(table.iter_mut()) {
        *to = to_shade(shade(f32::from(from)));
    }
    table
}

fn put_through(table: &Table, plane: &mut [u8]) {
    for shade in plane {
        *shade = table.get(usize::from(*shade)).copied().unwrap_or(*shade);
    }
}

#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to a byte first"
)]
const fn to_shade(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

/// `micros` in seconds, at most a minute: longer is a camera that was off.
fn seconds(micros: u64) -> f32 {
    let millis = u16::try_from((micros / 1000).min(60_000)).unwrap_or(60_000);
    f32::from(millis) / 1000.0
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    /// A picture whose left half has the shade `dark` and whose right half `light`, reddish.
    fn picture(dark: u8, light: u8, at_us: u64) -> I420Frame {
        let y: Vec<u8> = (0..32 * 16)
            .map(|at| if at % 32 < 16 { dark } else { light })
            .collect();
        I420Frame::from_planes(32, 16, &y, &[118; 16 * 8], &[148; 16 * 8], at_us).unwrap()
    }

    fn shades(frame: &I420Frame) -> (u8, u8) {
        (*frame.y().first().unwrap(), *frame.y().get(31).unwrap())
    }

    #[test]
    fn a_dark_picture_is_brightened_and_its_colours_kept() {
        let mut frame = picture(30, 70, 0);
        LowLight::default().apply(&mut frame);
        let (dark, light) = shades(&frame);
        assert!(dark > 40 && light > 105, "{dark} and {light}");
        assert!(dark < light);
        let (u, v) = (*frame.u().first().unwrap(), *frame.v().first().unwrap());
        assert!(u < 118 && v > 148, "stronger, not greyer: {u} and {v}");
    }

    #[test]
    fn a_bright_picture_is_left_alone() {
        let mut frame = picture(90, 200, 0);
        let before = frame.clone();
        LowLight::default().apply(&mut frame);
        assert_eq!(frame.y(), before.y());
        assert_eq!((frame.u(), frame.v()), (before.u(), before.v()));
    }

    #[test]
    fn black_stays_black_and_white_stays_white() {
        let mut low = LowLight::default();
        low.make_tables(MOST);
        for kept in [0, BLACK, WHITE, 255] {
            assert_eq!(low.luma.get(usize::from(kept)), Some(&kept));
        }
        assert!(low.luma.is_sorted(), "no shade passes a lighter one");
        assert_eq!(low.chroma.get(128), Some(&128), "grey stays grey");
    }

    #[test]
    fn a_black_picture_asks_for_the_most_and_no_more() {
        assert!((amount_for(0.0) - MOST).abs() < 0.001);
        assert!(amount_for(BRIGHT_ENOUGH) < 0.001);
        // Just under the line it starts from nothing, so the picture does not jump there.
        assert!(amount_for(BRIGHT_ENOUGH - 0.01) < 0.05);
    }

    #[test]
    fn the_amount_follows_a_room_that_changes_rather_than_jumping() {
        let mut low = LowLight::default();
        low.apply(&mut picture(100, 180, 0));
        assert!(low.amount.unwrap() < STEP);
        let mut first = picture(30, 70, 33_000);
        low.apply(&mut first);
        let (just_dark, _) = shades(&first);
        assert!(just_dark < 34, "one dark picture moves it a little: {just_dark}");
        for picture_number in 2..120 {
            low.apply(&mut picture(30, 70, picture_number * 33_000));
        }
        let mut settled = picture(30, 70, 120 * 33_000);
        low.apply(&mut settled);
        let mut at_once = picture(30, 70, 0);
        LowLight::default().apply(&mut at_once);
        assert!(shades(&settled).0.abs_diff(shades(&at_once).0) <= 2);
    }
}
