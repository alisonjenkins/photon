//! Timeline, receipts, typing, unread and notifications (steps 7 and 8).

use photon_text::tr;
use photon_text::trn;
use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use crate::capabilities::{CanEdit, CanRedact};
use crate::drafts::MentionSpan;
use crate::formatted::FormattedBody;
use crate::ids::{DraftId, EventId, Millis, RoomId, UnsentId, UserId};
use crate::jump::Jump;
use crate::jump::Past;
use crate::links::LinkSpan;
use crate::observable::Observable;
use crate::readers::ReadersRow;
use crate::planned_calls::PlannedCallRow;
use crate::polls::PollRow;
use crate::ringing::CallKind;
use crate::session::{BoxFuture, Session, SignedIn};
use crate::voice_messages::Loudness;
use crate::unreadable::Unlock;

/// What to say of a deleted message whose edits may still be there.
pub const EDITS_LEFT: &str = "The message is deleted, but its edits may still be on the server.";

/// Why a timeline action did not happen, in a form a GUI can match on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineError {
    /// No room is open, so there is no timeline to act on.
    NoRoomOpen,
    /// The homeserver or client refused; the cause is in the core's log.
    Failed { operation: &'static str },
    /// The message is deleted, and what it was edited to may still be on the homeserver.
    EditsLeft,
}

impl fmt::Display for TimelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoRoomOpen => f.write_str(tr!("Open a room first.")),
            Self::Failed { operation } => f.write_str(&tr!(
                "{operation} failed. The log has details.",
                operation = tr(operation)
            )),
            Self::EditsLeft => f.write_str(EDITS_LEFT),
        }
    }
}

impl std::error::Error for TimelineError {}

/// What the user reads when a photo or video was held back for the place it may tell.
pub(crate) const DETAILS_NOT_REMOVED: &str = "Not sent: Photon could not remove the location from \
     this photo or video. To send it as it is, turn that off in Settings, Privacy.";

/// Why [`TimelineApi::send_file`] did not send, in a form a GUI can match on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendFileFailed {
    /// No room is open, so there is nowhere to send the file.
    NoRoomOpen,
    /// The homeserver or client refused; the cause is in the core's log.
    Failed,
    /// The place it was made could not be taken out of a photo or video, so it was not sent.
    DetailsNotRemoved,
}

impl fmt::Display for SendFileFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoRoomOpen => f.write_str(tr!("Open a room first.")),
            Self::Failed => f.write_str(tr!("Sending a file failed. The log has details.")),
            Self::DetailsNotRemoved => f.write_str(DETAILS_NOT_REMOVED),
        }
    }
}

impl std::error::Error for SendFileFailed {}

/// Why [`TimelineApi::edit`] did not change the message, in a form a GUI can match on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditFailed {
    /// No room is open, so there is no message to change.
    NoRoomOpen,
    /// The homeserver or client refused; the cause is in the core's log.
    Failed,
}

impl fmt::Display for EditFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoRoomOpen => f.write_str(tr!("Open a room first.")),
            Self::Failed => f.write_str(tr!("Editing the message failed. The log has details.")),
        }
    }
}

impl std::error::Error for EditFailed {}

/// Why the open thread cannot be shown, in a form a GUI can match on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadFailed {
    /// No room is open, so there is no thread to open.
    NoRoomOpen,
    /// The homeserver or client refused to open it; the cause is in the core's log.
    Failed,
    /// An update did not fit the rows, so they may be stale until the thread is opened again.
    OutOfSync,
}

impl fmt::Display for ThreadFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoRoomOpen => f.write_str(tr!("Open a room first.")),
            Self::Failed => f.write_str(tr!("Opening the thread failed. The log has details.")),
            Self::OutOfSync => f.write_str(tr!("Updating the thread failed. The log has details.")),
        }
    }
}

impl std::error::Error for ThreadFailed {}

/// What the core publishes about the open thread: its root, then its replies.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct ThreadVm {
    /// The room the thread is in; `None` while no thread is open.
    pub room: Option<RoomId>,
    /// The thread's first message; `None` while no thread is open.
    pub root: Option<EventId>,
    /// The root, then the replies, oldest first. No row carries a [`ThreadLink`]: they are in
    /// the thread already.
    pub rows: Arc<[TimelineRow]>,
    /// The thread is open and its messages have not arrived yet.
    pub loading: bool,
    pub failure: Option<ThreadFailed>,
}

// Message text stays out of logs.
impl fmt::Debug for ThreadVm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ThreadVm")
            .field("room", &self.room)
            .field("root", &self.root)
            .field("rows", &self.rows.len())
            .field("loading", &self.loading)
            .field("failure", &self.failure)
            .finish()
    }
}

/// A file to send: its name, its bytes, and where it goes in the open room.
#[derive(Clone, PartialEq, Eq)]
pub struct FileToSend {
    /// The name the receiver sees. A picture when the name says it is one, a file card
    /// otherwise.
    pub filename: String,
    /// The file's content, moved into the send and not copied.
    pub bytes: Vec<u8>,
    /// What to write with it; a blank one is left out.
    pub caption: Option<String>,
    /// The root of the open thread to send it in, or `None` for the room itself.
    pub thread_root: Option<EventId>,
    /// The message it answers, if any.
    pub in_reply_to: Option<EventId>,
}

// The file's content stays out of logs.
impl fmt::Debug for FileToSend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileToSend")
            .field("filename", &self.filename)
            .field("bytes", &self.bytes.len())
            .field("has_caption", &self.caption.is_some())
            .field("thread_root", &self.thread_root)
            .field("in_reply_to", &self.in_reply_to)
            .finish()
    }
}

/// What [`TimelineApi::mark_read`] decided.
#[must_use = "a `Send` carries the future that sends the receipt"]
pub enum MarkRead {
    /// Nothing to send: no room is open, no event is there to mark, the latest is marked
    /// already, or a receipt is on its way.
    Nothing,
    /// The last receipt failed. Ask again at this time, on the clock passed to `mark_read`.
    Wait(Millis),
    /// Run this to send the receipt. It records the outcome in the core.
    Send(BoxFuture<()>),
}

impl fmt::Debug for MarkRead {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Nothing => f.write_str("Nothing"),
            Self::Wait(due) => f.debug_tuple("Wait").field(due).finish(),
            Self::Send(_) => f.write_str("Send(..)"),
        }
    }
}

/// What the core offers for the open room's timeline, history, receipts and typing.
///
/// The room is the one the GUI told the core about with [`Self::show_room`]; once the rooms
/// area moves, that becomes the core's own open room and the methods take ids the core handed
/// out.
pub trait TimelineApi: Sized {
    /// The open room's rows, typing and history state.
    fn timeline(&self) -> &Observable<TimelineVm>;

    /// Follow the timeline of the room with Matrix id `room`, or none. Opening the same room
    /// again starts its timeline afresh.
    fn show_room(&self, room: Option<&str>);

    /// Take what the client has for the open room since the last call: timeline updates and
    /// typing notices. Never blocks; call it once per frame.
    fn pump(&self);

    /// Turn text (from the GUI's own state) into an event id, or `None` when it is not one.
    fn parse_event_id(&self, text: &str) -> Option<EventId>;

    /// Turn text (from the GUI's own state) into a user id, or `None` when it is not one.
    fn parse_user_id(&self, text: &str) -> Option<UserId>;

    /// Send `message` to the open room. It shows up as a local echo; the future resolves once
    /// it is queued. Every call is passed on at once and in order, however many are still
    /// pending; [`TimelineVm::outgoing`] says how they stand.
    fn send(
        &self,
        s: &Session<SignedIn>,
        message: OutgoingMessage,
    ) -> BoxFuture<Result<(), TimelineError>>;

    /// Load older history into the open room. `None` when there is nothing to ask: no room is
    /// open, a request is running, or the start of the room is loaded. Older rows arrive in
    /// [`Self::timeline`].
    fn load_older(&self) -> Option<BoxFuture<()>>;

    /// Send `file` to the open room, or to the open thread named by its `thread_root`. It shows
    /// up as a local echo, and the future resolves once the file is sent.
    fn send_file(
        &self,
        s: &Session<SignedIn>,
        file: FileToSend,
    ) -> BoxFuture<Result<(), SendFileFailed>>;

    /// Send a message whose send failed again, from [`SendStatus::NotSent`] in the open room or
    /// its open thread. It goes out once, before the messages written after it, and its row's
    /// status follows in [`Self::timeline`].
    fn retry_send(
        &self,
        s: &Session<SignedIn>,
        message: &UnsentId,
    ) -> BoxFuture<Result<(), TimelineError>>;

    /// Drop a message whose send failed, from [`SendStatus::NotSent`], or that is still on its
    /// way, from [`TimelineRow::cancel`]. Its row goes. It is never sent; one that was just
    /// going out is deleted for everyone as soon as it has arrived.
    fn delete_unsent(
        &self,
        s: &Session<SignedIn>,
        message: &UnsentId,
    ) -> BoxFuture<Result<(), TimelineError>>;

    /// Delete a message the user may delete. The room can read `reason`; a blank one is left out.
    fn redact(
        &self,
        s: &Session<SignedIn>,
        event: &EventId,
        cap: &CanRedact,
        reason: &str,
    ) -> BoxFuture<Result<(), TimelineError>>;

    /// Replace the text of a message the user may edit with `body`. The new text arrives in
    /// [`Self::timeline`], and the row is marked edited.
    fn edit(
        &self,
        s: &Session<SignedIn>,
        event: &EventId,
        body: String,
        cap: &CanEdit,
    ) -> BoxFuture<Result<(), EditFailed>>;

    /// The open thread's rows, or an empty one while no thread is open.
    fn thread(&self) -> &Observable<ThreadVm>;

    /// Open the thread that starts at `root` in the open room, in place of any open thread.
    /// The future resolves once the client has it open; its rows arrive in [`Self::thread`]
    /// on a later [`Self::pump`]. A failure also shows in [`ThreadVm::failure`]. Showing
    /// another room closes the thread.
    fn open_thread(
        &self,
        s: &Session<SignedIn>,
        root: &EventId,
    ) -> BoxFuture<Result<(), ThreadFailed>>;

    /// Close the open thread, if any. An open still running is then ignored.
    fn close_thread(&self);

    /// Add this account's `key` reaction (an emoji) to `event` in the open room, or take it
    /// back when it is already there. The change arrives in [`Self::timeline`] as the row's
    /// reaction chips.
    fn react(
        &self,
        s: &Session<SignedIn>,
        event: &EventId,
        key: &str,
    ) -> BoxFuture<Result<(), TimelineError>>;

    /// Mark the open room read up to its newest event the server has. `now` is a monotonic
    /// clock that only the caller reads, so a failed receipt is retried after a growing wait.
    fn mark_read(&self, now: Millis) -> MarkRead;

    /// Tell the open room whether the user is typing in draft `id`, when that is due: a start
    /// once the draft holds text, again every 3 s while its text keeps changing, and a stop once
    /// it is empty. Call it after each change to the draft; unchanged text says nothing. `now` is
    /// a monotonic clock that only the caller reads. Another draft than last time starts afresh,
    /// and the old room's notice runs out on its own. `None` when nothing is due, or `id` is not
    /// a draft of the open room. A notice is a hint: a failure is logged and not retried.
    fn notice_typing(&self, id: &DraftId, now: Millis) -> Option<BoxFuture<()>>;

    /// Tell the core whether the user can see the app. While they cannot, they read nothing:
    /// losing focus with no "New messages" line showing moves the line after the newest
    /// message, so what arrives meanwhile shows as new.
    fn focus_changed(&self, focused: bool);
}

/// A message to send: its text, and where it goes in the open room.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutgoingMessage {
    pub body: String,
    /// The root of the thread to reply in, or `None` for the room itself.
    pub thread_root: Option<EventId>,
    /// The message this answers. Ignored inside a thread.
    pub in_reply_to: Option<EventId>,
    /// The people the body mentions, by where their names sit in it.
    pub mentions: Vec<MentionSpan>,
    pub style: MessageStyle,
}

/// How a message's text goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MessageStyle {
    /// Something the sender does: "* Alice waves".
    Action,
    /// With its Markdown as formatting.
    #[default]
    Markdown,
    /// As it is written.
    Plain,
    /// With its Markdown as formatting, and without notifying anyone, mentioned or not.
    Silent,
}

impl OutgoingMessage {
    /// A plain message to the room itself.
    #[must_use]
    pub fn text(body: impl Into<String>) -> Self {
        Self {
            body: body.into(),
            ..Self::default()
        }
    }
}

/// How the user's sends stand. Kept across rooms: a send outlives the room it started in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutgoingStatus {
    /// Sends asked for that the client has not yet accepted.
    pub pending: usize,
    /// Sends the client has accepted.
    pub sent: u64,
    /// Why the latest failed send failed. Cleared by the next send that succeeds, not by
    /// asking again.
    pub error: Option<TimelineError>,
}

/// What a row is, which decides how it is drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RowKind {
    /// Something someone said, under their name.
    #[default]
    Message,
    /// A membership or profile change: one muted line, no sender header.
    State,
    /// Someone started a call: one line, with Join while the call is going.
    Call,
    /// The room was created: a [`RowKind::State`] line that a run of setup changes after it is
    /// summed up by.
    Created,
    /// A message that was deleted: one muted line, folded with others like it.
    Deleted,
}

impl RowKind {
    /// A one-line room notice, folded with others like it.
    #[must_use]
    pub const fn is_state(self) -> bool {
        matches!(self, Self::State | Self::Created)
    }
}

/// Where one of the user's own messages stands, when it is not delivered yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendStatus {
    Sending,
    /// A file on its way to the homeserver, with how much of it has gone in percent.
    Uploading(u8),
    /// Its send failed; the user can retry or delete it.
    NotSent(Unsent),
}

impl SendStatus {
    /// The words under the message.
    #[must_use]
    pub fn label(&self) -> Cow<'static, str> {
        match self {
            Self::Sending => "sending".into(),
            Self::Uploading(percent) => tr!("uploading {percent}%", percent = percent).into(),
            Self::NotSent(_) => tr!("not sent").into(),
        }
    }
}

/// A message or file whose send failed.
///
/// It is kept, over restarts too, until [`TimelineApi::retry_send`] sends it or
/// [`TimelineApi::delete_unsent`] drops it, and the messages written after it in the room wait
/// for that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsent {
    pub message: UnsentId,
    pub reason: NotSentReason,
}

/// Why a message was not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotSentReason {
    /// The homeserver did not answer; the core tries again by itself.
    Unreachable,
    /// The homeserver no longer takes this sign-in.
    SignInExpired,
    /// The user may not send this here.
    Refused,
    TooLarge,
    /// Someone in the room has a device they have not verified.
    UnverifiedDevices,
    /// Someone the user had verified has a new identity.
    IdentityChanged,
    /// This device must be verified first.
    VerifyThisDevice,
    /// The file is no longer on this device.
    FileMissing,
    /// Anything else; the cause is in the core's log.
    Other,
}

impl NotSentReason {
    /// The sentence that says why. Every GUI words it the same way.
    #[must_use]
    pub fn why(self) -> &'static str {
        match self {
            Self::Unreachable => tr!("The homeserver can't be reached. Photon keeps trying."),
            Self::SignInExpired => tr!("Your sign-in has expired."),
            Self::Refused => tr!("You don't have permission to send this here."),
            Self::TooLarge => tr!("It is too large for the homeserver."),
            Self::UnverifiedDevices => tr!("Someone here has a device they haven't verified."),
            Self::IdentityChanged => tr!("The identity of someone you verified has changed."),
            Self::VerifyThisDevice => tr!("Verify this device first."),
            Self::FileMissing => tr!("The file is no longer on this device."),
            Self::Other => tr!("The log has details."),
        }
    }
}

/// Why a message may not be from who it says, or was not private.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustIssue {
    /// Its key came from somewhere that does not show who made it, such as an old backup.
    KeySource,
    /// The device it came from is not known, or was deleted since.
    UnknownDevice,
    /// The sender has not verified the device it came from.
    UnsignedDevice,
    /// This account has not verified the sender.
    UnverifiedSender,
    /// The sender's identity changed since this account verified them.
    IdentityChanged,
    /// The device it came from belongs to someone other than the sender.
    WrongSender,
    /// It was sent without encryption, in a room that is encrypted.
    NotEncrypted,
}

impl TrustIssue {
    /// The few words beside the message. Every GUI words it the same way.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::KeySource => tr!("Sender not confirmed"),
            Self::UnknownDevice => tr!("Unknown device"),
            Self::UnsignedDevice => tr!("Unverified device"),
            Self::UnverifiedSender => tr!("Unverified sender"),
            Self::IdentityChanged => tr!("Identity changed"),
            Self::WrongSender => tr!("Sender mismatch"),
            Self::NotEncrypted => tr!("Not encrypted"),
        }
    }

    /// The sentence that explains it.
    #[must_use]
    pub fn why(self) -> &'static str {
        match self {
            Self::KeySource => {
                tr!("The key for this message came from a backup or another device, so who sent it \
                 can't be confirmed.")
            }
            Self::UnknownDevice => {
                tr!("This message came from a device that is unknown or has been deleted.")
            }
            Self::UnsignedDevice => {
                tr!("This message came from a device its owner has not verified.")
            }
            Self::UnverifiedSender => tr!("You have not verified the person who sent this message."),
            Self::IdentityChanged => {
                tr!("The sender's identity has changed since you verified them.")
            }
            Self::WrongSender => {
                tr!("The device this message came from does not belong to the person it names.")
            }
            Self::NotEncrypted => {
                tr!("This message was not encrypted, though the room is. The homeserver could read it.")
            }
        }
    }

    /// Whether to warn. The other issues are common and usually harmless, so a GUI says them
    /// quietly.
    #[must_use]
    pub const fn is_warning(self) -> bool {
        !matches!(self, Self::KeySource | Self::UnverifiedSender)
    }
}

/// A picture or file in a message. `key` names the uploaded file; a GUI that fetches the
/// bytes asks for them by that key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attachment {
    /// A picture to show. The sizes are what the sender said, when they said.
    Image {
        /// Its file name, or the sender's caption when there is one.
        name: Arc<str>,
        key: Arc<str>,
        width: Option<u32>,
        height: Option<u32>,
        /// It is animated: [`PictureSize::Moving`](crate::media::PictureSize) plays it.
        moves: bool,
    },
    /// A sticker: a small picture that is the whole message, so a row with one has no body to
    /// draw.
    Sticker {
        /// What it shows, in words.
        name: Arc<str>,
        key: Arc<str>,
        /// It may be animated: [`PictureSize::Moving`](crate::media::PictureSize) plays it,
        /// or says that it is still.
        moves: bool,
    },
    /// A voice message, which [`VoiceMessagesApi`](crate::voice_messages::VoiceMessagesApi)
    /// plays where it can; elsewhere it is a file to save.
    Voice {
        name: Arc<str>,
        size: Option<u64>,
        key: Arc<str>,
        /// How long it plays, if the sender said.
        length: Option<Duration>,
        /// How loud it is from start to end, each from 0 to 1. Empty when the sender did not
        /// say.
        loudness: Arc<[Loudness]>,
    },
    /// A video, which [`VideosApi`](crate::videos::VideosApi) plays where it can; elsewhere it
    /// is a file to save.
    Video {
        name: Arc<str>,
        /// In bytes, if the sender said.
        size: Option<u64>,
        key: Arc<str>,
        /// What was written with it.
        caption: Option<Arc<str>>,
        /// How large its pictures are, if the sender said.
        width: Option<u32>,
        height: Option<u32>,
        /// How long it plays, if the sender said.
        length: Option<Duration>,
        /// The sender sent a picture of it, which
        /// [`PictureSize::Thumbnail`](crate::media::PictureSize) gives. Without one there is
        /// none to show until it plays.
        pictured: bool,
    },
    /// A sound file that is no voice message, such as a song, which plays as a video does.
    Audio {
        name: Arc<str>,
        /// In bytes, if the sender said.
        size: Option<u64>,
        key: Arc<str>,
        /// What was written with it.
        caption: Option<Arc<str>>,
        /// How long it plays, if the sender said.
        length: Option<Duration>,
    },
    /// A file to name. Sound and videos too large to play are files too.
    File {
        name: Arc<str>,
        size: Option<u64>,
        key: Arc<str>,
        /// What was written with it.
        caption: Option<Arc<str>>,
    },
}

/// One reaction key under a message, and how many people used it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionChip {
    pub key: Arc<str>,
    /// Such as "thumbs-up 2".
    pub label: Arc<str>,
    /// This account is one of them, so pressing the chip takes the reaction back.
    pub mine: bool,
    /// Who they are, in words: "You, Bob and Carol reacted with :+1:".
    pub who: Arc<str>,
}

/// The way into a thread from its root, or from a reply that a room shows among its messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadLink {
    pub root: EventId,
    /// Such as "2 replies", or "In a thread" on a reply.
    pub label: Arc<str>,
}

/// What a user may do to a message besides answering, changing or deleting it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MessageActs {
    /// Send it on to other rooms ([`crate::forward`]).
    pub forward: bool,
    /// Ring the other person of a call that nobody took ([`CallBack`]).
    pub call_back: Option<CallBack>,
    /// It will not decrypt, and this may help.
    pub unlock: Option<Unlock>,
    /// It is hidden for a word in it, and can be shown ([`crate::hidden_words`]).
    pub uncover: bool,
    /// Report it to whoever runs the homeserver ([`crate::report`]).
    pub report: bool,
}

/// A way to call from the line of the chat's last call, when that call did not take place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallBack {
    /// What the call that did not take place was for, so this one is for the same.
    pub kind: CallKind,
    /// This account made that call too.
    pub again: bool,
}

impl CallBack {
    /// The words on its button.
    #[must_use]
    pub fn label(self) -> &'static str {
        if self.again { tr!("Call again") } else { tr!("Call back") }
    }
}

/// One line of the conversation, formatted and ready to draw.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts about one row, each read on its own by a GUI"
)]
#[derive(Clone, PartialEq, Eq)]
pub struct TimelineRow {
    /// Stable while the item goes from local echo to sent.
    pub id: Arc<str>,
    /// The server's event id; `None` for a local echo.
    pub event_id: Option<EventId>,
    /// The sender's display name, or their user id when they have none.
    pub sender: Arc<str>,
    /// Who sent it, so clicking the name or picture can open their card (spec 018).
    pub sender_id: UserId,
    /// The sender's picture in this room, once their profile has one: a key that
    /// [`crate::media::MediaApi::picture`] takes.
    pub avatar: Option<Arc<str>>,
    /// `HH:MM`, where this machine is.
    pub time: Arc<str>,
    pub body: Arc<str>,
    /// Set for the user's own messages in flight.
    pub status: Option<SendStatus>,
    /// Set while one of the user's own messages is on its way, to call it off with
    /// [`TimelineApi::delete_unsent`].
    pub cancel: Option<UnsentId>,
    /// The day this message opens, such as "Tuesday 14 November 2023" where this machine
    /// is, when it is the first message after a date divider.
    pub day: Option<Arc<str>>,
    /// The thread this message starts, when it has replies, or is in.
    pub thread: Option<ThreadLink>,
    /// The message this one answers, such as "Alice: lunch?".
    pub quote: Option<Arc<str>>,
    /// The message `quote` is about, to go to on a press.
    pub quoted: Option<EventId>,
    /// In the order each was first used.
    pub reactions: Arc<[ReactionChip]>,
    pub edited: bool,
    /// Present when this account sent it as text and the server has it, so its text can be
    /// changed.
    pub edit: Option<CanEdit>,
    /// Present when the user may delete the message.
    pub redact: Option<CanRedact>,
    /// What else the user may do to the message.
    pub acts: MessageActs,
    pub attachment: Option<Attachment>,
    /// The poll, drawn in place of [`Self::body`], which only names it.
    pub poll: Option<PollRow>,
    /// The planned call, drawn in place of [`Self::body`], which only names it.
    pub planned_call: Option<PlannedCallRow>,
    pub kind: RowKind,
    /// Someone else's message that mentions the user.
    pub mentions_me: bool,
    /// The people and `@room` the body mentions, to draw as pills: byte ranges of `body`,
    /// sorted and apart.
    pub mentions: Arc<[MentionSpan]>,
    /// The links in `body`, to underline and open on a press: byte ranges, sorted and apart.
    pub links: Arc<[LinkSpan]>,
    /// The message as its sender formatted it, when `body` cannot show that; draw it in
    /// `body`'s place.
    pub formatted: Option<FormattedBody>,
    /// Why the message may not be from `sender`, or was not private. `None` when nothing is
    /// known to be wrong.
    pub trust: Option<TrustIssue>,
    /// Who has read up to this message and no further.
    pub readers: Option<ReadersRow>,
    /// The message goes on from the row before it: the same person sent it soon after, so a GUI
    /// may leave out their name and picture.
    pub continues: bool,
}

// Message text stays out of logs: a derived `Debug` would print `body` and `quote`.
impl fmt::Debug for TimelineRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimelineRow")
            .field("id", &self.id)
            .field("event_id", &self.event_id)
            .field("time", &self.time)
            .field("status", &self.status)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// Why the timeline cannot be trusted right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineFailure {
    /// An update did not fit the rows, so they may be stale until the next reset.
    OutOfSync,
}

impl fmt::Display for TimelineFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfSync => f.write_str(tr!("Updating the timeline failed. The log has details.")),
        }
    }
}

impl std::error::Error for TimelineFailure {}

/// What the core publishes about the open room's timeline.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts about the room's state, each read on its own by a GUI"
)]
#[derive(Clone, PartialEq, Eq, Default)]
pub struct TimelineVm {
    /// The open room; `None` before one is open.
    pub room: Option<RoomId>,
    /// Oldest first.
    pub rows: Arc<[TimelineRow]>,
    /// Display names of the others typing, in the order the homeserver gave them.
    pub typing: Arc<[Arc<str>]>,
    /// The start of the room is loaded.
    pub at_start: bool,
    /// Older history is being loaded.
    pub loading_older: bool,
    /// The latest request for older history failed.
    pub older_failed: bool,
    /// The newest event the homeserver has taken a read receipt for from this account.
    pub read_up_to: Option<EventId>,
    /// The latest read receipt failed; it is sent again after a wait.
    pub receipt_failed: bool,
    /// The message the "New messages" line goes above: the first one from someone else
    /// after where the user had read up to when the room opened. `None` when nothing is new.
    pub new_messages_line: Option<EventId>,
    /// How many messages from someone else came in from the line on.
    pub new_messages: usize,
    pub failure: Option<TimelineFailure>,
    pub outgoing: OutgoingStatus,
    /// Runs of room notices to show folded under one summary line, in row order.
    pub folds: Arc<[NoticeFold]>,
    /// Set while the timeline shows the room around an older message, not its newest ones.
    pub past: Option<Past>,
    /// The message last gone to in this room.
    pub jump: Option<Jump>,
    /// An older message is being looked for.
    pub finding: bool,
    /// The user went from a reply to the message it answers, and can go back to the reply:
    /// [`JumpApi::back_to_reply`](crate::jump::JumpApi::back_to_reply).
    pub back: bool,
}

impl TimelineVm {
    /// Whether a GUI showing the oldest row, or near it, should ask for older history with no
    /// word from the person. After a failure it is theirs to ask again.
    #[must_use]
    pub const fn wants_older(&self) -> bool {
        self.room.is_some() && !self.at_start && !self.loading_older && !self.older_failed
    }
}

/// A run of room notices, or of deleted messages, all on one day, that a GUI shows as one
/// summary line, such as "Lace joined, rodji left and 3 more", until the person opens it.
#[derive(Clone, PartialEq, Eq)]
pub struct NoticeFold {
    /// The id of the run's first row, which also names the fold.
    pub first: Arc<str>,
    /// How many rows the run holds, from `first` on.
    pub len: usize,
    pub summary: Arc<str>,
}

// The summary holds names and room details, which are not for logs.
impl fmt::Debug for NoticeFold {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NoticeFold")
            .field("first", &self.first)
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}

/// One entry of a timeline once its notice runs are folded.
#[derive(Debug, PartialEq, Eq)]
pub enum Folded<'a, R> {
    Row(&'a R),
    /// A fold's summary; when `open`, the run's rows follow it.
    Fold { fold: &'a NoticeFold, open: bool },
}

/// The words on the pill that jumps up to the "New messages" line, for `count` messages from
/// the line on; `None` when nothing is new. Every GUI words it the same way.
#[must_use]
pub fn new_messages_pill(count: usize) -> Option<String> {
    match count {
        0 => None,
        count => Some(trn!(count, "↑  1 new message", "↑  {n} new messages")),
    }
}

/// Who else is typing, in words; `None` when nobody is. Every GUI words it the same way.
///
/// "Alice is typing…", "Alice and Bob are typing…", "Alice, Bob and Carol are typing…" or
/// "Alice, Bob and 3 others are typing…".
#[must_use]
pub fn typing_line<S: AsRef<str>>(names: &[S]) -> Option<String> {
    match names {
        [] => None,
        [one] => Some(tr!("{one} is typing…", one = one.as_ref())),
        [one, two] => Some(tr!(
            "{one} and {two} are typing…",
            one = one.as_ref(),
            two = two.as_ref()
        )),
        [one, two, three] => Some(tr!(
            "{one}, {two} and {three} are typing…",
            one = one.as_ref(),
            two = two.as_ref(),
            three = three.as_ref()
        )),
        [one, two, rest @ ..] => Some(tr!(
            "{one}, {two} and {more} others are typing…",
            one = one.as_ref(),
            two = two.as_ref(),
            more = rest.len()
        )),
    }
}

/// `rows` laid out with each of `folds` standing for the rows it holds.
///
/// A fold's rows are left out unless `is_open` says the person opened it. `id` reads a row's
/// id. A fold whose first row is missing, or that runs past the end, is drawn as plain rows.
pub fn folded<'a, R>(
    rows: &'a [R],
    id: impl Fn(&R) -> &str,
    folds: &'a [NoticeFold],
    is_open: impl Fn(&str) -> bool,
) -> Vec<Folded<'a, R>> {
    let mut out = Vec::with_capacity(rows.len());
    let mut at = 0;
    while let Some(row) = rows.get(at) {
        let fold = folds
            .iter()
            .find(|fold| *fold.first == *id(row))
            .filter(|fold| fold.len > 0 && at.saturating_add(fold.len) <= rows.len());
        let Some(fold) = fold else {
            out.push(Folded::Row(row));
            at = at.saturating_add(1);
            continue;
        };
        let open = is_open(&fold.first);
        out.push(Folded::Fold { fold, open });
        let end = at.saturating_add(fold.len);
        if open {
            out.extend(rows.get(at..end).unwrap_or_default().iter().map(Folded::Row));
        }
        at = end;
    }
    out
}

// Names of people typing are not for logs.
impl fmt::Debug for TimelineVm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimelineVm")
            .field("room", &self.room)
            .field("rows", &self.rows.len())
            .field("typing", &self.typing.len())
            .field("at_start", &self.at_start)
            .field("loading_older", &self.loading_older)
            .field("older_failed", &self.older_failed)
            .field("read_up_to", &self.read_up_to)
            .field("receipt_failed", &self.receipt_failed)
            .field("new_messages_line", &self.new_messages_line)
            .field("new_messages", &self.new_messages)
            .field("failure", &self.failure)
            .field("outgoing", &self.outgoing)
            .field("folds", &self.folds.len())
            .field("past", &self.past)
            .field("jump", &self.jump)
            .field("finding", &self.finding)
            .field("back", &self.back)
            .finish()
    }
}

/// One notification to show: a room the user is not reading has something new.
///
/// The core decides what notifies (from the homeserver's unread counts) and writes the words;
/// the frontend shows it however its platform does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationVm {
    /// The room to open when the notification is clicked.
    pub room: RoomId,
    /// The room's name.
    pub title: String,
    /// What happened, ready to show.
    pub body: String,
    /// What happened, for frontends that react beyond showing it (a mention sound).
    pub kind: NotificationKind,
}

/// What a [`NotificationVm`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationKind {
    /// Someone mentioned the user.
    Mention,
    /// The user was invited to the room.
    Invite,
    /// This many messages are unread that notify.
    Messages(u64),
    /// Someone started a call in the room.
    Call,
    /// Someone the user waited for, who is in the room, came online.
    Online,
    /// Someone offers a file straight from their computer.
    File,
    /// Someone reacted to a message of the user's.
    Reaction,
    /// The user asked to be reminded of a message now.
    Reminder,
    /// Someone removed the user from the room, or banned them. It can't be opened.
    Removed,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fold(first: &str, len: usize) -> NoticeFold {
        NoticeFold {
            first: first.into(),
            len,
            summary: "Lace joined and 2 more".into(),
        }
    }

    fn keys(entries: &[Folded<'_, &str>]) -> Vec<String> {
        entries
            .iter()
            .map(|entry| match entry {
                Folded::Row(row) => (**row).to_owned(),
                Folded::Fold { fold, open } => format!("fold({}, open={open})", fold.first),
            })
            .collect()
    }

    #[test]
    fn a_closed_fold_stands_for_its_rows_and_an_open_one_shows_them() {
        let rows = ["m0", "s0", "s1", "s2", "m1"];
        let folds = [fold("s0", 3)];
        let closed = folded(&rows, |row| row, &folds, |_| false);
        assert_eq!(keys(&closed), ["m0", "fold(s0, open=false)", "m1"]);
        let open = folded(&rows, |row| row, &folds, |key| key == "s0");
        assert_eq!(
            keys(&open),
            ["m0", "fold(s0, open=true)", "s0", "s1", "s2", "m1"]
        );
    }

    #[test]
    fn a_fold_that_does_not_fit_the_rows_is_left_out() {
        let rows = ["m0", "s0", "s1"];
        let folds = [fold("s0", 3), fold("gone", 1), fold("m0", 0)];
        assert_eq!(
            keys(&folded(&rows, |row| row, &folds, |_| false)),
            ["m0", "s0", "s1"]
        );
    }

    #[test]
    fn a_fold_keeps_its_summary_out_of_logs() {
        let logged = format!("{:?}", fold("s0", 3));
        assert!(!logged.contains("Lace"), "{logged}");
        assert!(logged.contains("s0") && logged.contains("len: 3"), "{logged}");
    }

    fn row(body: &str) -> TimelineRow {
        TimelineRow {
            id: "item-1".into(),
            event_id: Some(EventId::new("$a:example.org")),
            sender: "Alice".into(),
            sender_id: UserId::new("@alice:example.org"),
            avatar: None,
            time: "09:05".into(),
            body: body.into(),
            status: None,
            cancel: None,
            day: None,
            thread: None,
            quote: Some(format!("Bob: {body}").into()),
            quoted: None,
            reactions: Arc::from([]),
            edited: false,
            edit: None,
            redact: None,
            acts: MessageActs::default(),
            attachment: None,
            poll: None,
            planned_call: None,
            kind: RowKind::Message,
            mentions_me: false,
            mentions: Arc::from([]),
            links: Arc::from([]),
            formatted: None,
            trust: None,
            readers: None,
            continues: false,
        }
    }

    #[test]
    fn debug_of_a_row_and_a_view_model_hides_message_text_and_names() {
        let vm = TimelineVm {
            rows: Arc::from([row("the secret plan")]),
            typing: Arc::from([Arc::<str>::from("Carol")]),
            ..TimelineVm::default()
        };
        let shown = format!("{vm:?} {:?}", row("the secret plan"));
        assert!(!shown.contains("secret plan"), "{shown}");
        assert!(!shown.contains("Carol"), "{shown}");
        assert!(shown.contains("TimelineVm"), "{shown}");
        assert!(shown.contains("TimelineRow"), "{shown}");
    }

    #[test]
    fn only_state_and_created_rows_are_room_notices() {
        assert!(RowKind::State.is_state());
        assert!(RowKind::Created.is_state());
        assert!(!RowKind::Message.is_state());
        assert!(!RowKind::Call.is_state());
        assert!(!RowKind::Deleted.is_state());
    }

    #[test]
    fn older_history_is_wanted_only_when_a_load_could_bring_more() {
        let open = TimelineVm {
            room: Some(RoomId::new("!r:example.org")),
            ..TimelineVm::default()
        };
        assert!(open.wants_older());
        assert!(!TimelineVm::default().wants_older(), "no room is open");
        for (vm, why) in [
            (TimelineVm { at_start: true, ..open.clone() }, "at the start"),
            (TimelineVm { loading_older: true, ..open.clone() }, "already loading"),
            (TimelineVm { older_failed: true, ..open }, "after a failure"),
        ] {
            assert!(!vm.wants_older(), "{why}");
        }
    }

    #[test]
    fn a_timeline_error_names_its_cause() {
        assert!(
            TimelineError::NoRoomOpen
                .to_string()
                .contains("Open a room")
        );
        let failed = TimelineError::Failed { operation: "Send" };
        assert!(failed.to_string().contains("Send failed"));
    }

    #[test]
    fn a_timeline_failure_says_the_timeline_is_out_of_date() {
        let text = TimelineFailure::OutOfSync.to_string();
        assert!(text.contains("Updating the timeline failed"), "{text}");
    }

    #[test]
    fn a_send_status_says_what_it_is() {
        assert_eq!(SendStatus::Sending.label(), "sending");
        assert_eq!(SendStatus::Uploading(42).label(), "uploading 42%");
        let unsent = Unsent {
            message: UnsentId::new("t1"),
            reason: NotSentReason::TooLarge,
        };
        assert_eq!(SendStatus::NotSent(unsent).label(), "not sent");
    }

    #[test]
    fn edit_and_thread_failures_say_what_failed() {
        let texts: Vec<String> = [
            EditFailed::NoRoomOpen.to_string(),
            EditFailed::Failed.to_string(),
            ThreadFailed::NoRoomOpen.to_string(),
            ThreadFailed::Failed.to_string(),
            ThreadFailed::OutOfSync.to_string(),
        ]
        .into();
        assert_eq!(
            texts,
            [
                "Open a room first.",
                "Editing the message failed. The log has details.",
                "Open a room first.",
                "Opening the thread failed. The log has details.",
                "Updating the thread failed. The log has details.",
            ]
        );
    }

    #[test]
    fn debug_of_a_thread_hides_message_text() {
        let vm = ThreadVm {
            root: Some(EventId::new("$a:example.org")),
            rows: Arc::from([row("the secret plan")]),
            loading: true,
            ..ThreadVm::default()
        };
        let shown = format!("{vm:?}");
        assert!(!shown.contains("secret plan"), "{shown}");
        assert!(shown.contains("rows: 1"), "{shown}");
        assert!(shown.contains("loading: true"), "{shown}");
        assert!(shown.contains("$a:example.org"), "{shown}");
    }

    #[test]
    fn the_new_messages_pill_counts_the_new_messages() {
        assert_eq!(new_messages_pill(0), None);
        assert_eq!(new_messages_pill(1).as_deref(), Some("↑  1 new message"));
        assert_eq!(new_messages_pill(7).as_deref(), Some("↑  7 new messages"));
    }

    #[test]
    fn typing_names_up_to_three_people_then_counts_the_rest() {
        let none: [&str; 0] = [];
        assert_eq!(typing_line(&none), None);
        assert_eq!(typing_line(&["Alice"]).as_deref(), Some("Alice is typing…"));
        assert_eq!(
            typing_line(&["Alice", "Bob"]).as_deref(),
            Some("Alice and Bob are typing…")
        );
        assert_eq!(
            typing_line(&["Alice", "Bob", "Carol"]).as_deref(),
            Some("Alice, Bob and Carol are typing…")
        );
        assert_eq!(
            typing_line(&["Alice", "Bob", "Carol", "Dan", "Eve"]).as_deref(),
            Some("Alice, Bob and 3 others are typing…")
        );
    }
}
