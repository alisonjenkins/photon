//! Making large pictures and videos smaller before they are sent: fewer pixels, and so fewer
//! bytes.

use std::sync::Arc;

use crate::Observable;
use crate::session::BoxFuture;

/// The longest side of a picture made smaller, in pixels: sharp on a large screen, a fraction
/// of what a phone's camera takes.
pub const SMALLER_SIDE: u32 = 2048;

/// A file smaller than this is sent as it is, in bytes.
const WORTH_IT: u64 = 300 * 1024;

/// As [`WORTH_IT`], for a video, which takes a while to make smaller.
const VIDEO_WORTH_IT: u64 = 3 * 1024 * 1024;

/// The endings of the videos that can be made smaller.
const VIDEOS: [&str; 4] = ["m4v", "mov", "mp4", "webm"];

/// The endings of the pictures that can be made smaller. One that moves would lose that.
const PICTURES: [&str; 4] = ["jpeg", "jpg", "png", "webp"];

/// Whether a file of this name and size may come out smaller, so that a GUI should offer it.
#[must_use]
pub fn may_shrink(filename: &str, bytes: u64) -> bool {
    bytes >= WORTH_IT && ends_in(filename, &PICTURES)
}

/// As [`may_shrink`], for a video. Only where [`SmallerApi::shrinks_videos`] says so.
#[must_use]
pub fn may_shrink_video(filename: &str, bytes: u64) -> bool {
    bytes >= VIDEO_WORTH_IT && ends_in(filename, &VIDEOS)
}

fn ends_in(filename: &str, endings: &[&str]) -> bool {
    filename.rsplit_once('.').is_some_and(|(_, ending)| {
        endings.iter().any(|one| one.eq_ignore_ascii_case(ending))
    })
}

/// Making a picture or a video smaller before it is sent.
pub trait SmallerApi: Sized {
    /// The picture `bytes`, in the file `filename`, with at most [`SMALLER_SIDE`] pixels to a
    /// side, and the name to send it by. A file that is no still picture, or would not get
    /// smaller, comes back as it was.
    fn smaller_picture(&self, filename: String, bytes: Vec<u8>) -> BoxFuture<(String, Vec<u8>)>;

    /// Whether videos can be made smaller here.
    fn shrinks_videos(&self) -> bool;

    /// The video `bytes`, in the file `filename`, at up to 720p and 30 pictures a second, and
    /// the name to send it by. It takes a good part of the time the video lasts. A file that
    /// cannot be read, or would not get much smaller, comes back as it was, and so does one
    /// that [`Self::stop_shrinking`] was called for.
    fn smaller_video(&self, filename: String, bytes: Vec<u8>) -> BoxFuture<(String, Vec<u8>)>;

    /// How much of the video in hand is done, in percent; `None` when none is.
    fn shrinking(&self) -> Arc<Observable<Option<u8>>>;

    /// Give up the video in hand.
    fn stop_shrinking(&self);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_large_pictures_are_offered() {
        assert!(may_shrink("Holiday.JPG", 4_000_000));
        assert!(!may_shrink("Holiday.JPG", 4_000), "it is small already");
        assert!(!may_shrink("dance.gif", 4_000_000), "it moves");
        assert!(!may_shrink("notes.pdf", 4_000_000));
        assert!(!may_shrink("jpg", 4_000_000), "it has no ending");
        assert!(!may_shrink("Holiday.mp4", 40_000_000), "it is a video");
    }

    #[test]
    fn only_large_videos_are_offered() {
        assert!(may_shrink_video("Holiday.MOV", 40_000_000));
        assert!(!may_shrink_video("Holiday.MOV", 400_000));
        assert!(!may_shrink_video("Holiday.JPG", 40_000_000));
    }
}
