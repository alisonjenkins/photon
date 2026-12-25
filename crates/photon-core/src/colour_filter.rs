//! Changes the colours of the camera's picture (backlog B26).
//!
//! Every byte of a plane goes through a table of 256, so a picture costs one pass over it
//! whatever the filter, and a filter that leaves the shades alone does not touch their plane.

use photon_api::camera_effects::CameraFilter;
use photon_types::I420Frame;

/// The new value of each byte of a plane.
type Table = [u8; 256];

/// The middle of the U and V planes: no colour.
const GREY: u8 = 128;

/// One filter, ready to put on pictures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColourFilter {
    y: Option<Box<Table>>,
    u: Box<Table>,
    v: Box<Table>,
}

impl ColourFilter {
    /// The filter `which` names, or none for no filter.
    #[must_use]
    pub fn of(which: CameraFilter) -> Option<Self> {
        let filter = match which {
            CameraFilter::None => return None,
            CameraFilter::Warm => Self::shift(-9, 7),
            CameraFilter::Cool => Self::shift(9, -7),
            CameraFilter::BlackAndWhite => Self::one_colour(GREY, GREY),
            CameraFilter::Sepia => Self::one_colour(112, 142),
            CameraFilter::Vivid => Self {
                y: Some(table(|value| spread(value, 110))),
                u: table(|value| spread(value, 135)),
                v: table(|value| spread(value, 135)),
            },
        };
        Some(filter)
    }

    /// Moves every colour the same way: `u` towards blue, `v` towards red.
    fn shift(u: i8, v: i8) -> Self {
        Self {
            y: None,
            u: table(|value| value.saturating_add_signed(u)),
            v: table(|value| value.saturating_add_signed(v)),
        }
    }

    /// Paints the shades in one colour.
    fn one_colour(u: u8, v: u8) -> Self {
        Self {
            y: None,
            u: table(|_| u),
            v: table(|_| v),
        }
    }

    /// Put the filter on `frame`.
    pub fn apply(&self, frame: &mut I420Frame) {
        let (y, u, v) = frame.planes_mut();
        for (plane, table) in [(y, self.y.as_ref()), (u, Some(&self.u)), (v, Some(&self.v))] {
            let Some(table) = table else { continue };
            for value in plane {
                *value = table.get(usize::from(*value)).copied().unwrap_or(*value);
            }
        }
    }
}

fn table(new: impl Fn(u8) -> u8) -> Box<Table> {
    let mut table = Box::new([0; 256]);
    for (value, slot) in (0..=u8::MAX).zip(table.iter_mut()) {
        *slot = new(value);
    }
    table
}

/// `value` as far from the middle as `percent` of what it was.
fn spread(value: u8, percent: u16) -> u8 {
    let far = u16::from(value.abs_diff(GREY)).saturating_mul(percent) / 100;
    let far = u8::try_from(far).unwrap_or(u8::MAX);
    if value < GREY {
        GREY.saturating_sub(far)
    } else {
        GREY.saturating_add(far)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    /// A picture of one colour, once `which` is on it.
    fn filtered(which: CameraFilter, (y, u, v): (u8, u8, u8)) -> (u8, u8, u8) {
        let mut frame = I420Frame::from_planes(2, 2, &[y; 4], &[u], &[v], 0).unwrap();
        if let Some(filter) = ColourFilter::of(which) {
            filter.apply(&mut frame);
        }
        let (y, u, v) = frame.planes_mut();
        let first = |plane: &[u8]| plane.first().copied().unwrap();
        (first(y), first(u), first(v))
    }

    #[test]
    fn each_filter_does_what_it_is_called() {
        let skin = (150, 108, 152);
        assert_eq!(filtered(CameraFilter::None, skin), skin);
        assert_eq!(
            filtered(CameraFilter::BlackAndWhite, skin),
            (150, GREY, GREY)
        );
        let (shade, blue, red) = filtered(CameraFilter::Warm, skin);
        assert!(shade == 150 && blue < skin.1 && red > skin.2);
        let (shade, blue, red) = filtered(CameraFilter::Cool, skin);
        assert!(shade == 150 && blue > skin.1 && red < skin.2);
        let grey = (90, GREY, GREY);
        assert_eq!(
            filtered(CameraFilter::Sepia, skin).1,
            filtered(CameraFilter::Sepia, grey).1
        );
    }

    #[test]
    fn vivid_strengthens_colours_and_leaves_grey_grey() {
        let (shade, blue, red) = filtered(CameraFilter::Vivid, (150, 108, 152));
        assert!(shade > 150 && blue < 108 && red > 152);
        assert_eq!(
            filtered(CameraFilter::Vivid, (GREY, GREY, GREY)),
            (GREY, GREY, GREY)
        );
        assert_eq!(
            filtered(CameraFilter::Vivid, (255, 0, 255)),
            (255, 0, 255),
            "no wrapping"
        );
    }
}
