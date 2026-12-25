//! Sending only a part of a shared monitor or window.
//!
//! The screen's encode worker asks a [`Cutter`] for what it may send of each picture. The rest
//! of the picture never reaches an encoder, so it cannot leave this device. The user's own view
//! shows what goes out, and the whole source while a part is being marked.
//!
//! A still screen gives one picture and then nothing, so the last whole one is kept while only
//! a part of it goes out: marking another part must not wait for the screen to change.

use std::sync::{Arc, Mutex, PoisonError};

use photon_api::share_cut::{ShareCut, SharePart, ShareSends};
use photon_platform::call_media::FrameSlot;
use photon_types::{I420Frame, VideoFrame, VideoPicture};

/// What of the share goes out, as the call's controls last set it.
#[derive(Debug, Default)]
pub struct ShareCutControl(Mutex<ShareCut>);

impl ShareCutControl {
    pub fn set(&self, cut: ShareCut) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = cut;
    }

    #[must_use]
    pub fn get(&self) -> ShareCut {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether nothing of the share may go out yet, its sound included.
    #[must_use]
    pub fn holds(&self) -> bool {
        self.get().sends == ShareSends::Nothing
    }
}

/// Cuts one track's pictures as its control says.
#[derive(Debug, Default)]
pub struct Cutter {
    control: Arc<ShareCutControl>,
    /// What the last picture was cut by.
    done: ShareCut,
    /// The last picture before it was cut; `None` while the whole of it goes out.
    whole: Option<VideoPicture>,
}

impl Cutter {
    #[must_use]
    pub fn new(control: Arc<ShareCutControl>) -> Self {
        Self {
            control,
            ..Self::default()
        }
    }

    /// The next picture to send, if there is one: of `fresh`, a picture that has just come, or
    /// of the last one when the user has chosen differently since. `sent` gives the picture
    /// sent last. The whole source goes to `preview` while a part is being marked.
    pub fn next(
        &mut self,
        fresh: Option<VideoPicture>,
        sent: impl FnOnce() -> Option<I420Frame>,
        preview: Option<&FrameSlot>,
    ) -> Option<VideoPicture> {
        let cut = self.control.get();
        let changed = std::mem::replace(&mut self.done, cut) != cut;
        let picture = match fresh {
            Some(picture) => picture,
            None if changed => match self.whole.take() {
                Some(whole) => whole,
                // The whole of it went out, so what was sent is all there is of it.
                None => sent()?.into(),
            },
            None => return None,
        };
        if cut.choosing
            && let Some(preview) = preview
        {
            preview.put(picture.clone());
        }
        match cut.sends {
            ShareSends::Nothing => {
                self.whole = Some(picture);
                None
            }
            ShareSends::Whole => {
                self.whole = None;
                Some(picture)
            }
            ShareSends::Part(part) => {
                let shown = part_of(&picture, part);
                self.whole = Some(picture);
                shown
            }
        }
    }

    /// Where the picture that is sent is shown to the user: nowhere while they look at the
    /// whole source to mark a part of it.
    #[must_use]
    pub const fn preview<'a>(&self, preview: Option<&'a FrameSlot>) -> Option<&'a FrameSlot> {
        if self.done.choosing { None } else { preview }
    }

    /// The share ended: let go of its last picture.
    pub fn forget(&mut self) {
        self.whole = None;
    }
}

/// `part` of `picture`, or `None` when it cannot be cut out: nothing goes out then, rather than
/// more than the user chose. A camera's JPEG is never a shared screen.
fn part_of(picture: &VideoPicture, part: SharePart) -> Option<VideoPicture> {
    match picture {
        VideoPicture::I420(frame) => part_of_i420(frame, part).map(VideoPicture::I420),
        VideoPicture::Rgba(frame) => part_of_rgba(frame, part).map(VideoPicture::Rgba),
        VideoPicture::Mjpeg(_) => None,
    }
}

/// The even pixels from `start` to `end` of a side of `length`: chroma is shared by pairs. They
/// are rounded inwards, so nothing outside the part shows.
fn pixels(start: f32, end: f32, length: u32) -> Option<(usize, usize)> {
    let side = f32::from(u16::try_from(length).ok()?);
    let from = half_up(start * side / 2.0)?.checked_mul(2)?;
    let to = half_down(end * side / 2.0)?.checked_mul(2)?;
    (to > from).then_some((from, to))
}

/// Less than a hundredth of a pixel is rounding, not something the user marked.
const ROUNDING: f32 = 0.005;

fn half_up(pairs: f32) -> Option<usize> {
    whole_number((pairs - ROUNDING).ceil())
}

fn half_down(pairs: f32) -> Option<usize> {
    whole_number((pairs + ROUNDING).floor())
}

#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a picture's side fits u16, and a float to integer cast saturates"
)]
fn whole_number(value: f32) -> Option<usize> {
    (value >= 0.0).then_some(value as usize)
}

/// Copy columns `from..to` of rows `top..bottom` out of a plane.
fn cut_plane(
    plane: &[u8],
    stride: usize,
    (from, to): (usize, usize),
    (top, bottom): (usize, usize),
    into: &mut Vec<u8>,
) -> Option<()> {
    for row in top..bottom {
        let start = row.checked_mul(stride)?;
        into.extend_from_slice(plane.get(start.checked_add(from)?..start.checked_add(to)?)?);
    }
    Some(())
}

fn part_of_i420(frame: &I420Frame, part: SharePart) -> Option<I420Frame> {
    let (start, end) = (part.start(), part.end());
    let across = pixels(start.x, end.x, frame.width())?;
    let down = pixels(start.y, end.y, frame.height())?;
    let (width, height) = (across.1.checked_sub(across.0)?, down.1.checked_sub(down.0)?);
    let half = |(from, to): (usize, usize)| (from.div_euclid(2), to.div_euclid(2));
    let luma = width.checked_mul(height)?;
    let mut data = Vec::with_capacity(luma.checked_add(luma.div_ceil(2))?);
    cut_plane(frame.y(), frame.y_stride(), across, down, &mut data)?;
    for plane in [frame.u(), frame.v()] {
        cut_plane(
            plane,
            frame.uv_stride(),
            half(across),
            half(down),
            &mut data,
        )?;
    }
    I420Frame::from_padded(
        u32::try_from(width).ok()?,
        u32::try_from(height).ok()?,
        data,
        width,
        width.div_euclid(2),
        frame.timestamp_us(),
    )
}

fn part_of_rgba(frame: &VideoFrame, part: SharePart) -> Option<VideoFrame> {
    let (start, end) = (part.start(), part.end());
    let across = pixels(start.x, end.x, frame.width)?;
    let down = pixels(start.y, end.y, frame.height)?;
    let (width, height) = (across.1.checked_sub(across.0)?, down.1.checked_sub(down.0)?);
    let stride = usize::try_from(frame.width).ok()?.checked_mul(4)?;
    let bytes = (across.0.checked_mul(4)?, across.1.checked_mul(4)?);
    let mut data = Vec::with_capacity(width.checked_mul(height)?.checked_mul(4)?);
    cut_plane(&frame.data, stride, bytes, down, &mut data)?;
    Some(VideoFrame {
        width: u32::try_from(width).ok()?,
        height: u32::try_from(height).ok()?,
        data,
        timestamp_us: frame.timestamp_us,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use photon_api::share_zoom::Point;
    use photon_platform::SlotFrame;

    use super::*;

    /// 8 by 4, where a luma pixel is its row and column, and a chroma one its place too.
    fn picture() -> VideoPicture {
        let y = [
            0, 1, 2, 3, 4, 5, 6, 7, //
            10, 11, 12, 13, 14, 15, 16, 17, //
            20, 21, 22, 23, 24, 25, 26, 27, //
            30, 31, 32, 33, 34, 35, 36, 37,
        ];
        let u = [100, 101, 102, 103, 110, 111, 112, 113];
        let v = [200, 201, 202, 203, 210, 211, 212, 213];
        I420Frame::from_planes(8, 4, &y, &u, &v, 7).unwrap().into()
    }

    fn i420(picture: Option<VideoPicture>) -> Option<I420Frame> {
        match picture? {
            VideoPicture::I420(frame) => Some(frame),
            VideoPicture::Rgba(_) | VideoPicture::Mjpeg(_) => None,
        }
    }

    fn part(a: (f32, f32), b: (f32, f32)) -> SharePart {
        SharePart::between(Point::new(a.0, a.1), Point::new(b.0, b.1)).unwrap()
    }

    fn size(picture: &VideoPicture) -> (u32, u32) {
        (picture.width(), picture.height())
    }

    /// The size of the picture the user was last shown.
    fn shown(preview: &FrameSlot) -> Option<(u32, u32)> {
        match preview.take()? {
            SlotFrame::Picture(picture) => Some(size(&picture)),
            SlotFrame::Gpu(_) => None,
        }
    }

    fn sends(sends: ShareSends) -> ShareCut {
        ShareCut {
            sends,
            choosing: false,
        }
    }

    #[test]
    fn a_part_has_its_own_pixels_and_no_others() {
        let cut = i420(part_of(&picture(), part((0.25, 0.5), (0.75, 1.0)))).unwrap();
        assert_eq!((cut.width(), cut.height()), (4, 2));
        assert_eq!(cut.y(), [22, 23, 24, 25, 32, 33, 34, 35]);
        assert_eq!(cut.u(), [111, 112]);
        assert_eq!(cut.v(), [211, 212]);
        assert_eq!(cut.timestamp_us(), 7);
    }

    /// An edge inside a pair of pixels leaves the pair out: it holds what lies outside.
    #[test]
    fn an_edge_between_pixels_is_rounded_inwards() {
        let cut = i420(part_of(&picture(), part((0.1, 0.0), (0.9, 1.0)))).unwrap();
        assert_eq!((cut.width(), cut.height()), (4, 4));
        assert_eq!(cut.y().first(), Some(&2));
    }

    #[test]
    fn a_part_of_rgba_keeps_whole_pixels() {
        let data: Vec<u8> = (0..32).collect();
        let whole = VideoFrame {
            width: 4,
            height: 2,
            data,
            timestamp_us: 1,
        };
        let cut = part_of_rgba(&whole, SharePart::RIGHT_HALF).unwrap();
        assert_eq!((cut.width, cut.height), (2, 2));
        assert_eq!(
            cut.data,
            [8, 9, 10, 11, 12, 13, 14, 15, 24, 25, 26, 27, 28, 29, 30, 31]
        );
    }

    #[test]
    fn a_picture_shorter_than_it_says_is_not_sent() {
        let broken = VideoFrame {
            width: 4,
            height: 2,
            data: vec![0; 8],
            timestamp_us: 1,
        };
        assert!(part_of(&broken.into(), SharePart::RIGHT_HALF).is_none());
    }

    #[test]
    fn nothing_goes_out_until_a_part_is_marked_and_then_a_still_screen_does_at_once() {
        let control = Arc::new(ShareCutControl::default());
        let mut cutter = Cutter::new(Arc::clone(&control));
        let preview = FrameSlot::default();
        control.set(ShareCut {
            sends: ShareSends::Nothing,
            choosing: true,
        });
        assert!(control.holds());
        assert!(
            cutter
                .next(Some(picture()), || None, Some(&preview))
                .is_none()
        );
        assert_eq!(shown(&preview), Some((8, 4)), "the user sees it all");
        assert!(cutter.preview(Some(&preview)).is_none());

        control.set(sends(ShareSends::Part(SharePart::LEFT_HALF)));
        let next = cutter.next(None, || None, Some(&preview));
        assert_eq!(next.as_ref().map(size), Some((4, 4)));
        assert!(cutter.preview(Some(&preview)).is_some());
        assert!(cutter.next(None, || None, None).is_none(), "sent once");
    }

    #[test]
    fn marking_another_part_leaves_what_goes_out_alone() {
        let control = Arc::new(ShareCutControl::default());
        let mut cutter = Cutter::new(Arc::clone(&control));
        let preview = FrameSlot::default();
        let half = ShareSends::Part(SharePart::LEFT_HALF);
        control.set(sends(half));
        assert_eq!(
            cutter
                .next(Some(picture()), || None, None)
                .as_ref()
                .map(size),
            Some((4, 4))
        );
        control.set(ShareCut {
            sends: half,
            choosing: true,
        });
        let next = cutter.next(None, || None, Some(&preview));
        assert_eq!(next.as_ref().map(size), Some((4, 4)));
        assert_eq!(shown(&preview), Some((8, 4)));

        control.set(sends(ShareSends::Whole));
        let next = cutter.next(None, || None, Some(&preview));
        assert_eq!(next.as_ref().map(size), Some((8, 4)));
    }

    /// While all of it goes out nothing is kept twice; the picture sent last is cut.
    #[test]
    fn a_part_of_a_still_share_is_cut_from_what_was_sent() {
        let control = Arc::new(ShareCutControl::default());
        let mut cutter = Cutter::new(Arc::clone(&control));
        assert!(cutter.next(Some(picture()), || None, None).is_some());
        assert!(cutter.whole.is_none());

        control.set(sends(ShareSends::Part(SharePart::RIGHT_HALF)));
        let next = cutter.next(None, || i420(Some(picture())), None);
        assert_eq!(next.as_ref().map(size), Some((4, 4)));
    }
}
