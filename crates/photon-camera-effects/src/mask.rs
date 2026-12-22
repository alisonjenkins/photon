//! Where the person is in a frame, as a segmenter sees it.

/// How sure a segmenter is, pixel by pixel, that each part of a frame is the person: 255 is
/// the person, 0 the background.
///
/// It is usually far smaller than the frame (256 x 144, say)
/// and covers all of it; the compositor stretches it to fit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mask {
    width: usize,
    height: usize,
    alpha: Vec<u8>,
}

impl Mask {
    /// A mask of `width` x `height`, row by row with no padding.
    ///
    /// # Errors
    ///
    /// Returns `None` if either side is zero or `alpha` does not hold exactly one byte per
    /// pixel: a mask that disagrees with its size cannot say where anything is.
    #[must_use]
    pub fn new(width: u32, height: u32, alpha: Vec<u8>) -> Option<Self> {
        Self::from_parts(
            usize::try_from(width).ok()?,
            usize::try_from(height).ok()?,
            alpha,
        )
    }

    /// [`Mask::new`], for sizes already in pixels.
    pub(crate) fn from_parts(width: usize, height: usize, alpha: Vec<u8>) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        (width.checked_mul(height)? == alpha.len()).then_some(Self {
            width,
            height,
            alpha,
        })
    }

    /// A mask that says the same everywhere.
    #[must_use]
    pub fn filled(width: u32, height: u32, alpha: u8) -> Option<Self> {
        let pixels = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?;
        Self::new(width, height, vec![alpha; pixels])
    }

    /// This mask with only the largest patch that is a person, and any at least a third as
    /// large: someone beside the person at the camera stays, someone well behind does not.
    /// Patches that touch count as one.
    pub(crate) fn nearest(mut self) -> Self {
        const UNSEEN: usize = 0;
        // Which patch each pixel is in, counted from 1, and how much of a person each holds.
        let mut patch_of = vec![UNSEEN; self.alpha.len()];
        let mut sizes: Vec<u32> = Vec::new();
        let mut waiting = Vec::new();
        for start in 0..self.alpha.len() {
            let patch = sizes.len().saturating_add(1);
            let mut size = 0u32;
            waiting.push(start);
            while let Some(at) = waiting.pop() {
                let (Some(&alpha), Some(seen)) = (self.alpha.get(at), patch_of.get_mut(at)) else {
                    continue;
                };
                if alpha == 0 || *seen != UNSEEN {
                    continue;
                }
                *seen = patch;
                size = size.saturating_add(u32::from(alpha));
                waiting.extend(self.beside(at));
            }
            if size > 0 {
                sizes.push(size);
            }
        }
        let least = sizes.iter().max().copied().unwrap_or(0) / 3;
        for (alpha, &patch) in self.alpha.iter_mut().zip(&patch_of) {
            let size = patch.checked_sub(1).and_then(|patch| sizes.get(patch));
            if size.is_some_and(|&size| size < least) {
                *alpha = 0;
            }
        }
        self
    }

    /// The pixels left, right, above and below pixel `at`; one below the last row is past
    /// the end.
    fn beside(&self, at: usize) -> impl Iterator<Item = usize> + use<> {
        let across = at.checked_rem(self.width).unwrap_or(0);
        let left = (across > 0).then(|| at.saturating_sub(1));
        let right = at.saturating_add(1);
        let right = (across.saturating_add(1) < self.width).then_some(right);
        let above = at.checked_sub(self.width);
        let below = Some(at.saturating_add(self.width));
        [left, right, above, below].into_iter().flatten()
    }

    #[must_use]
    pub const fn width(&self) -> usize {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> usize {
        self.height
    }

    /// One byte per pixel, row by row.
    #[must_use]
    pub fn alpha(&self) -> &[u8] {
        &self.alpha
    }
}

#[cfg(test)]
mod tests {
    use super::Mask;

    /// Each row a string: `#` is a person, `+` half a person, `.` the room.
    fn drawn(rows: &[&str]) -> Mask {
        let alpha: Vec<u8> = rows
            .iter()
            .flat_map(|row| row.bytes())
            .map(|mark| match mark {
                b'#' => 255,
                b'+' => 128,
                _ => 0,
            })
            .collect();
        let width = rows.first().map_or(0, |row| row.len());
        Mask {
            width,
            height: rows.len(),
            alpha,
        }
    }

    #[test]
    fn someone_well_behind_goes_and_someone_beside_stays() {
        let found = drawn(&[
            "#....####....", //
            ".....####..##",
            "+....####..##",
            ".....####..##",
        ]);
        let kept = drawn(&[
            ".....####....", //
            ".....####..##",
            ".....####..##",
            ".....####..##",
        ]);
        assert_eq!(found.nearest(), kept);
    }

    /// A patch does not run on from the end of one row into the start of the next.
    #[test]
    fn patches_do_not_wrap_round_the_sides() {
        let found = drawn(&["......#", "###....", "###...."]);
        assert_eq!(found.nearest(), drawn(&[".......", "###....", "###...."]));
    }

    #[test]
    fn an_empty_mask_stays_empty_and_a_full_one_full() {
        for mask in [drawn(&["...", "..."]), drawn(&["###", "###"])] {
            assert_eq!(mask.clone().nearest(), mask);
        }
    }

    #[test]
    fn a_mask_must_hold_one_byte_per_pixel() {
        assert!(Mask::new(2, 2, vec![0; 4]).is_some());
        assert!(Mask::new(2, 2, vec![0; 3]).is_none());
        assert!(Mask::new(0, 2, Vec::new()).is_none());
        assert_eq!(
            Mask::filled(3, 2, 7).map(|m| m.alpha().to_vec()),
            Some(vec![7; 6])
        );
    }
}
