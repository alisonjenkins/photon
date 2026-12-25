//! Exporting a chat to a file that opens without Photon.
//!
//! One card at a time: the person picks how far back and which format, starts it, and can stop
//! it. The file goes to the Downloads folder, not encrypted.

use photon_text::tr;
use std::fmt;
use std::sync::Arc;

use crate::Observable;
use crate::RoomId;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// What the card says before anything is written.
pub const NOT_ENCRYPTED: &str = "The file is not encrypted: anyone who can open it can read the \
                                 chat. Pictures and files are named in it, not included.";

/// How far back an export goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ExportRange {
    Week,
    #[default]
    Month,
    Year,
    /// To the start of what this account may read.
    Everything,
}

impl ExportRange {
    pub const ALL: [Self; 4] = [Self::Week, Self::Month, Self::Year, Self::Everything];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Week => tr!("Last 7 days"),
            Self::Month => tr!("Last 30 days"),
            Self::Year => tr!("Last 365 days"),
            Self::Everything => tr!("Everything"),
        }
    }

    /// How many days it covers; `None` for all of them.
    #[must_use]
    pub const fn days(self) -> Option<u64> {
        match self {
            Self::Week => Some(7),
            Self::Month => Some(30),
            Self::Year => Some(365),
            Self::Everything => None,
        }
    }
}

/// What kind of file an export is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ExportFormat {
    /// One page for a web browser.
    #[default]
    Html,
    Text,
    /// For other programs.
    Json,
}

impl ExportFormat {
    pub const ALL: [Self; 3] = [Self::Html, Self::Text, Self::Json];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Html => tr!("Web page"),
            Self::Text => tr!("Plain text"),
            Self::Json => tr!("JSON"),
        }
    }
}

/// The open card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportVm {
    pub room: RoomId,
    pub name: Arc<str>,
    pub range: ExportRange,
    pub format: ExportFormat,
    pub state: ExportState,
}

/// How an export goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportState {
    /// The person is choosing.
    Choosing,
    /// Reading the history; so many messages so far.
    Reading(usize),
    /// Written; the line names the file.
    Done(Arc<str>),
    Failed(ExportFailed),
}

/// Why no file was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFailed {
    /// This platform has no Downloads folder to save to.
    NoDownloads,
    /// The room's history could not be read.
    History,
    /// The file could not be written.
    Write,
    /// There is no message in the time chosen.
    Empty,
}

impl fmt::Display for ExportFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoDownloads => tr!("Saving files isn't available here yet."),
            Self::History => tr!("The room's history could not be read. The log has details."),
            Self::Write => tr!("The file could not be written. The log has details."),
            Self::Empty => tr!("Nobody wrote anything here in that time."),
        })
    }
}

/// Exporting a chat.
pub trait ExportApi: Sized {
    /// The open card; `None` while it is closed.
    fn exporting(&self) -> &Observable<Option<ExportVm>>;

    /// Open the card for `room`.
    fn open_export(&self, room: &RoomId);

    /// Take another range or format. Does nothing while an export runs.
    fn choose_export(&self, range: ExportRange, format: ExportFormat);

    /// Read the room's history and write the file. `None` while one runs, and with no card
    /// open.
    fn start_export(&self, session: &Session<SignedIn>) -> Option<BoxFuture<()>>;

    /// Stop the export that runs, if one does, and close the card. Nothing is written.
    fn close_export(&self);
}
