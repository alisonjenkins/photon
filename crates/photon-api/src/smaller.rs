//! Making large pictures and videos smaller before they are sent: fewer pixels, and so fewer
//! bytes.

use std::sync::Arc;

use crate::session::BoxFuture;

/// The longest side of a picture made smaller, in pixels: sharp on a large screen, a fraction
/// of what a phone's camera takes.
pub const SMALLER_SIDE: u32 = 2048;

/// A file smaller than this is sent as it is, in bytes.
const WORTH_IT: u64 = 300 * 1024;

/// The endings of the pictures that can be made smaller. One that moves would lose that.
const PICTURES: [&str; 4] = ["jpeg", "jpg", "png", "webp"];

/// The endings of the videos that can be, and the size from which it is worth the time.
const VIDEOS: [&str; 3] = ["m4v", "mov", "mp4"];
const VIDEO_WORTH_IT: u64 = 5 * 1024 * 1024;

/// The longest side of a video made smaller, in pixels.
pub const SMALLER_VIDEO_SIDE: u32 = 1280;

/// Hears how much of a hundred is done.
pub type TellSmaller = Arc<dyn Fn(u8) + Send + Sync>;

/// Whether a file of this name and size may come out smaller, so that a GUI should offer it.
#[must_use]
pub fn may_shrink(filename: &str, bytes: u64) -> bool {
    let Some((_, ending)) = filename.rsplit_once('.') else {
        return false;
    };
    let one_of = |endings: &[&str]| endings.iter().any(|one| one.eq_ignore_ascii_case(ending));
    (bytes >= WORTH_IT && one_of(&PICTURES)) || (bytes >= VIDEO_WORTH_IT && one_of(&VIDEOS))
}

/// Making a picture or a video smaller before it is sent.
pub trait SmallerApi: Sized {
    /// The picture or video `bytes`, in the file `filename`, and the name to send it by. A
    /// picture gets at most [`SMALLER_SIDE`] pixels to a side, a video [`SMALLER_VIDEO_SIDE`].
    /// A file that is neither, or would not get smaller, comes back as it was.
    ///
    /// A video can take minutes: `tell` hears how far it is, and dropping the future ends it.
    fn smaller_file(
        &self,
        filename: String,
        bytes: Vec<u8>,
        tell: TellSmaller,
    ) -> BoxFuture<(String, Vec<u8>)>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_large_videos_are_offered() {
        assert!(may_shrink("Holiday.MOV", 40_000_000));
        assert!(!may_shrink("Holiday.MOV", 4_000_000), "it is small already");
        assert!(!may_shrink("Holiday.webm", 40_000_000), "these are small for their length");
    }

    #[test]
    fn only_large_pictures_are_offered() {
        assert!(may_shrink("Holiday.JPG", 4_000_000));
        assert!(!may_shrink("Holiday.JPG", 4_000), "it is small already");
        assert!(!may_shrink("dance.gif", 4_000_000), "it moves");
        assert!(!may_shrink("notes.pdf", 4_000_000));
        assert!(!may_shrink("jpg", 4_000_000), "it has no ending");
    }
}
