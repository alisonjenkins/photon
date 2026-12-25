//! Changing a picture that waits on a draft before it is sent: draw on it, cover a part, crop
//! it or turn it.
//!
//! The GUI keeps the list of edits and asks for the picture they make, always from the file as
//! it was attached, so taking one back is asking again without it. Places in an edit are pixels
//! of the picture as it was when the edit was made.

use photon_text::tr;
use std::fmt;
use std::sync::Arc;

use crate::drafts::DraftAttachment;
use crate::media::Picture;
use crate::session::BoxFuture;

/// One change to a picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PictureEdit {
    /// Paint this part black, so that what it shows cannot be read.
    Cover(Part),
    /// Keep only this part.
    Crop(Part),
    /// A line through these places.
    Draw { through: Vec<Spot>, ink: Ink },
    /// A quarter turn clockwise.
    Turn,
}

/// A place in a picture, in pixels from its top left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spot {
    pub x: u16,
    pub y: u16,
}

/// A part of a picture, given by two opposite corners, both in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Part {
    pub left: u16,
    pub top: u16,
    pub right: u16,
    pub bottom: u16,
}

impl Part {
    /// The part between `one` and `other`, whichever way round they are.
    #[must_use]
    pub fn between(one: Spot, other: Spot) -> Self {
        Self {
            left: one.x.min(other.x),
            top: one.y.min(other.y),
            right: one.x.max(other.x),
            bottom: one.y.max(other.y),
        }
    }

    /// Whether it is more than a slip of the pointer.
    #[must_use]
    pub const fn is_meant(self) -> bool {
        const LEAST: u16 = 4;
        self.right.saturating_sub(self.left) >= LEAST
            && self.bottom.saturating_sub(self.top) >= LEAST
    }
}

/// The colour of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Ink {
    #[default]
    Red,
    Yellow,
    Green,
    Blue,
    White,
}

impl Ink {
    /// In the order a GUI offers them.
    pub const ALL: [Self; 5] = [
        Self::Red,
        Self::Yellow,
        Self::Green,
        Self::Blue,
        Self::White,
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Red => tr!("Red"),
            Self::Yellow => tr!("Yellow"),
            Self::Green => tr!("Green"),
            Self::Blue => tr!("Blue"),
            Self::White => tr!("White"),
        }
    }

    #[must_use]
    pub const fn rgb(self) -> [u8; 3] {
        match self {
            Self::Red => [0xe5, 0x39, 0x35],
            Self::Yellow => [0xfd, 0xd8, 0x35],
            Self::Green => [0x43, 0xa0, 0x47],
            Self::Blue => [0x1e, 0x88, 0xe5],
            Self::White => [0xff, 0xff, 0xff],
        }
    }
}

/// How far a line reaches to each side in a picture of this size, in pixels: about the same on
/// screen whatever the size.
#[must_use]
pub fn line_reach(width: u32, height: u32) -> u16 {
    let longest = width.max(height);
    u16::try_from(longest / 320).unwrap_or(u16::MAX).max(1)
}

/// The picture was not changed: it is too large, damaged, or of a kind the core does not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotEditable;

impl fmt::Display for NotEditable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            tr!("This picture can't be edited. It may be too large, or of a kind Photon can't read."),
        )
    }
}

impl std::error::Error for NotEditable {}

/// Editing a picture before it is sent.
pub trait PictureEditApi: Sized {
    /// The picture in `file` after `edits`, one after another.
    fn edited_picture(
        &self,
        file: Arc<[u8]>,
        edits: Vec<PictureEdit>,
    ) -> BoxFuture<Result<Picture, NotEditable>>;

    /// `picture` as a file to attach in place of the one named `filename`.
    fn edited_attachment(
        &self,
        filename: Arc<str>,
        picture: Picture,
    ) -> BoxFuture<Result<DraftAttachment, NotEditable>>;
}
