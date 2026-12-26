//! Pictures, avatars and saved files (spec 017 T014).
//!
//! The core fetches a picture, decodes it off the GUI thread and shares the pixels as one
//! `Arc<[u8]>`; a GUI turns them into its own texture. Saving a file and opening it afterwards
//! are the core's too, so every GUI saves under the same names and opens the same kinds.

use photon_text::tr;
use photon_text::decimal;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::observable::Observable;
use crate::session::BoxFuture;

/// Names one uploaded file: the `mxc://` URI of a message's picture or file, or of an avatar.
///
/// A GUI reads it off a [`crate::timeline::Attachment`] or a room row. A key the core has not
/// seen in the open timeline is fetched as plain media.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct MediaKey(Arc<str>);

impl MediaKey {
    #[must_use]
    pub fn new(key: impl Into<Arc<str>>) -> Self {
        Self(key.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for MediaKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "MediaKey({})", self.0)
    }
}

impl fmt::Display for MediaKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a picture is for. The core owns how much to fetch and how far to shrink it, so every
/// GUI holds the same pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PictureSize {
    /// A small square of a room, space or person.
    Avatar,
    /// A picture in a message, shrunk to fit the timeline.
    Thumbnail,
    /// A custom emoji in a line of text: small, with every frame if it moves, and refused when
    /// it is larger than one has reason to be.
    Emoticon,
    /// The same for a sticker, which is larger.
    Sticker,
    /// The whole uploaded picture, as large as a viewer can use.
    Full,
    /// Every frame of a picture that moves, to play. One that does not move comes as
    /// [`PictureState::Ready`].
    Moving,
}

/// A decoded picture: RGBA, 8 bits a channel, rows top to bottom with no padding.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes, shared with the core's copy.
    pub rgba: Arc<[u8]>,
}

// The pixels stay out of logs.
impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Picture")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

/// One frame of a [`MovingPicture`].
#[derive(Clone, PartialEq, Eq)]
pub struct MovingFrame {
    /// The whole picture as it looks in this frame, laid out as [`Picture::rgba`].
    pub rgba: Arc<[u8]>,
    /// How long it is shown.
    pub shown: Duration,
}

// The pixels stay out of logs.
impl fmt::Debug for MovingFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MovingFrame")
            .field("shown", &self.shown)
            .finish_non_exhaustive()
    }
}

/// A decoded picture that moves. It has two frames or more, and starts over after the last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovingPicture {
    pub width: u32,
    pub height: u32,
    pub frames: Arc<[MovingFrame]>,
}

/// Where one picture is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PictureState {
    /// Being fetched or decoded.
    Loading,
    Ready(Picture),
    /// Every frame, for [`PictureSize::Moving`], [`PictureSize::Emoticon`] and
    /// [`PictureSize::Sticker`].
    Moving(MovingPicture),
    /// Could not be fetched or decoded. It stays so while the GUI holds the request, so a
    /// failed picture is not asked for again.
    Failed(MediaFailed),
}

/// A picture's state, and the work that moves it on.
#[must_use = "the picture stays loading until `load` runs"]
pub struct PictureRequest {
    /// Published as the picture loads. Drop it to let the core forget the picture.
    pub state: Arc<Observable<PictureState>>,
    /// Run this to fetch and decode the picture. `None` when another request for the same
    /// picture, still held, is already doing it.
    pub load: Option<BoxFuture<()>>,
}

impl fmt::Debug for PictureRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PictureRequest")
            .field("state", &self.state.snapshot())
            .field("load", &self.load.as_ref().map(|_| ".."))
            .finish()
    }
}

/// A file the core wrote to the Downloads folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedFile {
    name: Arc<str>,
    path: PathBuf,
}

impl SavedFile {
    /// Only the core saves a file.
    #[cfg(any(test, feature = "implementor"))]
    #[must_use]
    pub fn new(name: impl Into<Arc<str>>, path: PathBuf) -> Self {
        Self {
            name: name.into(),
            path,
        }
    }

    /// A file the browser took from the page. Where it keeps it is not told.
    #[cfg(any(test, feature = "implementor"))]
    #[must_use]
    pub fn handed_over(name: impl Into<Arc<str>>) -> Self {
        Self::new(name, PathBuf::new())
    }

    /// Whether Photon knows where it is, and so can open it or show it in its folder.
    #[must_use]
    pub fn is_in_reach(&self) -> bool {
        !self.path.as_os_str().is_empty()
    }

    /// What it was saved as, which differs from the name asked for when that was taken.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Where it is; empty for one out of reach ([`Self::is_in_reach`]).
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// "Saved notes.pdf to Downloads."
    #[must_use]
    pub fn saved_line(&self) -> String {
        tr!("Saved {name} to Downloads.", name = self.name)
    }

    /// "Opened notes.pdf."
    #[must_use]
    pub fn opened_line(&self) -> String {
        tr!("Opened {name}.", name = self.name)
    }
}

/// A file on its way to the Downloads folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    /// The name it will be saved under, unless that is taken.
    pub name: Arc<str>,
    /// How much of it is here, from 0 to 100. `None` until the homeserver has said how large
    /// it is.
    pub percent: Option<u8>,
    /// The size of the whole file in bytes, once the homeserver has said.
    pub size: Option<u64>,
}

impl Download {
    /// "Saving notes.pdf… 42% of 2.4 MB", or without the numbers while they are not known.
    #[must_use]
    pub fn line(&self) -> String {
        match (self.percent, self.size) {
            (Some(percent), Some(size)) => {
                tr!(
                    "Saving {name}… {percent}% of {total}",
                    name = self.name,
                    percent = percent,
                    total = format_size(size)
                )
            }
            _ => tr!("Saving {name}…", name = self.name),
        }
    }
}

/// Why a picture or a file did not arrive, or was not opened. `Display` is the line to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaFailed {
    /// The picture could not be fetched.
    Fetch { key: Arc<str>, cause: Arc<str> },
    /// The fetched bytes are not a picture the core decodes.
    Decode { cause: Arc<str> },
    /// The decoder stopped before it finished.
    DecodeStopped,
    /// This platform has no Downloads folder to save to.
    NoDownloads,
    /// The file could not be downloaded.
    Download { name: Arc<str>, cause: Arc<str> },
    /// The file was downloaded and could not be written.
    Write { name: Arc<str>, cause: Arc<str> },
    /// Saved, but its kind is one that could run code, so it is not opened.
    WontOpen { saved: Arc<str> },
    /// Saved, and the desktop could not open it.
    NotOpened { saved: Arc<str>, cause: Arc<str> },
    /// Saved, and the desktop could not show its folder.
    NotShown { saved: Arc<str>, cause: Arc<str> },
}

impl MediaFailed {
    /// The file is not on disk: the save itself failed.
    #[must_use]
    pub const fn is_save_failure(&self) -> bool {
        matches!(
            self,
            Self::NoDownloads | Self::Download { .. } | Self::Write { .. }
        )
    }
}

impl fmt::Display for MediaFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fetch { key, cause } => write!(f, "fetching {key}: {cause}"),
            Self::Decode { cause } => write!(f, "decoding the picture: {cause}"),
            Self::DecodeStopped => f.write_str("decoding the picture stopped early"),
            Self::NoDownloads => f.write_str(tr!("Saving files isn't available here yet.")),
            Self::Download { name, cause } => {
                f.write_str(&tr!("Couldn't download {name}: {cause}", name = name, cause = cause))
            },
            Self::Write { name, cause } => {
                f.write_str(&tr!("Couldn't save {name}: {cause}", name = name, cause = cause))
            },
            Self::WontOpen { saved } => f.write_str(&tr!(
                "Saved {saved} to Downloads. Photon doesn't open this kind of file.",
                saved = saved
            )),
            Self::NotOpened { saved, cause } => f.write_str(&tr!(
                "Saved {saved} to Downloads, but couldn't open it: {cause}",
                saved = saved,
                cause = cause
            )),
            Self::NotShown { saved, cause } => f.write_str(&tr!(
                "{saved} is in Downloads, but the folder couldn't be opened: {cause}",
                saved = saved,
                cause = cause
            )),
        }
    }
}

impl std::error::Error for MediaFailed {}

/// A file size the way people read it, such as "2.4 MB". Decimal units, as file managers use.
#[must_use]
pub fn format_size(bytes: u64) -> String {
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "a size label needs three figures"
    )]
    let mut value = bytes as f64 / 1000.0;
    let mut unit = "KB";
    for larger in ["MB", "GB", "TB"] {
        if value < 999.95 {
            break;
        }
        value /= 1000.0;
        unit = larger;
    }
    if value < 10.0 {
        decimal(&format!("{value:.1} {unit}"))
    } else {
        format!("{value:.0} {unit}")
    }
}

/// What the core offers for pictures, avatars and files.
pub trait MediaApi: Sized {
    /// The picture `key` at `size`. Asking again while the returned state is held shares it:
    /// one fetch, one decode.
    fn picture(&self, key: &MediaKey, size: PictureSize) -> PictureRequest;

    /// The files [`Self::save_file`] is fetching now, the one asked for first at the top. A
    /// file leaves the list when it is saved, fails or is given up.
    fn downloads(&self) -> Arc<Observable<Vec<Download>>>;

    /// "Saving notes.pdf…": the line to show while `save_file` runs, naming the file as it
    /// will be saved.
    fn saving_line(&self, requested: &str) -> String;

    /// Save the file `key` to the Downloads folder as `name`, or the first free variant of it.
    /// A file is never replaced, and is created without permission to run.
    ///
    /// # Errors
    /// [`MediaFailed::NoDownloads`] at once, when there is no folder; the future's own errors
    /// are [`MediaFailed::Download`] and [`MediaFailed::Write`].
    fn save_file(
        &self,
        key: &MediaKey,
        name: &str,
    ) -> Result<BoxFuture<Result<SavedFile, MediaFailed>>, MediaFailed>;

    /// Open a saved file with the desktop's default app, when its kind is one that cannot run
    /// code.
    ///
    /// # Errors
    /// [`MediaFailed::WontOpen`] or [`MediaFailed::NotOpened`].
    fn open_saved(&self, file: &SavedFile) -> Result<(), MediaFailed>;

    /// Show a saved file in its folder, in the desktop's file manager. Any kind can be shown:
    /// showing a file does not run it.
    ///
    /// # Errors
    /// [`MediaFailed::NotShown`].
    fn show_saved(&self, file: &SavedFile) -> Result<(), MediaFailed>;
}

#[cfg(test)]
mod tests {
    use super::{Download, format_size};

    #[test]
    fn a_download_says_how_far_it_is_once_the_size_is_known() {
        let mut download = Download {
            name: "notes.pdf".into(),
            percent: None,
            size: None,
        };
        assert_eq!(download.line(), "Saving notes.pdf…");
        download.percent = Some(42);
        download.size = Some(2_400_000);
        assert_eq!(download.line(), "Saving notes.pdf… 42% of 2.4 MB");
    }

    #[test]
    fn a_file_size_reads_in_decimal_units_with_two_or_three_figures() {
        let sizes: Vec<_> = [
            999,
            1_000,
            2_400_000,
            15_000_000,
            999_999,
            999_950,
            10_000,
            3_000_000_000_000_000,
        ]
        .into_iter()
        .map(format_size)
        .collect();
        assert_eq!(
            sizes,
            [
                "999 B", "1.0 KB", "2.4 MB", "15 MB", "1.0 MB", "1.0 MB", "10 KB", "3000 TB"
            ]
        );
    }
}
