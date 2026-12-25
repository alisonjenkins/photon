//! Handing a file straight to somebody, from one computer to the other (spec 021 B78). No
//! server keeps it, so it may be of any size, but both people have to be there.

use photon_text::tr;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use crate::Observable;
use crate::RoomId;
use crate::media::SavedFile;
use crate::media::format_size;
use crate::session::BoxFuture;
use crate::session::Session;
use crate::session::SignedIn;

/// What both people are to know before they say yes.
pub const SEE_EACH_OTHER: &str =
    "It goes from one computer to the other, so each of you can see the other's internet address.";

/// One file that is handed over.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DirectFileId(Arc<str>);

impl DirectFileId {
    #[must_use]
    pub fn new(id: impl Into<Arc<str>>) -> Self {
        Self(id.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Why a file did not get there. `Display` is the line to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectFileFailed {
    /// The chat is not with one person who has a device Photon trusts.
    NoDevice,
    /// They said no, or took back what they offered.
    Refused,
    /// The one who offered it does not answer any more.
    Away,
    /// The computers did not find each other, or lost each other.
    NoConnection,
    /// The file could not be read, or changed meanwhile.
    NotRead,
    /// The place in a photo or video could not be taken out, so it was not offered.
    DetailsNotRemoved,
    /// The file could not be written, such as when the disk is full.
    NotWritten,
}

impl fmt::Display for DirectFileFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoDevice => tr!("Photon knows no device of theirs that it can send this to."),
            Self::Refused => tr!("They cancelled it."),
            Self::Away => tr!("They don't answer. They may have closed Photon."),
            Self::NoConnection => {
                tr!("The two computers couldn't connect to each other. A router or firewall may be in the way.")
            }
            Self::NotRead => tr!("The file couldn't be read."),
            Self::DetailsNotRemoved => tr(crate::timeline::DETAILS_NOT_REMOVED),
            Self::NotWritten => tr!("The file couldn't be saved. The disk may be full."),
        })
    }
}

/// How far a file is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirectFileState {
    /// Somebody offers it; the user has not said whether they want it.
    Offered,
    /// The other person has not said whether they want it.
    Waiting,
    /// Both want it, and the computers look for each other.
    Connecting,
    /// This many bytes are there.
    Moving(u64),
    /// All of it is there. The one who got it finds it here.
    Done(Option<SavedFile>),
    Failed(DirectFileFailed),
}

/// One file that is, or was, handed over.
#[derive(Clone, PartialEq, Eq)]
pub struct DirectFileVm {
    pub id: DirectFileId,
    /// The chat of the two.
    pub room: RoomId,
    pub file: Arc<str>,
    pub bytes: u64,
    /// Who offers it, when it is not the user.
    pub from: Option<Arc<str>>,
    pub state: DirectFileState,
}

// Names of people and files stay out of logs.
impl fmt::Debug for DirectFileVm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DirectFileVm")
            .field("id", &self.id)
            .field("bytes", &self.bytes)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl DirectFileVm {
    /// What to say of it.
    #[must_use]
    pub fn line(&self) -> String {
        let size = format_size(self.bytes);
        let file = &self.file;
        match (&self.state, &self.from) {
            (DirectFileState::Offered, from) => {
                let who = from.as_deref().unwrap_or_else(|| tr!("Somebody"));
                tr!("{who} wants to send you {file} ({size})", who = who, file = file, size = size)
            }
            (DirectFileState::Waiting, _) => {
                tr!("Waiting for them to accept {file} ({size})", file = file, size = size)
            }
            (DirectFileState::Connecting, _) => tr!("Connecting for {file} ({size})…", file = file, size = size),
            (DirectFileState::Moving(there), from) => {
                let there = format_size(*there);
                if from.is_some() {
                    tr!("Receiving {file}: {there} of {size}", file = file, there = there, size = size)
                } else {
                    tr!("Sending {file}: {there} of {size}", file = file, there = there, size = size)
                }
            }
            (DirectFileState::Done(Some(saved)), _) => saved.saved_line(),
            (DirectFileState::Done(None), _) => tr!("{file} arrived.", file = file),
            (DirectFileState::Failed(why), Some(_)) => tr!("{file} did not arrive. {why}", file = file, why = why),
            (DirectFileState::Failed(why), None) => tr!("{file} was not sent. {why}", file = file, why = why),
        }
    }

    /// How much of it is there, from 0 to 1, while it moves.
    #[must_use]
    pub fn progress(&self) -> Option<f32> {
        let DirectFileState::Moving(there) = self.state else {
            return None;
        };
        let thousandths = there.saturating_mul(1000).checked_div(self.bytes)?;
        let thousandths = u16::try_from(thousandths.min(1000)).unwrap_or(1000);
        Some(f32::from(thousandths) / 1000.0)
    }

    /// Whether there is nothing left to happen.
    #[must_use]
    pub const fn is_over(&self) -> bool {
        matches!(
            self.state,
            DirectFileState::Done(_) | DirectFileState::Failed(_)
        )
    }
}

/// Handing files straight to somebody.
pub trait DirectFilesApi: Sized {
    /// The files on their way, and those that just were, the newest last.
    fn direct_files(&self) -> &Observable<Arc<[DirectFileVm]>>;

    /// Whether a file can be offered in `room`: a chat with one person, on a computer.
    fn may_send_direct(&self, room: &RoomId) -> bool;

    /// Offer the file at `path`, of this name and size, to the person `room` is with.
    fn send_direct(
        &self,
        session: &Session<SignedIn>,
        room: &RoomId,
        path: PathBuf,
        file: String,
        bytes: u64,
    ) -> BoxFuture<()>;

    /// Take a file somebody offers. It goes to the downloads folder.
    fn accept_direct(&self, session: &Session<SignedIn>, id: &DirectFileId) -> BoxFuture<()>;

    /// Refuse a file that is offered, stop one that is on its way, or take one that is over
    /// off the list.
    fn end_direct(&self, id: &DirectFileId) -> BoxFuture<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_says_how_far_it_is() {
        let mut file = DirectFileVm {
            id: DirectFileId::new("a"),
            room: RoomId::new("!chat:example.org"),
            file: "game.zip".into(),
            bytes: 4_000_000_000,
            from: Some("Ana".into()),
            state: DirectFileState::Offered,
        };
        assert!(file.line().starts_with("Ana wants to send you game.zip ("));
        assert_eq!(file.progress(), None);
        file.state = DirectFileState::Moving(1_000_000_000);
        assert!(file.line().starts_with("Receiving game.zip: "));
        assert_eq!(file.progress(), Some(0.25));
        file.from = None;
        assert!(file.line().starts_with("Sending game.zip: "));
        file.state = DirectFileState::Failed(DirectFileFailed::Refused);
        assert_eq!(file.line(), "game.zip was not sent. They cancelled it.");
        assert!(file.is_over());
    }
}
