//! Making large pictures smaller before they are sent: fewer pixels, and so fewer bytes.

use crate::session::BoxFuture;

/// The longest side of a picture made smaller, in pixels: sharp on a large screen, a fraction
/// of what a phone's camera takes.
pub const SMALLER_SIDE: u32 = 2048;

/// A file smaller than this is sent as it is, in bytes.
const WORTH_IT: u64 = 300 * 1024;

/// The endings of the pictures that can be made smaller. One that moves would lose that.
const PICTURES: [&str; 4] = ["jpeg", "jpg", "png", "webp"];

/// Whether a file of this name and size may come out smaller, so that a GUI should offer it.
#[must_use]
pub fn may_shrink(filename: &str, bytes: u64) -> bool {
    let ending = filename.rsplit_once('.').map(|(_, ending)| ending);
    bytes >= WORTH_IT
        && ending.is_some_and(|ending| {
            PICTURES
                .iter()
                .any(|picture| picture.eq_ignore_ascii_case(ending))
        })
}

/// Making a picture smaller before it is sent.
pub trait SmallerApi: Sized {
    /// The picture `bytes`, in the file `filename`, with at most [`SMALLER_SIDE`] pixels to a
    /// side, and the name to send it by. A file that is no still picture, or would not get
    /// smaller, comes back as it was.
    fn smaller_picture(&self, filename: String, bytes: Vec<u8>) -> BoxFuture<(String, Vec<u8>)>;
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
    }
}
