//! Text drafts the core owns per field (spec 016, step 9), and the mention list for them
//! (step 8).
//!
//! A GUI keeps its own widget for the caret and the selection. It sends every change as a
//! [`DraftEdit`] and reads the text back as a [`DraftVm`]. Passwords never become drafts.
//!
//! A picture or file can wait on a draft too ([`DraftAttachment`]), such as a pasted
//! screenshot: [`DraftsApi::outgoing`] hands it over to send first, then the text.

use photon_text::tr;
use std::fmt;
use std::sync::Arc;

use crate::emoji::PickedEmoji;
use crate::media::{Picture, format_size};
use crate::observable::Observable;
use crate::session::{BoxFuture, Session, SignedIn};
use crate::timeline::{FileToSend, OutgoingMessage};
use crate::{DraftId, EventId, RoomId, UserId};

/// What a mention means: one person, everyone in the room (`@room`), the people of one of its
/// groups ([`crate::groups`]), or another room, which is linked and notifies nobody.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MentionTarget {
    User(UserId),
    Room,
    /// Without this user, whom their own message does not notify.
    Group(Arc<[UserId]>),
    OtherRoom(RoomId),
    /// No person: a picture in the text, which notifies nobody.
    Emoji(PickedEmoji),
}

/// A mention inside a draft: the bytes `start..end` of the text name `target`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionSpan {
    pub start: usize,
    pub end: usize,
    pub target: MentionTarget,
}

/// A paste longer than this, in characters, waits as a text file rather than filling the field.
pub const LONG_PASTE_CHARS: usize = 8_000;

/// The most text that a message carries, in bytes. A homeserver takes events of 64 KiB, and a
/// message can hold its text twice, plain and formatted.
pub const MOST_MESSAGE_BYTES: usize = 24_000;

/// The name of the file that a long paste becomes.
pub const PASTED_TEXT_NAME: &str = "pasted-text.txt";

/// A picture or file waiting on a draft, to be sent before its text.
#[derive(Clone, PartialEq, Eq)]
pub struct DraftAttachment {
    /// The name the receiver sees. A picture when the name says it is one.
    pub filename: Arc<str>,
    /// The file, shared rather than copied while it waits.
    pub bytes: Arc<[u8]>,
    /// A small copy of a picture to show above the field; `None` for a file, or a picture
    /// that does not decode.
    pub preview: Option<Picture>,
}

impl DraftAttachment {
    /// `text` as a file, if a paste of it is too long to read well as a message.
    #[must_use]
    pub fn of_long_paste(text: &str) -> Option<Self> {
        text.chars().nth(LONG_PASTE_CHARS).map(|_| Self {
            filename: PASTED_TEXT_NAME.into(),
            bytes: text.as_bytes().into(),
            preview: None,
        })
    }

    /// The text of a long paste, if a message can carry it after all.
    #[must_use]
    pub fn pasted_text(&self) -> Option<&str> {
        (*self.filename == *PASTED_TEXT_NAME && self.bytes.len() <= MOST_MESSAGE_BYTES)
            .then(|| std::str::from_utf8(&self.bytes).ok())
            .flatten()
    }

    /// The line above the field: its name, its size, and the keys that act on it.
    #[must_use]
    pub fn label(&self) -> String {
        let size = u64::try_from(self.bytes.len()).unwrap_or(u64::MAX);
        tr!(
            "{name} · {size} · Enter to send, Esc to remove",
            name = self.filename,
            size = format_size(size)
        )
    }
}

// The bytes stay out of logs.
impl fmt::Debug for DraftAttachment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DraftAttachment")
            .field("filename", &self.filename)
            .field("bytes", &self.bytes.len())
            .field("preview", &self.preview)
            .finish()
    }
}

/// One field's text and the mentions in it, and what waits to be sent before it. Spans are
/// sorted, never overlap, and lie on character boundaries of `text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftVm {
    pub text: Arc<str>,
    pub mentions: Arc<[MentionSpan]>,
    pub attachment: Option<DraftAttachment>,
}

impl Default for DraftVm {
    fn default() -> Self {
        Self {
            text: Arc::from(""),
            mentions: Arc::from([]),
            attachment: None,
        }
    }
}

/// What sending a draft sends, in order: its attachment, then its text.
///
/// A GUI sends `file` first and, once it is sent, calls [`DraftsApi::discard_attachment`] and sends `message`; a
/// failed file keeps both, to try again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingDraft {
    pub file: Option<FileToSend>,
    pub message: Option<OutgoingMessage>,
}

/// One change to a draft. Offsets are bytes and must lie on character boundaries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftEdit {
    /// Put `text` at `at`. Mentions after `at` move along; one that `at` falls inside is dropped.
    Insert { at: usize, text: String },
    /// Remove `start..end`. Mentions that touch the range are dropped; later ones move back.
    DeleteRange { start: usize, end: usize },
    /// Replace the whole text. Every mention is dropped.
    ReplaceAll(String),
    /// Mark a range of the existing text as a mention.
    Mention(MentionSpan),
}

/// Why an edit was refused. The draft is unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftError {
    /// An offset is past the end of the text, or the range runs backwards or is empty.
    OutOfRange { len: usize },
    /// An offset is inside a character.
    NotCharBoundary,
    /// A mention would overlap one already in the draft.
    OverlapsMention,
}

impl fmt::Display for DraftError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfRange { len } => {
                write!(
                    f,
                    "the edit is outside the draft, which is {len} bytes long"
                )
            }
            Self::NotCharBoundary => f.write_str("the edit starts or ends inside a character"),
            Self::OverlapsMention => f.write_str("the mention overlaps another mention"),
        }
    }
}

impl std::error::Error for DraftError {}

/// The most people the mention list offers at once.
pub const MENTION_ROWS: usize = 8;

/// The text that mentions everyone in a room.
pub const ROOM_MENTION: &str = "@room";

/// Someone, or a room, the mention list offers: whom, the name a pick inserts, and their
/// picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionCandidate {
    pub target: MentionTarget,
    /// Their display name, or their user id when they have none or share it with another
    /// member. For the whole room, [`ROOM_MENTION`]. For a group, `@` and its name. For another room, `#` and its name.
    pub name: Arc<str>,
    /// Their picture's `mxc://` URI, if they set one.
    pub avatar: Option<Arc<str>>,
}

/// The `@` or `#` being typed: its byte offset, the caret's, and the text between them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionQuery {
    pub start: usize,
    pub end: usize,
    pub text: Arc<str>,
}

/// The mention list: the draft the caret is in, the `@` or `#` being typed there, and its matches.
///
/// The members matching it come best first, at most [`MENTION_ROWS`]. Where the user may notify
/// the whole room, [`ROOM_MENTION`] leads the list once the query starts "room"; a bare `@` never offers
/// it, so a quick pick cannot notify everyone by accident. A `#` offers the rooms the account is in,
/// direct chats and spaces left out. No query means no list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionsVm {
    pub draft: Option<DraftId>,
    pub query: Option<MentionQuery>,
    pub results: Arc<[MentionCandidate]>,
}

impl Default for MentionsVm {
    fn default() -> Self {
        Self {
            draft: None,
            query: None,
            results: Arc::from([]),
        }
    }
}

/// A pick the core took: put `text` over bytes `start..end` of the field. The core's draft
/// already holds the result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionPick {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

/// What the core offers for drafts.
pub trait DraftsApi: Sized {
    /// The id of the composer draft of `room`, or of the thread under `thread_root` in it.
    /// The same arguments always give the same id.
    fn composer_draft_id(&self, room: &str, thread_root: Option<&str>) -> DraftId;

    /// The draft for `id`; empty when nothing was typed or it was cleared.
    fn draft(&self, id: &DraftId) -> DraftVm;

    /// Apply `edit` to the draft for `id` and return the draft as it is now.
    ///
    /// # Errors
    ///
    /// [`DraftError`] when the edit does not fit the text; the draft is unchanged.
    ///
    /// An edit that leaves the draft empty also forgets its picked mentions.
    fn edit_draft(&self, id: &DraftId, edit: DraftEdit) -> Result<DraftVm, DraftError>;

    /// Forget the draft for `id`: after it is sent, or when its form closes. Its picked
    /// mentions and its attachment go with it.
    fn clear_draft(&self, id: &DraftId);

    /// Put `attachment` on the draft for `id`, in place of any it had, and return the draft.
    fn attach(&self, id: &DraftId, attachment: DraftAttachment) -> DraftVm;

    /// Take the attachment off the draft for `id`, keeping its text: the user removed it, or
    /// it was sent. Returns the draft.
    fn discard_attachment(&self, id: &DraftId) -> DraftVm;

    /// The mention list, for the draft the caret was last reported in.
    fn mentions(&self) -> &Observable<MentionsVm>;

    /// The caret of the field holding draft `id` is at byte `caret` of the draft's text. The
    /// core works out the `@` or `#` being typed there and publishes what matches in
    /// [`Self::mentions`]. When a list of people opens, the room's members need reading: the future does
    /// that and updates the list when it ends. A failed read leaves the list empty.
    fn mention_caret(
        &self,
        s: &Session<SignedIn>,
        id: &DraftId,
        caret: usize,
    ) -> Option<BoxFuture<()>>;

    /// Pick `target` from the open list of draft `id`: the core replaces the `@` or `#` being typed
    /// with their name and a space, remembers whom the name means, and closes the list. `None`
    /// when the list does not offer `target` or the text changed under it.
    fn pick_mention(&self, id: &DraftId, target: &MentionTarget) -> Option<MentionPick>;

    /// The mentions to send with draft `id` as its text is now: every whole-word place a name
    /// picked into it still appears, longer names first, not overlapping, in text order.
    fn outgoing_mentions(&self, id: &DraftId) -> Vec<MentionSpan>;

    /// What to send from draft `id`, in order. `file` is its attachment, to the draft's
    /// thread if it is a thread's. `message` is its text with the blank space round it
    /// removed, [`Self::outgoing_mentions`] moved to match (those in the blank space dropped),
    /// the thread root of a thread's draft, and the message it answers ([`Self::reply`]); with
    /// no text, the attachment is what answers it.
    /// `None` when there is neither.
    fn outgoing(&self, id: &DraftId) -> Option<OutgoingDraft>;

    /// Make draft `id`, a room's composer, answer `event`, a message the open room's timeline
    /// shows, in place of any message it answered. `None`, and nothing changes, for any other
    /// draft or a message not shown.
    fn reply_to(&self, id: &DraftId, event: &EventId) -> Option<ReplyVm>;

    /// The message draft `id` answers, if it answers one. Each room keeps its own.
    fn reply(&self, id: &DraftId) -> Option<ReplyVm>;

    /// Stop answering a message in draft `id`.
    fn cancel_reply(&self, id: &DraftId);

    /// Draft `id` was sent answering `answered`: that reply is done, unless another message
    /// took its place while the send was on its way.
    fn reply_sent(&self, id: &DraftId, answered: &EventId);
}

/// The message a draft answers, and what its "Replying to …" pill says.
#[derive(Clone, PartialEq, Eq)]
pub struct ReplyVm {
    pub event: EventId,
    /// Such as "Replying to Alice: lunch?".
    pub label: Arc<str>,
}

// The label quotes the answered message, which is not for logs.
impl fmt::Debug for ReplyVm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReplyVm")
            .field("event", &self.event)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_error_names_what_is_wrong_with_the_edit() {
        let shown = [
            (DraftError::OutOfRange { len: 12 }, "12 bytes"),
            (DraftError::NotCharBoundary, "inside a character"),
            (DraftError::OverlapsMention, "overlaps another mention"),
        ];
        for (error, cause) in shown {
            let text = error.to_string();
            assert!(text.contains(cause), "{error:?}: {text}");
        }
    }

    fn attachment() -> DraftAttachment {
        DraftAttachment {
            filename: Arc::from("cat.png"),
            bytes: Arc::from(vec![7_u8; 2_400]),
            preview: None,
        }
    }

    #[test]
    fn an_attachment_label_names_the_file_its_size_and_the_keys() {
        assert_eq!(
            attachment().label(),
            "cat.png \u{b7} 2.4 KB \u{b7} Enter to send, Esc to remove"
        );
    }

    #[test]
    fn an_attachment_logs_its_name_and_length_but_not_its_bytes() {
        let logged = format!("{:?}", attachment());
        assert_eq!(
            logged,
            "DraftAttachment { filename: \"cat.png\", bytes: 2400, preview: None }"
        );
    }

    #[test]
    fn a_reply_keeps_the_quoted_message_out_of_logs() {
        let reply = ReplyVm {
            event: EventId::new("$a"),
            label: Arc::from("Replying to Alice: secret plans"),
        };
        let logged = format!("{reply:?}");
        assert!(logged.contains("$a"), "{logged}");
        assert!(!logged.contains("secret"), "{logged}");
    }

    #[test]
    fn only_a_long_paste_becomes_a_file() {
        assert_eq!(
            DraftAttachment::of_long_paste(&"é".repeat(LONG_PASTE_CHARS)),
            None
        );
        let long = "é".repeat(LONG_PASTE_CHARS + 1);
        let file = DraftAttachment::of_long_paste(&long);
        assert_eq!(
            file.as_ref().and_then(DraftAttachment::pasted_text),
            Some(&*long)
        );
        assert_eq!(file.map(|file| file.filename), Some(PASTED_TEXT_NAME.into()));
    }

    #[test]
    fn a_paste_no_message_can_carry_stays_a_file() {
        let file = DraftAttachment::of_long_paste(&"a".repeat(MOST_MESSAGE_BYTES + 1));
        assert!(file.is_some());
        assert_eq!(file.as_ref().and_then(DraftAttachment::pasted_text), None);
    }
}
