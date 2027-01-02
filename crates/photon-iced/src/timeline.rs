//! The open room's timeline: each message's sender, time and text, oldest first.
//!
//! Room changes (joins, renames, calls) are quiet one-line notices, and a long run of them is
//! folded into one summary line that opens on a press. A new day starts under a divider, and
//! a message that mentions this account is lit.
//!
//! A message's picture shows as a thumbnail that opens the viewer; its action bar saves or
//! opens a message's picture or file.
//!
//! A message with replies links to its thread. While a thread of the open room is open, the
//! area shows it instead: its root, then its replies, with a way back to the room.

use std::cell::Cell;
use std::collections::HashSet;

use iced::time::Instant;
use iced::Widget as _;
use std::sync::Arc;

use iced::advanced::widget::Operation;
use iced::advanced::widget::operation;
use iced::advanced::widget::operation::Outcome;
use iced::widget::{
    Column, button, column, container, image, mouse_area, rich_text, row, rule, scrollable,
    space, span, stack, text,
};
use iced::widget::sensor;
use iced::widget::tooltip;
use iced::{Element, Font, Rectangle, Size, Theme, Vector, font};
use photon_api::capabilities::{CanEdit, CanRedact};
use photon_api::drafts::MentionSpan;
use photon_api::formatted::FormattedBody;
use photon_api::frontend::TimelineView;
use photon_api::keymap::Action;
use photon_api::keymap::KeymapVm;
use photon_api::media::{MediaKey, PictureSize};
use photon_api::links::COMMAND_SCHEME;
use photon_api::links::LinkSpan;
use photon_api::parts::{RowActions, RowParts};
use photon_api::room_files::RoomFile;
use photon_api::rooms::badge_text;
use photon_api::show_media::ShowMediaVm;
use photon_api::strings::MessageId;
use photon_api::timeline::CallBack;
use photon_api::timeline::{
    Attachment, Folded, NoticeFold, ReactionChip, RowKind, SendStatus, ThreadLink, ThreadVm,
    TimelineRow, TimelineVm, TrustIssue, folded, new_messages_pill,
};
use photon_api::games::in_steam;
use photon_api::link_previews::LinkPreview;
use photon_api::link_previews::LinkPreviewsVm;
use photon_api::link_previews::previewed_link;
use photon_api::readers::ReadersRow;
use photon_api::planned_calls::PlannedCallRow;
use photon_api::polls::PollRow;
use photon_api::emoji::QUICK_REACTIONS;
use photon_api::emoji::QuickReactions;
use photon_api::{EventId, RoomId, UnsentId, UserId};
use photon_text::tr;
use photon_text::trn;

use crate::arrival;
use crate::arrival::Arrival;
use crate::encryption::Words;
use crate::field::text_input;
use crate::finger_tap::finger_tap;
use crate::fling::fling;
use crate::focusable_button::focusable_button;
use crate::emoticon;
use crate::formatted;
use crate::forward::ForwardMsg;
use crate::icons::Icon;
use crate::line_place::LinePlace;
use crate::long_message::SHOW_ALL;
use crate::long_message::SHOW_LESS;
use crate::long_message::long_message;
use crate::long_message::may_be_long;
use crate::own_windows;
use crate::report::ReportMsg;
use crate::look;
use crate::edits::EditsMsg;
use crate::room_bar::Tool;
use crate::source::SourceMsg;
use crate::hidden_pictures::HIDE;
use crate::hidden_pictures::HiddenPictures;
use crate::hidden_pictures::show_label;
use crate::hidden_words;
use crate::image_viewer::{ViewerMsg, fit_within};
use crate::jump;
use crate::jump_date::JumpDateMsg;
use crate::jump::JumpMsg;
use crate::jump::Land;
use crate::jump::Landing;
use crate::playing::Clock;
use crate::playing::playing;
use crate::media::{FilesMsg, Pictures, Shown, Wanted};
use crate::mentions::{disc_style, initial};
use crate::near_rows::NearRows;
use crate::near_rows::Row;
use crate::near_rows::Rows;
use crate::near_rows::Versions;
use crate::near_rows::key;
use crate::passing_day::Days;
use crate::picture_menu;
use crate::picture_menu::PictureMenuMsg;
use crate::readers;
use crate::thread_window::ThreadWindowMsg;
use crate::video_messages::VideosArea;
use crate::voice_messages::VoiceMessagesArea;
use crate::link_previews;
use crate::pins::PinsArea;
use crate::read_aloud::ReadAloudArea;
use crate::translations::TranslationsArea;
use crate::room_files::FILES;
use crate::room_files::RoomFilesMsg;
use crate::planned_calls;
use crate::polls;
use crate::room_info::RoomInfoMsg;
use crate::remind::REMIND_ME;
use crate::remind::RemindMsg;
use crate::saved::SavedArea;
use crate::search::SearchMsg;
use crate::selection::SELECT;
use crate::selection::SelectionArea;
use crate::selection::SelectionMsg;
use crate::shell::Message;
use crate::text_file::file_line;
use crate::transfers;
use crate::trust;
use crate::thread_list::ThreadListMsg;
use crate::thread_window;
use crate::thread_window::OwnWindow;
use crate::typing::typing_view;
use crate::unreadable;
use crate::unsent;

/// The box a message's picture is drawn inside, in logical pixels.
pub const THUMBNAIL_BOX: Size = Size::new(480.0, 360.0);

/// What goes before the name of a picture that plays while the pointer is on its message.
pub const MOVES: &str = "▶ ";

/// How wide the names of who reacted may grow before they wrap, in logical pixels.
const WHO_WIDTH: f32 = 280.0;

/// The largest a sticker is drawn, in logical pixels.
const STICKER_BOX: Size = Size::new(192.0, 192.0);

/// The memory that the pictures of messages may take in one list of messages. Those near the
/// view are far from filling it, so what was scrolled past lately is still there.
const MOST_PICTURE_BYTES: usize = 48 * 1024 * 1024;

/// The label of the button that opens and closes a message's action bar.
pub const ACTIONS_LABEL: &str = "⋯";

/// The height of a message's name line, which holds its action bar when that is open.
const BAR_HEIGHT: f32 = 24.0;

/// The least height of a message that goes on from the one above, whose actions fit in it.
const GOES_ON_HEIGHT: f32 = 22.0;
/// The room such a message leaves at its end for its actions, so they cover none of its words.
const GOES_ON_END: f32 = 100.0;

/// Between two lines of the messages.
const LINE_GAP: u16 = 4;
/// Above a message that shows who wrote it, which sets one person's messages apart from the
/// next one's.
const GROUP_GAP: u16 = 8;

/// The room a compact message leaves at its end for its "⋯".
const COMPACT_END: f32 = 32.0;

/// The widest a name gets beside a compact message.
const COMPACT_NAME: f32 = 160.0;

/// What the timeline reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimelineMsg {
    /// The pointer moved onto the row with this id.
    Hover(Arc<str>),
    /// A message with these pictures, custom emoji and stickers came near the view.
    PicturesNear(Arc<[Wanted]>),
    /// The pointer left the row with this id.
    Unhover(Arc<str>),
    /// Open or close the action bar of the row with this id, from the keyboard or a click.
    ToggleActions(Arc<str>),
    /// Open or close the action menu of the row with this id, from its bar's "⋯".
    ToggleMenu(Arc<str>),
    /// Close the action menu of the row with this id, if it is open: a click outside it.
    CloseMenu(Arc<str>),
    /// Add this account's `key` reaction to `event`, or take it back.
    React { event: EventId, key: Arc<str> },
    /// Answer `event`, which `sender` sent, in the composer.
    Reply { event: EventId, sender: Arc<str> },
    /// Change the text of `event`, which says `body`, in the composer.
    Edit {
        event: EventId,
        body: Arc<str>,
        cap: CanEdit,
    },
    /// Ask whether to delete `event`, whose text begins `preview`.
    AskDelete {
        event: EventId,
        preview: Arc<str>,
        cap: CanRedact,
    },
    /// The delete card's Delete: delete the message it shows.
    ConfirmDelete,
    /// The reason on the delete card was edited.
    DeleteReason(String),
    /// The delete card's Cancel, Escape, or a click outside it.
    CancelDelete,
    /// Show the covered picture `key` of the row `row`.
    ShowPicture { row: Arc<str>, key: Arc<str> },
    /// Open the thread that starts at this message.
    OpenThread(EventId),
    /// Open the emoji picker to react to this message with any emoji.
    PickEmoji(EventId),
    /// Go back from the open thread to the room.
    CloseThread,
    /// Load the room's older history: the timeline is scrolled near its top, or Try again.
    LoadOlder,
    /// The timeline scrolled: `away` once its newest messages are out of view. A "New
    /// messages" line in it is somewhere else now.
    Scrolled { away: bool },
    /// Where the line is: `true` while it is scrolled out of view above.
    LinePlaced(bool),
    /// The pill: bring the "New messages" line into view.
    JumpToNew,
    /// Show all of the long message in the row with this id, or fold it again.
    ToggleLong(Arc<str>),
    /// Open the fold of notices that starts at the row with this id, or close it.
    ToggleFold(Arc<str>),
    /// Hide the picture of the row with this id.
    HidePicture(Arc<str>),
    /// A link in a message was pressed: open it in Photon or outside.
    OpenLink(Arc<str>),
    /// Copy a permalink to `event` of the open room.
    CopyLink(EventId),
    /// Copy a message's block of code.
    CopyCode(Arc<str>),
    /// Copy the words of a message.
    CopyText(Arc<str>),
    /// Show what the spoiler `index` of the message in this row hides.
    RevealSpoiler { row: Arc<str>, index: u32 },
    /// Send this message, whose send failed, again.
    RetrySend(UnsentId),
    /// Drop this message, whose send failed.
    DeleteUnsent(UnsentId),
    /// Call this message off, which is still on its way.
    CancelSend(UnsentId),
}

/// The message the delete card asks about.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingDelete {
    event: EventId,
    preview: Arc<str>,
    cap: CanRedact,
    /// Why, as typed so far.
    reason: String,
}

/// The delete card's title.
pub const DELETE_TITLE: &str = "Delete this message?";
/// The line under the delete card's buttons.
pub const DELETE_HINT: &str =
    "Deleting cannot be undone. Hold Shift when you choose Delete to skip this question.";
/// What the menu's Delete is called while Shift is held: it does not ask.
pub const DELETE_NOW: &str = "Delete now";
/// What the empty field for the reason says.
pub const DELETE_REASON_HINT: &str = "Why? (optional, others can read it)";

/// What the timeline asks of the rest of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimelineRequest {
    /// Fetch these custom emoji and stickers: a message with them came near the view.
    Emoji(Arc<[Wanted]>),
    /// Fetch the pictures shown now, and let go of the others.
    Pictures,
    /// Toggle this account's `key` reaction on `event`, in the core.
    React { event: EventId, key: Arc<str> },
    /// Point the composer's reply at `event`, from `sender`.
    Reply { event: EventId, sender: Arc<str> },
    /// Edit `event`, which says `body`, in the composer.
    Edit {
        event: EventId,
        body: Arc<str>,
        cap: CanEdit,
    },
    /// Delete `event`, which the user may delete and said yes to.
    Delete {
        event: EventId,
        cap: CanRedact,
        /// Why, which the room can read; empty for no reason.
        reason: String,
    },
    /// Open the thread that starts at `root`, in the core.
    OpenThread { root: EventId },
    /// Close the open thread, in the core.
    CloseThread,
    /// Uncover the picture `key`, in the core.
    ShowPicture { key: Arc<str> },
    /// Open `href`, which the core classifies: a room this account is in, or outside.
    OpenLink { href: Arc<str> },
    /// Put a permalink to `event` in `room` on the clipboard, from the core.
    CopyPermalink { room: RoomId, event: EventId },
    /// Bring the row that changed its height into view.
    Land,
    /// Put `text` on the clipboard.
    CopyText { text: Arc<str> },
    /// Send a message whose send failed again, in the core.
    RetrySend { message: UnsentId },
    /// Drop a message whose send failed, in the core.
    DeleteUnsent { message: UnsentId },
    /// Call off a message that is still on its way, in the core.
    CancelSend { message: UnsentId },
    /// Open the emoji picker to react to `event`.
    PickEmoji { event: EventId },
    /// Load the open room's older history, in the core.
    LoadOlder,
    /// Find where the "New messages" line is drawn, with [`marked_spot`].
    PlaceLine,
    /// Scroll the "New messages" line into view, with [`marked_spot`].
    JumpToLine,
}

/// The line above the oldest row shown, while the room has older history.
pub const LOADING_OLDER: &str = "Loading older messages…";
/// The line when older history could not be loaded; [`RETRY_OLDER`] tries again.
pub const OLDER_FAILED: &str = "Older messages could not be loaded.";
/// The label of the button that asks again for older history that could not be loaded.
pub const RETRY_OLDER: &str = "Try again";
/// The words on the line above the first message not yet read.
pub const NEW_MESSAGES: &str = "New messages";
/// How far above the view, in pixels, the oldest row may be before older history loads: far
/// enough that a page is usually in before the person scrolls to it.
const LOAD_AHEAD: f32 = 600.0;

/// Room left above the "New messages" line when the pill jumps to it, in pixels.
pub const JUMP_MARGIN: f32 = 8.0;

/// How far above the newest message the view goes, in pixels, before the way back shows.
const AWAY: f32 = 200.0;

/// The action bar button that opens the emoji picker, to react with any emoji.
pub const MORE_REACTIONS: &str = "+";
/// The height of the pill to the new messages, which the passing day stands under.
const UNDER_THE_PILL: f32 = 34.0;
/// The menu line that opens the thread of a message, or starts it.
pub const REPLY_IN_THREAD: &str = "Reply in thread";
/// The label of the button that leaves a thread.
pub const CLOSE_THREAD: &str = "Back to the room";
/// What a message's picture says while it is on its way.
pub const LOADING_PICTURE: &str = "Loading the picture…";
/// What a thread says while its messages are on their way.
pub const LOADING_THREAD: &str = "Loading the thread…";

/// The timeline as the iced GUI draws it.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts about the view, each read on its own"
)]
#[derive(Debug, Default)]
pub struct TimelineArea {
    timeline: TimelineVm,
    /// Which pictures are covered; `None`, until the shell says, covers none.
    covers: Option<Covers>,
    /// The row under the pointer, whose action bar shows.
    hovered: Option<Arc<str>>,
    /// The row whose action bar was opened with its button; it stays open until closed.
    pinned: Option<Arc<str>>,
    /// The message picked from the keyboard, by its row's id.
    keyed: Option<Arc<str>>,
    /// The row whose action menu, with the actions past the bar's, is open.
    menu: Option<Arc<str>>,
    /// The reactions the action bar offers, once the core has said which.
    pub quick: Option<QuickReactions>,
    /// The message the delete card asks about, while it is open.
    deleting: Option<PendingDelete>,
    /// Shift is held, so Delete does not ask first.
    shift: bool,
    /// The open thread, of whichever room it is in.
    thread: ThreadVm,
    /// What came into the room's messages last.
    arrival: Arrival,
    /// What custom emoji and stickers that move go by.
    pub emoji_clock: Clock,
    /// The pictures hidden one at a time.
    hidden_pictures: HiddenPictures,
    /// The row whose picture has its menu open.
    pub picture_menu: Option<Arc<str>>,
    /// The messages pinned in the open room.
    pub pins: PinsArea,
    /// What is being read aloud.
    pub aloud: ReadAloudArea,
    /// The messages in another language.
    pub translations: TranslationsArea,
    /// The voice message that plays, if any.
    pub voice: VoiceMessagesArea,
    /// The video that plays, if any.
    pub videos: VideosArea,
    /// What the links in the open room lead to.
    pub previews: LinkPreviewsVm,
    /// The messages saved for later.
    pub saved: SavedArea,
    /// The messages picked to copy together.
    pub selection: SelectionArea,
    /// The folds the person opened, by the id of each one's first row.
    open_folds: HashSet<Arc<str>>,
    /// The long messages shown whole, by their row's id.
    open_long: HashSet<Arc<str>>,
    /// The spoilers the person opened, by their row's id and their place in its message.
    open_spoilers: HashSet<(Arc<str>, u32)>,
    /// Where the "New messages" line was last found, for the pill.
    pub(crate) line: LinePlace,
    /// The view is scrolled up from the newest messages, so a way back shows.
    away: bool,
    /// The key of the first of the room's lines that is whole in view, as it was last drawn.
    first: Cell<Option<u64>>,
    /// The pictures of the messages that came near the view.
    near: emoticon::Near,
    /// Counts the rooms shown, so that the messages in view ask for their pictures again.
    opened: u64,
    /// The room's rows as lines, and the open thread's.
    lines: Lines,
    thread_lines: Lines,
    /// The rows still to scroll to.
    landing: Landing,
    /// Messages take as little room as they can.
    compact: bool,
    /// The size of the words of messages, in percent; `None` for the usual.
    message_size: Option<u16>,
    names: Names,
    /// How many threads of the open room have replies not read yet.
    pub unread_threads: u32,
    /// Whose messages stand out: this account's, if the person wants that.
    own: Option<UserId>,
    /// The shortcuts in force, for the tips of the buttons that have one.
    keys: KeymapVm,
    /// Counts the timelines shown, so each one still near its top asks for older history.
    shown: u64,
}

/// Where messages are drawn, which settles what can be done with them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// Among the open room's.
    Room,
    /// In the thread open over them.
    Thread,
    /// Among those of the room that has a window of its own.
    RoomWindow,
    /// In the thread that has a window of its own.
    Window,
}

/// What one line of the timeline draws, by its index in the view-model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    /// The "New messages" line.
    New,
    /// The divider of the day this row opens, above a fold.
    Day(usize),
    Row(usize),
    Fold { fold: usize, open: bool },
}

/// The lines a list of rows is drawn as, worked out when the rows change.
#[derive(Debug, Default)]
struct Lines {
    placed: Vec<(Line, Row)>,
    /// Whether each row is drawn without its sender, as it goes on from the line above.
    goes_on: Vec<bool>,
    /// The version of each row.
    of_rows: Vec<u64>,
    versions: Versions,
    /// Whether the height of each row hangs on more than the row ([`hangs_on_more`]).
    hanging: Vec<bool>,
    /// The lines of those rows: the place of each in `placed`, and its row.
    hung: Vec<(usize, usize)>,
    /// The pictures of who wrote the rows, and of who read them, each once.
    senders: Vec<Wanted>,
    readers: Vec<Wanted>,
    days: Days,
    /// The place of the "New messages" line.
    new_line: Option<usize>,
}

impl Lines {
    /// Take `now` in the place of `before`, the rows last drawn.
    fn show(&mut self, before: &Arc<[TimelineRow]>, now: &Arc<[TimelineRow]>) {
        if !Arc::ptr_eq(before, now) {
            self.of_rows = self
                .versions
                .update(before, now, |row| key(&row.id), |old, new| old == new);
            self.hanging = now.iter().map(hangs_on_more).collect();
            self.senders = senders(now);
            self.readers = once_each(now.iter().filter_map(|row| row.readers.as_ref()).flat_map(readers::wanted));
        }
    }

    /// The rows that may show more than their words, of those not in a closed fold.
    fn hung<'a>(&'a self, rows: &'a [TimelineRow]) -> impl Iterator<Item = &'a TimelineRow> {
        self.hung.iter().filter_map(|&(_, at)| rows.get(at))
    }

    /// Lay `rows` out as lines, close together when `compact`, with each of `folds` folded unless it is in
    /// `open`, and the "New messages" line above the row that `starts_new`.
    fn place(
        &mut self,
        rows: &[TimelineRow],
        folds: &[NoticeFold],
        open: &HashSet<Arc<str>>,
        compact: bool,
        starts_new: impl Fn(&TimelineRow) -> bool,
    ) {
        self.placed.clear();
        self.goes_on.clear();
        self.goes_on.resize(rows.len(), false);
        let between = if compact { 0 } else { LINE_GAP };
        let push = |placed: &mut Vec<(Line, Row)>, line, key, version| {
            let gap = between;
            placed.push((line, Row { key, version, gap }));
        };
        let mut at: usize = 0;
        // The line goes above an open fold that starts there, and not again above its first row.
        let mut line_placed = false;
        for entry in folded(rows, |row| &row.id, folds, |first| open.contains(first)) {
            if !line_placed && rows.get(at).is_some_and(&starts_new) {
                line_placed = true;
                push(&mut self.placed, Line::New, key("new messages"), 0);
            }
            match entry {
                Folded::Row(row) => {
                    let version = self.of_rows.get(at).copied().unwrap_or_default();
                    let follows = at.checked_sub(1).map(Line::Row);
                    let above = self.placed.last().map(|&(line, _)| line);
                    let goes_on = !compact && row.continues && above.is_some() && above == follows;
                    if let Some(slot) = self.goes_on.get_mut(at) {
                        *slot = goes_on;
                    }
                    let gap = match row.kind {
                        _ if goes_on => 0,
                        RowKind::Message if !compact => GROUP_GAP,
                        _ => between,
                    };
                    let line = Row { key: key(&row.id), version, gap };
                    // Without its name line it is lower.
                    let line = if goes_on { line.with("goes on") } else { line };
                    self.placed.push((Line::Row(at), line));
                    at = at.saturating_add(1);
                }
                Folded::Fold { fold, open } => {
                    if let Some(day) = rows.get(at).and_then(|row| row.day.as_ref()) {
                        push(&mut self.placed, Line::Day(at), key(("day", &fold.first)), key(day));
                    }
                    if let Some(index) = folds.iter().position(|other| other.first == fold.first) {
                        push(
                            &mut self.placed,
                            Line::Fold { fold: index, open },
                            key(("fold", &fold.first)),
                            key((&fold.summary, open)),
                        );
                    }
                    // An open fold's rows come next, each on its own.
                    if !open {
                        at = at.saturating_add(fold.len);
                    }
                }
            }
        }
        self.days = days_of(&self.placed, rows);
        self.new_line = self.placed.iter().position(|(line, _)| *line == Line::New);
        let lines = self.placed.iter().enumerate();
        self.hung = lines
            .filter_map(|(index, &(line, _))| match line {
                Line::Row(at) if self.hanging.get(at) == Some(&true) => Some((index, at)),
                _ => None,
            })
            .collect();
    }
}

/// Whether the height of `row` hangs on something that comes or changes by itself: its picture
/// or file, its custom emoji, its link's preview, the reminder of its call. A row that says no
/// here is left as it is by [`TimelineArea::with_look`], unless the person did something to it.
fn hangs_on_more(row: &TimelineRow) -> bool {
    row.attachment.is_some()
        || row.planned_call.is_some()
        || previewed_link(row).is_some()
        || row.formatted.as_ref().is_some_and(emoticon::has_any)
}

/// The picture of each sender of `rows`, once.
fn senders(rows: &[TimelineRow]) -> Vec<Wanted> {
    let mut seen = HashSet::new();
    let avatars = rows.iter().filter_map(|row| row.avatar.as_ref());
    avatars
        .filter(|key| seen.insert(*key))
        .map(|key| (MediaKey::new(Arc::clone(key)), PictureSize::Avatar))
        .collect()
}

/// `wanted` without those that came before.
fn once_each(wanted: impl Iterator<Item = Wanted>) -> Vec<Wanted> {
    let mut seen = HashSet::new();
    wanted
        .filter(|wanted| seen.insert(wanted.clone()))
        .collect()
}

/// Where each day starts among `placed`, and what it is called.
fn days_of(placed: &[(Line, Row)], rows: &[TimelineRow]) -> Days {
    let lines = placed.iter().enumerate();
    lines
        .filter_map(|(index, &(line, _))| {
            // A day is said over its first message, or over the fold that message is in.
            let (Line::Day(at) | Line::Row(at)) = line else {
                return None;
            };
            Some((index, Arc::clone(rows.get(at)?.day.as_ref()?)))
        })
        .collect()
}

impl TimelineView for TimelineArea {
    fn show_timeline(&mut self, timeline: &TimelineVm) {
        let shown = &self.timeline;
        let same_room = shown.room == timeline.room;
        let same_rows = same_room && Arc::ptr_eq(&shown.rows, &timeline.rows);
        // The core hands on the rows it has when only what is around them changed, such as who
        // is typing.
        let same_lines = same_rows
            && Arc::ptr_eq(&shown.folds, &timeline.folds)
            && shown.new_messages_line == timeline.new_messages_line;
        let arrives = if same_rows {
            Arrives::Nothing
        } else {
            self.arrives(timeline)
        };
        self.lines.show(&self.timeline.rows, &timeline.rows);
        self.landing.follow(&self.timeline, timeline);
        if !same_room {
            self.near.clear();
            self.opened = self.opened.wrapping_add(1);
            self.away = false;
            self.first.set(None);
            self.keyed = None;
            self.picture_menu = None;
            let _ = self.selection.stop();
        }
        self.timeline.clone_from(timeline);
        self.shown = self.shown.wrapping_add(1);
        if self.open_landing_fold() || !same_lines {
            self.place_lines();
        }
        self.arrive(arrives);
    }
}

/// What is new in a timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arrives {
    Nothing,
    Message,
    Room,
}

impl TimelineArea {
    /// What `next` has that the messages on show have not.
    fn arrives(&self, next: &TimelineVm) -> Arrives {
        let shown = &self.timeline;
        let grew = || {
            let names = shown.rows.iter().map(|row| &row.id);
            arrival::grew(names, next.rows.iter().map(|row| &row.id))
        };
        if next.rows.is_empty() {
            Arrives::Nothing
        } else if shown.room != next.room || shown.rows.is_empty() {
            Arrives::Room
        } else if !self.away && next.past.is_none() && grew() {
            Arrives::Message
        } else {
            Arrives::Nothing
        }
    }

    /// Show what `arrives` on its way in, where moving pictures move too: not in a window without
    /// the focus, nor for those who want nothing to move.
    fn arrive(&mut self, arrives: Arrives) {
        if !matches!(self.emoji_clock, Clock::Shared) {
            return;
        }
        let now = Instant::now();
        match (arrives, self.lines.placed.last()) {
            (Arrives::Room, _) => self.arrival = Arrival::List(now),
            (Arrives::Message, Some((_, row))) => self.arrival = Arrival::Row(row.key, now),
            _ => {}
        }
    }

    /// Open the fold that holds the row to scroll to, or there would be nothing to scroll to.
    /// Returns whether one was closed.
    fn open_landing_fold(&mut self) -> bool {
        let Some(target) = self.landing.target(false) else {
            return false;
        };
        let rows = &self.timeline.rows;
        let Some(at) = rows
            .iter()
            .position(|row| row.event_id.as_ref() == Some(target))
        else {
            return false;
        };
        let holds = |fold: &&NoticeFold| {
            rows.iter()
                .position(|row| row.id == fold.first)
                .is_some_and(|first| (first..first.saturating_add(fold.len)).contains(&at))
        };
        let fold = self.timeline.folds.iter().find(holds);
        fold.is_some_and(|fold| self.open_folds.insert(Arc::clone(&fold.first)))
    }

    /// The message picked from the keyboard. `None` when none is, or it is gone, and in a
    /// thread, where the keys do not go from message to message.
    #[must_use]
    pub fn keyed_row(&self) -> Option<&TimelineRow> {
        let keyed = self.keyed.as_ref()?;
        if self.thread_root().is_some() {
            return None;
        }
        self.timeline.rows.iter().find(|row| row.id == *keyed)
    }

    /// Close the open action menu, and the bar kept open for it. Returns whether one was open.
    pub fn close_menu(&mut self) -> bool {
        let Some(row) = self.menu.take() else {
            return false;
        };
        self.pinned.take_if(|pinned| *pinned == row);
        true
    }

    /// Pick no message any more. Returns whether one was picked.
    pub fn leave_keyed(&mut self) -> bool {
        let was = self.keyed_row().is_some();
        self.keyed = None;
        was
    }

    /// Pick the message before the picked one, or after it, and bring it into view. With none
    /// picked, that is the newest; after the newest, none.
    pub fn step_keyed(&mut self, older: bool) {
        let messages = |row: &&TimelineRow| row.kind == RowKind::Message && row.event_id.is_some();
        let rows = &self.timeline.rows;
        let at = self
            .keyed_row()
            .and_then(|keyed| rows.iter().position(|row| row.id == keyed.id));
        let next = match at {
            _ if self.thread_root().is_some() => None,
            None => rows.iter().rev().find(messages).filter(|_| older),
            // The oldest stays picked, while more history loads above it.
            Some(at) if older => rows
                .iter()
                .take(at)
                .rev()
                .find(messages)
                .or_else(|| rows.get(at)),
            Some(at) => rows.iter().skip(at.saturating_add(1)).find(messages),
        };
        self.keyed = next.map(|row| Arc::clone(&row.id));
        self.menu = None;
        if let Some(event) = next.and_then(|row| row.event_id.clone()) {
            self.landing.show(event);
        }
    }

    /// The scroll that is due, once its row is among those drawn.
    #[must_use]
    pub fn landing(&self) -> Option<Land> {
        let in_thread = self.thread_root().is_some();
        let rows = if in_thread {
            &self.thread.rows
        } else {
            &self.timeline.rows
        };
        let target = self.landing.target(in_thread)?;
        rows.iter()
            .any(|row| row.event_id.as_ref() == Some(target))
            .then(|| self.landing.due(in_thread, self.scroll_id()))?
    }

    /// The id of the open room's scrolling timeline. Each room has its own, and iced starts a
    /// scrollable afresh when its id changes, so another room opens at its newest message.
    #[must_use]
    pub fn scroll_id(&self) -> iced::widget::Id {
        let room = self.timeline.room.as_ref().map_or("", RoomId::as_str);
        format!("timeline.rows {room}").into()
    }

    /// The scroll that was due is done.
    pub fn landed(&mut self) {
        let in_thread = self.thread_root().is_some();
        self.landing.landed(in_thread);
    }

    /// The message to come back to in the open room: the first in view, or `None` at its newest
    /// messages. For a reply in a thread it is the nearest message that is not one, as going to
    /// a reply opens its thread.
    #[must_use]
    pub fn left_at(&self) -> Option<EventId> {
        if !self.away && self.timeline.past.is_none() {
            return None;
        }
        let first = self.first.get()?;
        let placed = &self.lines.placed;
        let from = placed.iter().position(|(_, row)| row.key == first)?;
        let to_come_back_to = |(line, _): &(Line, _)| match line {
            Line::Row(at) => {
                let row = self.timeline.rows.get(*at)?;
                let event = row.event_id.as_ref()?;
                let a_reply = row.thread.as_ref().is_some_and(|link| link.root != *event);
                (!a_reply).then(|| event.clone())
            }
            _ => None,
        };
        let (before, after) = placed.split_at_checked(from)?;
        let found = |(away, line)| Some((away, to_come_back_to(line)?));
        let next = after.iter().enumerate().find_map(found);
        let last = (1_usize..).zip(before.iter().rev()).find_map(found);
        next.into_iter()
            .chain(last)
            .min_by_key(|(away, _)| *away)
            .map(|(_, event)| event)
    }

    /// The view is on its way back to the newest messages.
    pub fn going_to_newest(&mut self) {
        self.away = false;
        self.landing.let_go();
    }

    /// Newer messages are asked for: the newest row now stays in view when they come.
    pub fn keep_newest(&mut self) {
        let mut newest = self.timeline.rows.iter().rev();
        self.landing
            .keep(newest.find_map(|row| row.event_id.clone()));
    }

    /// Show `thread`, the core's open thread.
    pub fn show_thread(&mut self, thread: &ThreadVm) {
        if self.thread.root != thread.root {
            // Other rows are under the pointer now, and those gone cannot say it left them.
            self.hovered = None;
        }
        self.thread_lines.show(&self.thread.rows, &thread.rows);
        self.thread.clone_from(thread);
        self.place_thread();
    }

    /// Work out the open thread's lines again.
    fn place_thread(&mut self) {
        self.thread_lines
            .place(&self.thread.rows, &[], &self.open_folds, self.compact, |_| false);
    }

    /// Draw each name in its person's colour from now on, or all in the colour of the words.
    pub const fn show_name_colours(&mut self, on: bool) {
        self.names = if on { Names::Coloured } else { Names::Plain };
    }

    /// Make the messages of `own`, this account, stand out from now on, or nobody's.
    pub fn show_own(&mut self, own: Option<UserId>) {
        self.own = own;
    }

    /// Whose messages stand out.
    #[must_use]
    pub const fn own(&self) -> Option<&UserId> {
        self.own.as_ref()
    }

    /// Draw messages compactly from now on, or with their pictures and name lines.
    pub fn show_compact(&mut self, compact: bool) {
        if self.compact != compact {
            self.compact = compact;
            self.place_lines();
            self.place_thread();
        }
    }

    /// Draw the words of messages at `percent` of the usual size from now on.
    pub fn show_message_size(&mut self, percent: u16) {
        self.message_size = (percent != 100).then_some(percent);
    }

    /// Work out the room's lines again: its rows, its folds or the open ones changed.
    fn place_lines(&mut self) {
        let vm = &self.timeline;
        let compact = self.compact;
        self.lines
            .place(&vm.rows, &vm.folds, &self.open_folds, compact, |row| {
                starts_new(vm, row)
            });
    }

    /// The root of the thread open in the shown room, which is where the composer sends.
    #[must_use]
    pub fn thread_root(&self) -> Option<&EventId> {
        let open = self.thread.room.is_some() && self.thread.room == self.timeline.room;
        self.thread.root.as_ref().filter(|_| open)
    }

    /// Close the action bar and menu that a button opened, as one of their actions is taken.
    pub fn close_actions(&mut self) {
        self.pinned = None;
        self.menu = None;
    }

    /// Open or close a row's action bar or menu, as the pointer or a button asks.
    fn open_or_close(&mut self, message: TimelineMsg) {
        match message {
            TimelineMsg::Hover(row) => self.hovered = Some(row),
            TimelineMsg::Unhover(row) => {
                if self.hovered.as_ref() == Some(&row) {
                    self.hovered = None;
                }
            }
            TimelineMsg::CloseMenu(row) => {
                if self.menu.as_ref() == Some(&row) {
                    self.menu = None;
                    if self.pinned.as_ref() == Some(&row) {
                        self.pinned = None;
                    }
                }
            }
            TimelineMsg::ToggleMenu(row) => {
                self.menu = if self.menu.as_ref() == Some(&row) {
                    None
                } else {
                    Some(row)
                };
            }
            TimelineMsg::ToggleActions(row) => {
                self.pinned = if self.pinned.as_ref() == Some(&row) {
                    None
                } else {
                    Some(row)
                };
            }
            _ => {}
        }
    }

    /// Hide the picture of `row`, which changes what is to be fetched.
    fn hide_picture(&mut self, row: Arc<str>) -> TimelineRequest {
        self.pinned = None;
        self.menu = None;
        self.hidden_pictures.hide(row);
        TimelineRequest::Pictures
    }

    /// Show the covered picture `key` of `row`.
    fn show_picture(&mut self, row: &str, key: Arc<str>) -> TimelineRequest {
        self.hidden_pictures.show(row);
        TimelineRequest::ShowPicture { key }
    }

    /// Ask on a card whether to delete `event`, or delete it at once while Shift is held.
    fn ask_delete(
        &mut self,
        event: EventId,
        preview: Arc<str>,
        cap: CanRedact,
    ) -> Option<TimelineRequest> {
        self.pinned = None;
        self.menu = None;
        let reason = String::new();
        if self.shift {
            return Some(TimelineRequest::Delete { event, cap, reason });
        }
        self.deleting = Some(PendingDelete {
            event,
            preview,
            cap,
            reason,
        });
        None
    }

    /// Act on a timeline message that changes only what is drawn. One for another area or the
    /// core is handed back.
    pub fn update(&mut self, message: TimelineMsg) -> Option<TimelineRequest> {
        match message {
            TimelineMsg::Hover(_)
            | TimelineMsg::Unhover(_)
            | TimelineMsg::ToggleActions(_)
            | TimelineMsg::ToggleMenu(_)
            | TimelineMsg::CloseMenu(_) => self.open_or_close(message),
            TimelineMsg::PicturesNear(wanted) => return Some(self.came_near(&wanted)),
            TimelineMsg::React { event, key } => {
                return Some(TimelineRequest::React { event, key });
            }
            TimelineMsg::Reply { event, sender } => {
                self.put_away();
                return Some(TimelineRequest::Reply { event, sender });
            }
            TimelineMsg::Edit { event, body, cap } => {
                self.put_away();
                return Some(TimelineRequest::Edit { event, body, cap });
            }
            TimelineMsg::AskDelete {
                event,
                preview,
                cap,
            } => return self.ask_delete(event, preview, cap),
            TimelineMsg::ConfirmDelete => {
                let PendingDelete {
                    event, cap, reason, ..
                } = self.deleting.take()?;
                return Some(TimelineRequest::Delete { event, cap, reason });
            }
            TimelineMsg::DeleteReason(reason) => {
                self.deleting.as_mut()?.reason = reason;
            }
            TimelineMsg::CancelDelete => self.deleting = None,
            TimelineMsg::OpenThread(root) => {
                self.put_away();
                return Some(TimelineRequest::OpenThread { root });
            }
            TimelineMsg::CloseThread => return Some(TimelineRequest::CloseThread),
            TimelineMsg::PickEmoji(event) => {
                self.put_away();
                return Some(TimelineRequest::PickEmoji { event });
            }
            TimelineMsg::LoadOlder => {
                let vm = &self.timeline;
                let ask = vm.wants_older() || vm.older_failed;
                return ask.then_some(TimelineRequest::LoadOlder);
            }
            TimelineMsg::Scrolled { away } => {
                self.away = away;
                return self.has_line().then_some(TimelineRequest::PlaceLine);
            }
            TimelineMsg::LinePlaced(above) => self.line.show(above),
            TimelineMsg::JumpToNew => {
                self.line.jumped();
                return self.has_line().then_some(TimelineRequest::JumpToLine);
            }
            TimelineMsg::HidePicture(row) => return Some(self.hide_picture(row)),
            TimelineMsg::ToggleFold(first) => {
                if !self.open_folds.remove(&first) {
                    self.open_folds.insert(first);
                }
                self.place_lines();
            }
            TimelineMsg::ToggleLong(row) => {
                return self.toggle_long(row);
            }
            TimelineMsg::ShowPicture { row, key } => return Some(self.show_picture(&row, key)),
            TimelineMsg::OpenLink(href) => {
                self.put_away();
                return Some(TimelineRequest::OpenLink { href });
            }
            TimelineMsg::CopyCode(code) => {
                return Some(TimelineRequest::CopyText { text: code });
            }
            TimelineMsg::CopyText(text) => {
                self.put_away();
                return Some(TimelineRequest::CopyText { text });
            }
            TimelineMsg::RevealSpoiler { row, index } => {
                self.menu = None;
                self.open_spoilers.insert((row, index));
            }
            TimelineMsg::RetrySend(message) => {
                return Some(TimelineRequest::RetrySend { message });
            }
            TimelineMsg::CancelSend(message) => {
                return Some(TimelineRequest::CancelSend { message });
            }
            TimelineMsg::DeleteUnsent(message) => {
                return Some(TimelineRequest::DeleteUnsent { message });
            }
            TimelineMsg::CopyLink(event) => {
                self.put_away();
                let room = self.timeline.room.clone()?;
                return Some(TimelineRequest::CopyPermalink { room, event });
            }
        }
        None
    }

    /// Close the bar or menu of actions that was open.
    fn put_away(&mut self) {
        self.pinned = None;
        self.menu = None;
    }

    /// The messages on show: the open thread's, else the room's.
    fn shown_rows(&self) -> &[TimelineRow] {
        if self.thread_root().is_some() {
            &self.thread.rows
        } else {
            &self.timeline.rows
        }
    }

    /// Whether the messages on show have `event`.
    #[must_use]
    pub fn has(&self, event: &EventId) -> bool {
        let mut rows = self.shown_rows().iter();
        rows.any(|row| row.event_id.as_ref() == Some(event))
    }

    /// Show all of the long message in `row`, or fold it again.
    fn toggle_long(&mut self, row: Arc<str>) -> Option<TimelineRequest> {
        let in_thread = self.thread_root().is_some();
        let event = self
            .shown_rows()
            .iter()
            .find(|shown| shown.id == row)
            .and_then(|row| row.event_id.clone());
        if !self.open_long.remove(&row) {
            self.open_long.insert(row);
        }
        // The timeline holds on to its foot, which would leave the end of the message in view.
        self.landing.read_from(in_thread, event?);
        Some(TimelineRequest::Land)
    }

    /// Whether the open room has a "New messages" line, so where it is drawn matters.
    #[must_use]
    pub const fn has_line(&self) -> bool {
        self.timeline.room.is_some() && self.timeline.new_messages_line.is_some()
    }

    /// The pill's words while it shows: the line is out of view above and messages are new.
    #[must_use]
    pub fn pill(&self) -> Option<String> {
        let shows = self.line.is_above() && self.has_line() && self.thread_root().is_none();
        shows.then(|| new_messages_pill(self.timeline.new_messages))?
    }

    /// The newest message this account can still edit, in the open thread if there is one: its
    /// event, its text and the power to edit it. Up in the empty composer edits it.
    #[must_use]
    pub fn last_editable(&self) -> Option<(EventId, Arc<str>, CanEdit)> {
        self.shown_rows().iter().rev().find_map(|row| {
            let event = row.event_id.clone()?;
            Some((event, Arc::clone(&row.body), row.edit?))
        })
    }

    /// Whether Shift is held: Delete asks nothing while it is.
    pub const fn shift_held(&mut self, held: bool) {
        self.shift = held;
    }

    /// Whether the delete card is open.
    #[must_use]
    pub const fn is_deleting(&self) -> bool {
        self.deleting.is_some()
    }

    /// The delete card: what it deletes, Delete and Cancel. Nothing while it is closed.
    #[must_use]
    pub fn delete_card(&self) -> Option<Element<'_, Message>> {
        let pending = self.deleting.as_ref()?;
        let delete = Message::Timeline(TimelineMsg::ConfirmDelete);
        let cancel = Message::Timeline(TimelineMsg::CancelDelete);
        let card = column![
            text(tr(DELETE_TITLE)).size(18),
            text(pending.preview.to_string()),
            text_input(tr(DELETE_REASON_HINT), &pending.reason)
                .on_input(|reason| Message::Timeline(TimelineMsg::DeleteReason(reason)))
                .on_submit(delete.clone()),
            row![
                focusable_button(text(tr!("Delete")), delete).style(look::danger),
                focusable_button(text(tr!("Cancel")), cancel).style(look::secondary),
            ]
            .spacing(8),
            text(tr(DELETE_HINT)).size(12),
        ]
        .spacing(12);
        Some(
            iced::widget::container(card)
                .padding(16)
                .width(420)
                .style(iced::widget::container::rounded_box)
                .boxed(),
        )
    }

    /// Whether the action menu of the row with this id is open.
    fn menu_open(&self, row: &str) -> bool {
        self.menu.as_deref() == Some(row)
    }

    /// Whether the action bar of the row with this id shows.
    fn bar_open(&self, row: &str) -> bool {
        self.bars().into_iter().flatten().any(|open| **open == *row)
    }

    /// The ids of the rows whose action bars show.
    fn bars(&self) -> [Option<&Arc<str>>; 4] {
        // The bar of a compact message lies over its words, so pointing does not open it.
        let hovered = self.hovered.as_ref().filter(|_| !self.compact);
        [hovered, self.pinned.as_ref(), self.keyed.as_ref(), self.menu.as_ref()]
    }

    /// The animated picture of `row`, while its actions are open and it is not covered.
    fn plays<'a>(&self, row: &'a TimelineRow) -> Option<&'a Arc<str>> {
        if self.covered(row) {
            return None;
        }
        match &row.attachment {
            Some(
                Attachment::Image {
                    key, moves: true, ..
                },
            ) if self.bar_open(&row.id) => Some(key),
            _ => None,
        }
    }

    /// The rows of the open room and its open thread that may show more than their words.
    fn hung(&self) -> impl Iterator<Item = &TimelineRow> {
        let thread = self.thread_root().map(|_| self.thread_lines.hung(&self.thread.rows));
        let room = self.lines.hung(&self.timeline.rows);
        room.chain(thread.into_iter().flatten())
    }

    /// The animated pictures that play now.
    #[must_use]
    pub fn playing(&self) -> Vec<Arc<str>> {
        self.hung()
            .filter_map(|row| self.plays(row).cloned())
            .collect()
    }

    /// The picture `row` shows, or its video's still one, unless it is covered.
    fn picture_of(&self, row: &TimelineRow) -> Option<Wanted> {
        let key = match &row.attachment {
            Some(Attachment::Image { key, .. }) if !self.covered(row) => key,
            // A covered one stays black until it is played.
            Some(Attachment::Video { key, pictured: true, .. })
                if self.videos.can_play && !self.covers_sender(row) =>
            {
                key
            }
            _ => return None,
        };
        Some((MediaKey::new(Arc::clone(key)), PictureSize::Thumbnail))
    }

    /// What `row` asks for once it comes near the view.
    fn wanted_near(&self, row: &TimelineRow) -> Arc<[Wanted]> {
        let emoji = self.emoji_of(row);
        match self.picture_of(row) {
            // Its caption can have emoji.
            Some(picture) => std::iter::once(picture).chain(emoji.iter().cloned()).collect(),
            None => emoji,
        }
    }

    /// A message with the pictures `wanted` came near the view: keep its own here, and hand on
    /// the emoji, which every window shares.
    fn came_near(&mut self, wanted: &[Wanted]) -> TimelineRequest {
        let is_own = |wanted: &Wanted| wanted.1 == PictureSize::Thumbnail;
        let (own, emoji): (Vec<_>, Vec<_>) = wanted.iter().cloned().partition(is_own);
        self.near.came(&own);
        TimelineRequest::Emoji(emoji.into())
    }

    /// Let go of the pictures of the messages not seen for longest, until the rest fit their
    /// share of memory as they are in `pictures`.
    pub fn fit_pictures(&mut self, pictures: &Pictures) {
        self.near.fit_in(MOST_PICTURE_BYTES, pictures);
    }

    /// The pictures of the messages near the view, at thumbnail size, and each sender's picture
    /// once, at avatar size, of the open room and its open thread.
    #[must_use]
    pub fn wanted_pictures(&self) -> Vec<Wanted> {
        let near = self.near.all();
        let shown = self.hung().flat_map(|row| {
            let picture = self.picture_of(row).filter(|wanted| near.contains(wanted));
            // Its frames are fetched only while it plays.
            let playing = self
                .plays(row)
                .map(|key| (MediaKey::new(Arc::clone(key)), PictureSize::Moving));
            let page = self
                .preview_of(row)
                .filter(|page| !page.covered)
                .and_then(|page| link_previews::wanted(page.preview));
            picture.into_iter().chain(playing).chain(page)
        });
        let thread = self.thread_root().map(|_| &self.thread_lines);
        let people = std::iter::once(&self.lines).chain(thread).flat_map(|lines| {
            let senders = lines.senders.iter().filter(|_| !self.compact);
            senders.chain(&lines.readers).cloned()
        });
        once_each(shown.chain(people))
    }

    /// Name the shortcuts of `keymap` in the tips of the buttons.
    pub fn show_keys(&mut self, keymap: &KeymapVm) {
        self.keys.clone_from(keymap);
    }

    /// The buttons that open the search and the side panel's pages.
    #[must_use]
    pub fn openers(&self) -> Vec<Tool> {
        vec![
            Tool::new(Icon::Search, tr!("Search"), Message::Search(SearchMsg::Open))
                .with_action(Action::SearchMessages)
                .stays(),
            self.threads_opener(),
            Tool::new(Icon::Folder, tr(FILES), Message::RoomFiles(RoomFilesMsg::Toggle)),
            Tool::new(Icon::Users, tr!("Members"), Message::OpenMembers),
            Tool::new(Icon::Info, tr!("Room info"), Message::RoomInfo(RoomInfoMsg::Toggle)),
        ]
    }

    /// The buttons over the open room's messages: [`Self::openers`], and the one that gives the
    /// room a window of its own. None with no room open, or a thread in its place.
    #[must_use]
    pub fn room_openers(&self) -> Vec<Tool> {
        if self.timeline.room.is_none() || self.shows_thread() {
            return Vec::new();
        }
        // An older part of the room stays here: the window shows the newest messages.
        let own_window = own_windows::POSSIBLE && self.timeline.past.is_none();
        let own_window = own_window.then(|| {
            let open = OwnWindow::Room.message(ThreadWindowMsg::Open);
            Tool::new(Icon::AppWindow, tr(thread_window::OPEN), open)
        });
        self.openers().into_iter().chain(own_window).collect()
    }

    /// The button that opens the room's threads, which says how many have replies not read yet.
    fn threads_opener(&self) -> Tool {
        let unread = self.unread_threads;
        let label = match unread {
            0 => tr!("Threads").to_owned(),
            unread => trn!(unread, "Threads (1 unread)", "Threads ({n} unread)"),
        };
        Tool::new(Icon::MessagesSquare, label, Message::ThreadList(ThreadListMsg::Toggle))
            .with_count(badge_text(u64::from(unread)))
    }

    /// The open room's messages.
    #[must_use]
    pub const fn messages(&self) -> &TimelineVm {
        &self.timeline
    }

    /// A thread is on show in place of the room's messages.
    #[must_use]
    pub fn shows_thread(&self) -> bool {
        self.thread_root().is_some()
    }

    /// How this window's messages look.
    pub fn look<'a>(&'a self, pictures: &'a Pictures, say: Words) -> Look<'a> {
        Look {
            pictures,
            pins: &self.pins,
            aloud: &self.aloud,
            translations: &self.translations,
            voice: &self.voice,
            videos: &self.videos,
            saved: &self.saved,
            say,
            compact: self.compact,
            actions_fit: true,
            message_size: self.message_size,
            names: self.names,
            own: self.own.as_ref(),
            shift: self.shift,
            clock: self.emoji_clock,
        }
    }

    /// The open thread by itself, for a window of its own. What plays, and how messages look,
    /// is as `look` says, which is of the main window's timeline.
    #[must_use]
    pub fn alone<'a>(&'a self, look: Look<'a>) -> Element<'a, Message> {
        let lines = Column::<Element<'_, Message>>::new()
            .spacing(6)
            .extend(self.thread.failure.map(|failure| text(failure.to_string()).boxed()));
        let lines = self.push_rows(lines, &self.thread.rows, &self.thread_lines, Place::Window, look);
        scrollable(beside_bar(lines))
            .id("thread_window.rows")
            .height(iced::Length::Fill)
            .anchor_bottom()
            .boxed()
    }

    /// The room by itself, for a window of its own, as [`Self::alone`].
    #[must_use]
    pub fn room_alone<'a>(&'a self, look: Look<'a>) -> Element<'a, Message> {
        let vm = &self.timeline;
        let lines = Column::<Element<'_, Message>>::new()
            .spacing(4)
            .extend(self.older_line());
        let lines = self
            .push_rows(lines, &vm.rows, &self.lines, Place::RoomWindow, look)
            .extend(vm.failure.map(|failure| text(failure.to_string()).boxed()));
        let rows = scrollable(lines)
            .id("room_window.rows")
            .height(iced::Length::Fill)
            .anchor_bottom();
        column![rows, typing_view(&vm.typing, None)].boxed()
    }

    /// The room shown.
    #[must_use]
    pub const fn room(&self) -> Option<&RoomId> {
        self.timeline.room.as_ref()
    }

    /// The open room, with `pictures` for its message pictures and `say` for its words.
    #[must_use]
    pub fn view<'a>(&'a self, pictures: &'a Pictures, say: Words) -> Element<'a, Message> {
        self.view_in(pictures, say, true, None)
    }

    /// [`Self::view`] in a place where a message's quick actions fit beside its name, or not,
    /// with `start` above the room's oldest message.
    #[must_use]
    pub fn view_in<'a>(
        &'a self,
        pictures: &'a Pictures,
        say: Words,
        actions_fit: bool,
        start: Option<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let vm = &self.timeline;
        if vm.room.is_none() {
            return text(tr!("Pick a room.")).boxed();
        }
        let look = Look {
            actions_fit,
            ..self.look(pictures, say)
        };
        if self.thread_root().is_some() {
            return self.thread_view(look);
        }
        let mut lines = Column::<Element<'_, Message>>::new().spacing(4);
        let start = start.filter(|_| vm.at_start && vm.past.is_none());
        if let Some(line) = self.older_line().or(start) {
            lines = lines.push(line);
        }
        lines = self.push_rows(lines, &vm.rows, &self.lines, Place::Room, look);
        if let Some(failure) = vm.failure {
            lines = lines.push(text(failure.to_string()).boxed());
        }
        if let Some(past) = vm.past {
            lines = lines.push(jump::newer_line(past, self.landing.ask_newer_after(), self.shown));
        }
        // Anchored at the bottom: the newest message shows, and older history loaded above
        // leaves the rows in view where they were.
        let has_line = self.has_line();
        let was_away = self.away;
        let rows = scrollable(beside_bar(lines))
            .id(self.scroll_id())
            // The timeline takes the card's height, so the composer stays at its foot.
            .height(iced::Length::Fill)
            .anchor_bottom()
            .on_scroll(move |view| {
                // Anchored at the bottom, so this is how far the view is from the newest.
                let away = view.viewport.absolute_offset().y > AWAY;
                (has_line || away != was_away)
                    .then_some(Message::Timeline(TimelineMsg::Scrolled { away }))
            });
        let pills = [self.pill().map(new_messages_pill_button), jump::pill(vm, self.away)];
        // iced finds the scroll offset by the rows' place in the widget tree. That place must be
        // the same with a pill or a banner as without, or the view jumps back to the newest
        // message when one comes or goes.
        let rows = stack(std::iter::once(fling(rows.boxed())).chain(pills.into_iter().flatten()));
        let banner = self.selection.bar().or_else(|| self.pins.banner());
        let banner = banner.map_or_else(
            || container(space().height(0).boxed()),
            |banner| container(banner).padding(iced::Padding::ZERO.bottom(6)),
        );
        column![
            banner,
            rows,
            typing_view(&vm.typing, self.keyed_row())
        ]
        .boxed()
    }

    /// The line above the oldest row: older history is on its way, or could not be loaded.
    /// `None` at the start of the room. Coming within [`LOAD_AHEAD`] of the view, it asks for
    /// the next page; a room too short to scroll shows it, so fills up by itself.
    fn older_line(&self) -> Option<Element<'_, Message>> {
        let vm = &self.timeline;
        if vm.at_start {
            return None;
        }
        let words = |words| text(words).size(look::size::SMALL).style(look::faint_text);
        let load = || Message::Timeline(TimelineMsg::LoadOlder);
        let line = if vm.older_failed {
            row![
                words(tr(OLDER_FAILED)),
                focusable_button(text(tr(RETRY_OLDER)).size(look::size::SMALL), load())
                    .style(look::ghost)
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .boxed()
        } else if vm.wants_older() {
            // A new key asks again, so a page that did not fill the view brings the next.
            sensor(words(tr(LOADING_OLDER)))
                .key(self.shown)
                .anticipate(LOAD_AHEAD)
                .on_show(move |_| load())
                .boxed()
        } else {
            words(tr(LOADING_OLDER)).boxed()
        };
        Some(container(line).center_x(iced::Length::Fill).boxed())
    }

    /// Whether the open thread can move to a window of its own: once its messages are here.
    const fn can_move(&self) -> bool {
        !self.thread.loading && self.thread.failure.is_none()
    }

    /// The open thread: a way back, then its root and replies.
    fn thread_view<'a>(&'a self, look: Look<'a>) -> Element<'a, Message> {
        let back = Message::Timeline(TimelineMsg::CloseThread);
        let mut lines = column![
            row![
                text(tr!("Thread")).size(16),
                focusable_button(text(tr(CLOSE_THREAD)).size(look::size::SMALL), back)
                    .style(look::ghost)
            ]
            .extend(self.can_move().then(|| thread_window::opener(OwnWindow::Thread)).flatten())
            .spacing(8)
        ]
        .spacing(6);
        if let Some(failure) = self.thread.failure {
            lines = lines.push(text(failure.to_string()).boxed());
        } else if self.thread.loading {
            lines = lines.push(text(tr(LOADING_THREAD)).boxed());
        }
        lines = self.push_rows(lines, &self.thread.rows, &self.thread_lines, Place::Thread, look);
        // As tall as its place also with few replies, as a message's menu opens within it.
        let rows = scrollable(beside_bar(lines))
            .id(jump::thread_scroll_id())
            .height(iced::Length::Fill);
        fling(rows.boxed())
    }

    /// Add `of_rows`, the lines of `rows`, drawn at `place`.
    fn push_rows<'a>(
        &'a self,
        lines: Column<Element<'a, Message>>,
        rows: &'a [TimelineRow],
        of_rows: &'a Lines,
        place: Place,
        look: Look<'a>,
    ) -> Column<Element<'a, Message>> {
        if of_rows.placed.is_empty() {
            return lines;
        }
        let line = |at: usize| of_rows.placed.get(at).map(|&(line, _)| line);
        let sized = self.sized(rows, of_rows, place, look);
        // The row to scroll to is found by the mark; the "New messages" line has it otherwise.
        let in_thread = matches!(place, Place::Thread | Place::Window);
        let target = self.landing.target(in_thread).and_then(|target| {
            let is_target = |row: &TimelineRow| row.event_id.as_ref() == Some(target);
            rows.iter().position(is_target)
        });
        let mark = target.map_or(of_rows.new_line, |target| {
            let is_target = |&(line, _): &(Line, _)| line == Line::Row(target);
            of_rows.placed.iter().position(is_target)
        });
        let build = move |at: usize| {
            let drawn = match line(at) {
                Some(Line::New) => Some(new_messages_line()),
                Some(Line::Day(at)) => rows.get(at).and_then(|row| row.day.as_deref()).map(day_divider),
                Some(Line::Row(at)) => {
                    let goes_on = of_rows.goes_on.get(at) == Some(&true);
                    rows.get(at).map(|row| self.row_view(row, goes_on, place, look))
                }
                Some(Line::Fold { fold, open }) => {
                    self.timeline.folds.get(fold).map(|fold| fold_line(fold, open))
                }
                None => None,
            };
            drawn.unwrap_or_else(|| iced::widget::Space::new().boxed())
        };
        let arrival = match place {
            Place::Room => self.arrival,
            _ => Arrival::None,
        };
        // The pill to the new messages has the place at the top.
        let below = if place == Place::Room && self.pill().is_some() {
            UNDER_THE_PILL
        } else {
            0.0
        };
        let rows = NearRows::new(sized, build)
            .first_in(matches!(place, Place::Room).then_some(&self.first))
            .mark(mark)
            .arriving(arrival)
            .passing(of_rows.days.clone(), below);
        lines.push(rows.boxed())
    }

    /// The lines `of_rows`, each with what its height hangs on ([`Self::with_look`]).
    fn sized(
        &self,
        rows: &[TimelineRow],
        of_rows: &Lines,
        place: Place,
        look: Look<'_>,
    ) -> Vec<Row> {
        let mut sized: Vec<Row> = of_rows.placed.iter().map(|&(_, placed)| placed).collect();
        let mut look_at = |index: usize, at: usize| {
            if let Some((placed, row)) = sized.get_mut(index).zip(rows.get(at)) {
                *placed = self.with_look(*placed, row, place, look);
            }
        };
        let lines = of_rows.placed.iter().enumerate();
        let mut of_a_row = lines.filter_map(|(index, &(line, placed))| match line {
            Line::Row(at) => Some((index, at, placed.key)),
            _ => None,
        });
        if self.looks_unusual(place, look) {
            of_a_row.for_each(|(index, at, _)| look_at(index, at));
            return sized;
        }
        for &(index, at) in &of_rows.hung {
            look_at(index, at);
        }
        // The rows the person did something to are few, if any.
        let bars = self.bars().into_iter().flatten();
        let touched: HashSet<u64> = bars.chain(&self.open_long).map(key).collect();
        let translated = !look.translations.is_empty();
        if !touched.is_empty() || translated {
            let hung = |at| of_rows.hanging.get(at) == Some(&true);
            of_a_row
                .by_ref()
                .filter(|&(_, at, key)| !hung(at) && (translated || touched.contains(&key)))
                .for_each(|(index, at, _)| look_at(index, at));
        }
        sized
    }

    /// Whether every row differs from how messages usually look.
    fn looks_unusual(&self, place: Place, look: Look<'_>) -> bool {
        look.compact || look.message_size.is_some() || self.is_picking(place)
    }

    /// Messages are being picked to copy together at `place`.
    fn is_picking(&self, place: Place) -> bool {
        place == Place::Room && self.selection.is_on()
    }

    /// Take which pictures are covered.
    pub fn show_covers(&mut self, covers: Covers) {
        self.covers = Some(covers);
    }

    /// The picture of `row` waits to be asked for, and must not be fetched.
    #[must_use]
    pub fn covered(&self, row: &TimelineRow) -> bool {
        self.hidden_pictures.hides(&row.id)
            || self.covers.as_ref().is_some_and(|covers| covers.covers(row))
    }

    /// What the sender of `row` sends is covered, whichever pictures were asked for.
    fn covers_sender(&self, row: &TimelineRow) -> bool {
        self.covers
            .as_ref()
            .is_some_and(|covers| covers.media.covers_from(&row.sender_id, covers.public_room))
    }

    /// The custom emoji and the sticker `row` shows, unless they are covered.
    fn emoji_of(&self, row: &TimelineRow) -> Arc<[Wanted]> {
        if let Some(Attachment::Sticker { key, .. }) = &row.attachment {
            let sticker = (MediaKey::new(Arc::clone(key)), PictureSize::Sticker);
            return (!self.covered(row)).then_some(sticker).into_iter().collect();
        }
        let shown = row
            .formatted
            .as_ref()
            .filter(|_| !self.covers_sender(row));
        shown.map_or_else(Arc::default, |body| {
            let open = |index| self.open_spoilers.contains(&(Arc::clone(&row.id), index));
            emoticon::keys(body, open).into()
        })
    }

    /// The custom emoji and the sticker that the menu of `row` can hide everywhere, and the line
    /// for each. The rest of many can be hidden once these are.
    fn hideable(&self, row: &TimelineRow) -> Vec<(String, MediaKey)> {
        if !self.menu_open(&row.id) || self.covers_sender(row) {
            return Vec::new();
        }
        let sticker = match &row.attachment {
            Some(Attachment::Sticker { key, .. }) if !self.covered(row) => {
                Some((tr!("Always hide this sticker").to_owned(), MediaKey::new(Arc::clone(key))))
            }
            _ => None,
        };
        let open = |index| self.open_spoilers.contains(&(Arc::clone(&row.id), index));
        let emoji = row
            .formatted
            .iter()
            .flat_map(|body| emoticon::named(body, open))
            .take(HIDE_LINES)
            .map(|(key, name)| (always_hide(&name), key));
        sticker.into_iter().chain(emoji).collect()
    }

    /// What shows the picture of `row`, if it is covered.
    fn uncover(&self, row: &TimelineRow) -> Option<Message> {
        let Some(Attachment::Image { key, .. } | Attachment::Sticker { key, .. }) = &row.attachment
        else {
            return None;
        };
        self.covered(row).then(|| {
            Message::Timeline(TimelineMsg::ShowPicture {
                row: Arc::clone(&row.id),
                key: Arc::clone(key),
            })
        })
    }

    /// What shows under `row` for its link.
    fn leads_of(&self, row: &TimelineRow) -> Leads<'_> {
        Leads {
            page: self.preview_of(row),
            steam: previewed_link(row).and_then(|href| in_steam(href)),
        }
    }

    /// What the link in `row` leads to, once looked up.
    fn preview_of(&self, row: &TimelineRow) -> Option<Page<'_>> {
        let (href, preview) = self.previews.of(self.timeline.room.as_ref(), row)?;
        let covered = self.covers_sender(row);
        Some(Page { href, preview, covered })
    }

    /// `placed`, the line of `row`, with what its height hangs on besides the row itself: its
    /// action bar, its picture's state, its link's preview, and whether it is a long message
    /// shown whole.
    fn with_look(&self, placed: Row, row: &TimelineRow, place: Place, look: Look<'_>) -> Row {
        let picture = match &row.attachment {
            Some(Attachment::Image { .. } | Attachment::Sticker { .. })
                if self.covered(row) =>
            {
                Some((0, u32::MAX))
            }
            Some(
                sent @ (Attachment::Image { key, .. } | Attachment::Sticker { key, .. }),
            ) => {
                let key = MediaKey::new(Arc::clone(key));
                let sticker = matches!(sent, Attachment::Sticker { .. });
                let size = if sticker {
                    PictureSize::Sticker
                } else {
                    PictureSize::Thumbnail
                };
                match look.pictures.get(&key, size) {
                    Some(
                        Shown::Ready { width, height, .. } | Shown::Moving { width, height, .. },
                    ) => Some((*width, *height)),
                    Some(Shown::Failed(_)) => Some((0, 0)),
                    // A picture let go of keeps its room.
                    Some(Shown::Loading) | None if !sticker => look.pictures.size_of(&key),
                    Some(Shown::Loading) | None => None,
                }
            }
            _ => None,
        };
        let voice = match &row.attachment {
            Some(Attachment::Voice { key, .. }) => Some(look.voice.sight(key)),
            _ => None,
        };
        // A planned call says when it reminds.
        let planned = row.event_id.as_ref().filter(|_| row.planned_call.is_some());
        let reminds = planned.is_some_and(|event| look.saved.reminder(event).is_some());
        let video = match &row.attachment {
            Some(Attachment::Audio { key, .. } | Attachment::Video { key, .. }) => {
                Some(look.videos.sight(key))
            }
            _ => None,
        };
        let bar = self.bar_open(&row.id);
        let long = self.open_long.contains(&row.id);
        // A plain row is most rows: it keeps its version as it is.
        let previewed = self.preview_of(row).map(|page| page.covered);
        let picking = self.is_picking(place);
        let event = row.event_id.as_ref();
        let translated = event.and_then(|event| look.translations.of(event));
        let more = voice.is_some() || video.is_some() || previewed.is_some() || reminds;
        let emoji = emoticon::come(&self.emoji_of(row), look.pictures);
        let more = more || translated.is_some() || emoji > 0;
        let plain = picture.is_none() && !more && !long;
        if !bar && plain && !self.looks_unusual(place, look) {
            return placed;
        }
        let shown = (picture, voice, video, previewed, reminds, translated, emoji);
        placed.with((bar, shown, long, look.compact, look.message_size, picking))
    }

    /// `drawn`, the row of `message`, lit when it is jumped to, picked, or names this account.
    fn lit<'a>(
        &self,
        message: &TimelineRow,
        drawn: Element<'a, Message>,
        place: Place,
        look: Look<'a>,
    ) -> container::Container<'a, Element<'a, Message>> {
        let id = &message.id;
        let lit = container(drawn)
            .width(iced::Length::Fill)
            .padding([if look.compact { 1 } else { 2 }, 4]);
        if place == Place::Room && self.keyed.as_ref() == Some(id)
            || jump::is_target(&self.timeline, message.event_id.as_ref())
        {
            lit.style(jump::target_style)
        } else if message.mentions_me {
            lit.style(mention_style).padding([2, 6])
        } else {
            let hovered = self.bar_open(id) || self.hovered.as_ref() == Some(id);
            let own = message.kind == RowKind::Message && look.own == Some(&message.sender_id);
            match (own, hovered) {
                (true, _) => lit.style(move |theme| own_style(theme, hovered)),
                (false, true) => lit.style(hovered_style),
                (false, false) => lit,
            }
        }
    }

    /// `drawn`, with the box that picks its message while messages are being picked.
    fn ticked<'a>(&'a self, message: &TimelineRow, drawn: Element<'a, Message>) -> Element<'a, Message> {
        let event = message.event_id.as_ref();
        match event.and_then(|event| self.selection.tick(event)) {
            Some(tick) => row![tick, drawn].spacing(8).boxed(),
            None => drawn,
        }
    }

    /// One row, lit when it mentions this account. One that `goes_on` from the message above
    /// is drawn without its sender.
    fn row_view<'a>(
        &'a self,
        message: &'a TimelineRow,
        goes_on: bool,
        place: Place,
        look: Look<'a>,
    ) -> Element<'a, Message> {
        let mut parts = RowLines {
            lines: Vec::new(),
            id: &message.id,
            event: message.event_id.as_ref(),
            place,
            bar_open: self.bar_open(&message.id),
            menu_open: self.menu_open(&message.id),
            picture_menu: self.picture_menu.as_ref(),
            quick: self.quick.unwrap_or(QUICK_REACTIONS),
            bar: None,
            kind: RowKind::Message,
            goes_on,
            said_below: said_below(message.attachment.as_ref()),
            time: None,
            sender: None,
            body: None,
            file: None,
            hide: None,
            copy: None,
            avatar: None,
            uncover: self.uncover(message),
            hideable: self.hideable(message),
            emoji: (!self.covers_sender(message)).then_some(look.emoji()),
            look,
            links: Vec::new(),
            open_long: self.open_long.contains(&message.id),
            open_spoilers: &self.open_spoilers,
            closed_spoiler: None,
            day_line: None,
            face: None,
            head: None,
            readers: None,
            leads: self.leads_of(message),
        };
        message.draw(&mut parts);
        let id = &message.id;
        let RowLines {
            lines,
            kind,
            day_line,
            face,
            head,
            bar,
            mut readers,
            time,
            ..
        } = parts;
        let mut words = Column::<Element<'_, Message>>::new()
            .spacing(2)
            .width(iced::Length::Fill);
        let (mut beside, mut over) = (None, None);
        if look.compact {
            beside = head;
            over = bar;
        } else if goes_on {
            over = bar;
        } else if let Some(head) = head {
            // The bar takes the empty end of the name line, where the "⋯" sits while it is
            // closed; the line is always the bar's height, so opening it moves nothing and
            // covers none of the message.
            let head = iced::widget::Row::with_children(head)
                .spacing(8)
                .align_y(iced::Alignment::Center)
                .height(BAR_HEIGHT)
                .push(iced::widget::Space::new().width(iced::Length::Fill).boxed())
                .extend(readers.take());
            let head = if look.actions_fit {
                head.extend(bar).boxed()
            } else {
                // Over the end of the line, as the name may take all of it.
                over_end(head.boxed(), bar)
            };
            words = words.push(head);
        }
        let words = words.extend(lines);
        let drawn: Element<'_, Message> = match (kind, face) {
            (RowKind::Message, _) if goes_on => {
                let time = time.filter(|_| self.bar_open(id));
                going_on(time.as_deref(), words.boxed(), readers, over)
            }
            (RowKind::Message, _) if look.compact => {
                compact_line(beside.unwrap_or_default(), words.boxed(), over)
            },
            (RowKind::Message, Some(face)) => row![face, words]
                .spacing(10)
                .align_y(iced::Alignment::Start)
                .boxed(),
            (RowKind::Message, None) => words.boxed(),
            // A notice is set in past the messages' words, as a quiet aside.
            _ if look.compact => words.boxed(),
            _ => container(words).padding([0, 58]).boxed(),
        };
        let may_pick = place == Place::Room && kind == RowKind::Message;
        let drawn = if may_pick { self.ticked(message, drawn) } else { drawn };
        let drawn = Column::<Element<'_, Message>>::new()
            .extend(day_line)
            .push(drawn)
            .spacing(6);
        let lit = self.lit(message, drawn.boxed(), place, look);
        let drawn = emoticon::asking_in(lit.boxed(), self.wanted_near(message), self.opened);
        pointed_at(drawn, id, kind)
    }
}

/// The row `id` as `drawn`, which shows its actions under the pointer. A right click on a
/// message opens its menu.
fn pointed_at<'a>(drawn: Element<'a, Message>, id: &Arc<str>, kind: RowKind) -> Element<'a, Message> {
    let row = mouse_area(drawn)
        .on_enter(Message::Timeline(TimelineMsg::Hover(Arc::clone(id))))
        .on_exit(Message::Timeline(TimelineMsg::Unhover(Arc::clone(id))));
    if kind == RowKind::Message {
        row.on_right_press(Message::Timeline(TimelineMsg::ToggleMenu(Arc::clone(id)))).boxed()
    } else {
        row.boxed()
    }
}

/// Whether `attachment` says its name or caption below. A player shows its time there instead.
const fn said_below(attachment: Option<&Attachment>) -> bool {
    matches!(
        attachment,
        Some(Attachment::File { .. } | Attachment::Image { .. } | Attachment::Sticker { .. })
    )
}

/// A message that goes on from the one above: its `words` under those, its `time` where the
/// picture would be, and its `bar` over the end that is left free for it.
fn going_on<'a>(
    time: Option<&str>,
    words: Element<'a, Message>,
    readers: Option<Element<'a, Message>>,
    bar: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let time = text(time.unwrap_or_default().to_owned())
        .size(look::size::CAPTION)
        .wrapping(text::Wrapping::None)
        .style(look::faint_text);
    let beside = container(time)
        .width(look::space::MESSAGE_AVATAR + 10.0)
        .center_y(GOES_ON_HEIGHT);
    let line = row![beside, words]
        .extend(readers)
        .push(iced::widget::Space::new().width(GOES_ON_END).boxed())
        .boxed();
    over_end(line, bar)
}

/// A message on one line with its time and sender, and its bar over the end of that line.
fn compact_line<'a>(
    head: Vec<Element<'a, Message>>,
    words: Element<'a, Message>,
    bar: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let line = iced::widget::Row::with_children(head)
        .push(words)
        .push(iced::widget::Space::new().width(COMPACT_END).boxed())
        .spacing(8)
        .boxed();
    over_end(line, bar)
}

/// `line`, with a message's `bar` over its end.
fn over_end<'a>(
    line: Element<'a, Message>,
    bar: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let Some(bar) = bar else {
        return line;
    };
    stack![line, container(bar).align_right(iced::Length::Fill)].boxed()
}

/// Whether the "New messages" line of `vm` goes above `row`.
fn starts_new(vm: &TimelineVm, row: &TimelineRow) -> bool {
    row.event_id.is_some() && row.event_id == vm.new_messages_line
}

/// The mark in front of a closed fold's summary.
pub const FOLD_CLOSED: &str = "▸";
/// The mark in front of an open fold's summary.
pub const FOLD_OPEN: &str = "▾";

/// A fold's summary, which opens or closes it.
fn fold_line(fold: &NoticeFold, open: bool) -> Element<'_, Message> {
    let mark = if open { FOLD_OPEN } else { FOLD_CLOSED };
    let toggle = Message::Timeline(TimelineMsg::ToggleFold(Arc::clone(&fold.first)));
    let summary = text(format!("{mark} {}", fold.summary))
        .size(12)
        .style(text::secondary);
    container(focusable_button(summary, toggle).style(look::ghost))
        .padding([0, 16])
        .boxed()
}

/// `lines` with room at their right for the scroll bar, which is drawn over what it scrolls.
fn beside_bar(lines: Column<Element<'_, Message>>) -> Column<Element<'_, Message>> {
    lines.padding(iced::Padding::ZERO.right(SCROLL_BAR))
}

/// How much room the scroll bar takes, with a gap beside it.
const SCROLL_BAR: f32 = 14.0;

/// The line above the first message not yet read: [`NEW_MESSAGES`] after a rule.
fn new_messages_line<'a>() -> Element<'a, Message> {
    container(
        row![
            rule::horizontal(1).style(new_messages_rule),
            text(tr(NEW_MESSAGES)).size(12).font(mention_font()).style(text::primary)
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    )
    .boxed()
}

/// The sender's disc: their picture once it has loaded, else their initial on their colour.
fn sender_avatar<'a>(
    sender: &str,
    sender_id: &UserId,
    picture: Option<&Shown>,
) -> Element<'a, Message> {
    const FACE: f32 = look::space::MESSAGE_AVATAR;
    let style = container::Style {
        border: iced::Border::default().rounded(FACE / 2.0),
        ..disc_style(sender_id.as_str())
    };
    if let Some(Shown::Ready { handle, .. }) = picture {
        // Rounded as the disc is, so a picture and an initial line up.
        return image(handle.clone())
            .width(FACE)
            .height(FACE)
            .content_fit(iced::ContentFit::Cover)
            .border_radius(style.border.radius)
            .boxed();
    }
    container(
        text(initial(sender))
            .size(look::size::TITLE)
            .color(iced::Color::WHITE),
    )
    .center(FACE)
    .style(move |_| style)
    .boxed()
}

/// The pill over the top of the rows, saying `words`: pressed, it jumps up to the line.
fn new_messages_pill_button<'a>(words: String) -> Element<'a, Message> {
    let jump = Message::Timeline(TimelineMsg::JumpToNew);
    container(focusable_button(text(words).size(look::size::SMALL), jump).style(look::primary))
        .center_x(iced::Length::Fill)
        .padding(6)
        .boxed()
}

/// Where the "New messages" line is drawn in the room's timeline, as [`marked_spot`] finds it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineSpot {
    /// The line is scrolled out of view above.
    pub above: bool,
    /// The offset, from the bottom as the timeline is anchored there, that brings the line
    /// into view near the top.
    pub jump: f32,
    /// The height of the view, and of all it scrolls over.
    pub view: f32,
    pub content: f32,
    /// How far below the top of the content the line is, less a small margin.
    pub from_top: f32,
    /// The height of the line.
    pub height: f32,
    /// How far below the top of the content the view is.
    pub seen_from: f32,
}

/// Find the marked row ([`NearRows::mark`]) of the list that `scroll` scrolls: the "New
/// messages" line, unless there is a row to scroll to. `None` when it is not drawn.
#[must_use]
pub fn marked_spot(scroll: iced::widget::Id) -> impl Operation<Option<LineSpot>> {
    FindLine::within(scroll)
}

struct FindLine {
    scroll: iced::widget::Id,
    /// The timeline's viewport height and its content's height.
    sizes: Option<(f32, f32)>,
    /// Where the timeline's content starts.
    content_top: Option<f32>,
    /// The part of the content in view, in content position.
    in_view: Option<Rectangle>,
    /// The line's bounds and the part of the content in view, both in content position.
    line: Option<(Rectangle, Rectangle)>,
}

impl FindLine {
    const fn within(scroll: iced::widget::Id) -> Self {
        Self {
            scroll,
            sizes: None,
            content_top: None,
            in_view: None,
            line: None,
        }
    }
}

impl Operation<Option<LineSpot>> for FindLine {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Option<LineSpot>>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&iced::widget::Id>,
        bounds: Rectangle,
        content: Size,
        _translation: Vector,
        _state: &mut dyn operation::Scrollable,
    ) {
        if id == Some(&self.scroll) {
            self.sizes = Some((bounds.height, content.height));
        }
    }

    fn container(&mut self, id: Option<&iced::widget::Id>, bounds: Rectangle, viewport: &Rectangle) {
        if id == Some(&self.scroll) {
            self.content_top = Some(bounds.y);
            self.in_view = Some(*viewport);
        }
    }

    fn custom(
        &mut self,
        _id: Option<&iced::widget::Id>,
        _bounds: Rectangle,
        state: &mut dyn std::any::Any,
    ) {
        // The list knows where the line is, built or not.
        if let Some(marked) = state.downcast_ref::<Rows>().and_then(|rows| rows.marked) {
            self.line = self.in_view.map(|in_view| (marked, in_view));
        }
    }

    fn finish(&self) -> Outcome<Option<LineSpot>> {
        let spot = self.sizes.zip(self.content_top).zip(self.line).map(
            |(((view, content), top), (line, in_view))| {
                let from_top = line.y - top - JUMP_MARGIN;
                LineSpot {
                    above: line.y + line.height <= in_view.y,
                    jump: ((content - view).max(0.0) - from_top).max(0.0),
                    view,
                    content,
                    from_top,
                    height: line.height,
                    seen_from: in_view.y - top,
                }
            },
        );
        Outcome::Some(spot)
    }
}

/// The accent rule of the "New messages" line.
fn new_messages_rule(theme: &Theme) -> rule::Style {
    rule::Style {
        color: theme.palette().primary.base.color,
        ..rule::default(theme)
    }
}

/// The line that starts a new day: its name between two rules. The name opens the card that goes
/// to another day.
fn day_divider<'a>(day: &str) -> Element<'a, Message> {
    row![
        rule::horizontal(1).style(hairline_rule),
        focusable_button(
            text(day.to_owned()).size(look::size::SMALL),
            Message::JumpDate(JumpDateMsg::Open),
        )
        .padding([0, 4])
        .style(look::ghost),
        rule::horizontal(1).style(hairline_rule)
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center)
    .boxed()
}

/// The font of a mention in a message's text: bold.
fn mention_font() -> Font {
    Font {
        weight: font::Weight::Bold,
        ..Font::default()
    }
}

/// The tint behind a message that mentions this account.
fn mention_style(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(look::accent(theme).scale_alpha(0.10).into()),
        border: iced::Border {
            color: look::accent(theme).scale_alpha(0.45),
            width: 1.0,
            radius: look::radius::ROW.into(),
        },
        ..container::Style::default()
    }
}


/// A button on a message's action bar: compact, so the bar fits the name line.
/// The "⋯" of the message in the row with this id, for the keyboard to go to.
#[must_use]
pub fn actions_id(row: &str) -> iced::widget::Id {
    format!("timeline.actions {row}").into()
}

fn bar_button(face: Element<'_, Message>, press: Message) -> Element<'_, Message> {
    focusable_button(face, press)
        .padding([1, 5])
        .style(look::ghost)
        .boxed()
}

/// A line of a message's action menu.
fn menu_line<'a>(
    icon: Icon,
    label: impl text::IntoFragment<'a>,
    press: Message,
) -> Element<'a, Message> {
    menu_press(crate::menu::face(icon, label, false), press)
}

fn menu_press(face: Element<'_, Message>, press: Message) -> Element<'_, Message> {
    focusable_button(face, press)
        .width(iced::Length::Fill)
        .padding([5, 10])
        .style(look::plain_row)
        .boxed()
}

/// The tint behind a message of this account, stronger while the pointer is over it.
fn own_style(theme: &Theme, hovered: bool) -> container::Style {
    let tint = if hovered { 0.16 } else { 0.10 };
    container::Style {
        background: Some(look::accent(theme).scale_alpha(tint).into()),
        ..hovered_style(theme)
    }
}

/// The faint frost behind the row under the pointer or with its bar open.
fn hovered_style(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(look::hover(theme).into()),
        border: iced::Border::default().rounded(look::radius::ROW),
        ..container::Style::default()
    }
}

/// A rule in the hairline colour.
fn hairline_rule(theme: &Theme) -> rule::Style {
    rule::Style {
        color: look::edge(theme),
        ..rule::default(theme)
    }
}

/// A sender's name: no frame, a faint frost under the pointer.
fn bare(theme: &Theme, status: button::Status) -> button::Style {
    button::Style {
        background: matches!(status, button::Status::Hovered | button::Status::Pressed)
            .then(|| look::hover(theme).into()),
        border: iced::Border::default().rounded(look::radius::ROW),
        ..button::Style::default()
    }
}

/// How people's names are coloured.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Names {
    /// Each person's name has their own colour.
    #[default]
    Coloured,
    /// Every name is the colour of the words.
    Plain,
}

/// The colour of `sender`'s name when names are coloured as `names` says.
fn name_colour(sender: &UserId, names: Names, theme: &Theme) -> iced::Color {
    match names {
        Names::Coloured => readable(look::color(photon_api::style::avatar_color(sender.as_str())), theme),
        Names::Plain => look::main(theme),
    }
}

/// A sender's avatar colour moved towards that of the words, so the name reads on the card.
fn readable(colour: iced::Color, theme: &Theme) -> iced::Color {
    colour.mix(look::main(theme), 0.35)
}

/// `pill`, a reaction's chip, which says who reacted while the pointer rests on it.
fn who_reacted<'a>(pill: Element<'a, Message>, chip: &ReactionChip) -> Element<'a, Message> {
    let who = column![
        text(chip.key.to_string()).size(28),
        text(chip.who.to_string()).size(look::size::SMALL),
    ]
    .spacing(4)
    .align_x(iced::Center);
    let card = container(who)
        .width(iced::Fit.max(WHO_WIDTH))
        .padding([6, 10])
        .style(look::raised);
    tooltip(pill, card)
        .position(tooltip::Position::Top)
        .gap(4)
        .boxed()
}

/// A reaction chip: a rounded frost pill, edged in the accent when it is this account's.
pub(crate) fn chip_style(mine: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let frost = match status {
            button::Status::Hovered | button::Status::Pressed => look::badge(theme),
            button::Status::Active | button::Status::Disabled => look::field_fill(theme),
        };
        let (fill, edge) = if mine {
            (
                look::accent(theme).scale_alpha(0.18),
                look::accent(theme).scale_alpha(0.7),
            )
        } else {
            (frost, look::edge(theme))
        };
        button::Style {
            background: Some(fill.into()),
            text_color: look::main(theme),
            border: iced::Border {
                color: edge,
                width: 1.0,
                radius: 10.0.into(),
            },
            ..button::Style::default()
        }
    }
}

/// A piece of a message's text, drawn plain, bold as a mention, or as a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run<'a> {
    pub text: &'a str,
    pub mention: bool,
    /// Where the piece goes when pressed, when it is (part of) a link.
    pub link: Option<&'a Arc<str>>,
}

/// `body` cut into runs where a mention or a link starts or ends. A span that does not lie on
/// the text, or overlaps the one before of its kind, is left out.
///
/// A link the core has a name for shows it in place of its address.
#[must_use]
pub fn body_runs<'a>(
    body: &'a str,
    mentions: &[MentionSpan],
    links: &'a [LinkSpan],
) -> Vec<Run<'a>> {
    let mentions = on_text(body, mentions.iter().map(|m| (m.start, m.end, ())));
    let linked = on_text(body, links.iter().map(|l| (l.start, l.end, l)));
    let mut cuts: Vec<usize> = vec![0, body.len()];
    for (start, end) in mentions
        .iter()
        .map(|&(start, end, ())| (start, end))
        .chain(linked.iter().map(|&(start, end, _)| (start, end)))
    {
        cuts.push(start);
        cuts.push(end);
    }
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .filter_map(|pair| {
            let (&start, &end) = (pair.first()?, pair.get(1)?);
            let text = body.get(start..end).filter(|text| !text.is_empty())?;
            let covers = |from: usize, to: usize| from <= start && end <= to;
            let link = linked.iter().find(|&&(from, to, _)| covers(from, to));
            let name = link
                .filter(|&&(from, to, _)| (from, to) == (start, end))
                .and_then(|(_, _, link)| link.name.as_deref());
            Some(Run {
                text: name.unwrap_or(text),
                mention: mentions.iter().any(|&(from, to, ())| covers(from, to)),
                link: link.map(|(_, _, link)| &link.href),
            })
        })
        .collect()
}

/// The `(start, end, what)` spans that lie on `body` in order, each after the one before.
fn on_text<T>(body: &str, spans: impl Iterator<Item = (usize, usize, T)>) -> Vec<(usize, usize, T)> {
    let mut kept: Vec<(usize, usize, T)> = Vec::new();
    for (start, end, what) in spans {
        let after = kept.last().is_none_or(|&(_, before, _)| before <= start);
        if after && start < end && body.get(start..end).is_some() {
            kept.push((start, end, what));
        }
    }
    kept
}

/// The menu line that sends a message on to other rooms.
pub const FORWARD: &str = "Forward…";
/// The mark on an edited message, which shows what it said before.
pub const EDITED: &str = "(edited)";
/// The menu line that reports a message to whoever runs the homeserver.
pub const REPORT: &str = "Report…";
/// The menu line that shows the JSON a message came as.
pub const VIEW_SOURCE: &str = "View source";
/// The menu line that marks the room unread from a message.
pub const UNREAD_FROM: &str = "Mark unread from here";
/// The label of the bar button that copies a permalink to the message.
pub const COPY_LINK: &str = "Copy link";
/// The menu line that copies a message's words.
pub const COPY_TEXT: &str = "Copy text";
/// Under a message with a link to a game: shows the game in Steam, where it can be played.
pub const OPEN_IN_STEAM: &str = "Open in Steam";
/// The label of the menu line that opens the message's next closed spoiler.
pub const SHOW_SPOILER: &str = "Show spoiler";
/// How many of a message's links its bar offers to open.
const LINK_BUTTONS: usize = 3;
/// How many of its custom emoji a menu offers to hide at once.
const HIDE_LINES: usize = 5;
/// How much of a link its bar button shows, in characters.
const LINK_LABEL_CHARS: usize = 32;

/// The menu line that hides the custom emoji `name` everywhere, its name cut short.
#[must_use]
pub fn always_hide(name: &str) -> String {
    let mut short: String = name.chars().take(LINK_LABEL_CHARS).collect();
    if name.chars().nth(LINK_LABEL_CHARS).is_some() {
        short.push('…');
    }
    tr!("Always hide {name}", name = short)
}

/// The bar button that opens `href`: the link without its scheme, cut short.
#[must_use]
pub fn link_label(href: &str) -> String {
    if let Some(command) = href.strip_prefix(COMMAND_SCHEME) {
        return tr!("Write {command}", command = command);
    }
    let bare = href.split_once("://").map_or(href, |(_, rest)| rest);
    let mut label: String = bare.chars().take(LINK_LABEL_CHARS).collect();
    if bare.chars().nth(LINK_LABEL_CHARS).is_some() {
        label.push('…');
    }
    tr!("Open {label}", label = label)
}

/// Which pictures of the open room are covered.
#[derive(Debug, Clone)]
pub struct Covers {
    pub media: Arc<ShowMediaVm>,
    /// Anyone can join the room.
    pub public_room: bool,
}

impl Covers {
    #[must_use]
    pub fn covers(&self, row: &TimelineRow) -> bool {
        self.media.covers(row, self.public_room)
    }

    /// The same for a file on the files page.
    #[must_use]
    pub fn covers_file(&self, file: &RoomFile) -> bool {
        self.media
            .covers_sent(&file.attachment, &file.sender_id, self.public_room)
    }
}

/// What a row's link leads to.
#[derive(Clone, Copy)]
struct Page<'a> {
    href: &'a Arc<str>,
    preview: &'a LinkPreview,
    /// Its picture is covered, so it is neither fetched nor shown.
    covered: bool,
}

/// What drawing a row needs from outside the timeline.
#[derive(Clone, Copy)]
pub struct Look<'a> {
    pictures: &'a Pictures,
    pins: &'a PinsArea,
    aloud: &'a ReadAloudArea,
    translations: &'a TranslationsArea,
    voice: &'a VoiceMessagesArea,
    videos: &'a VideosArea,
    saved: &'a SavedArea,
    say: Words,
    compact: bool,
    /// All of a message's quick actions fit beside its name.
    actions_fit: bool,
    /// The size of the words of messages, in percent; `None` for the usual.
    message_size: Option<u16>,
    names: Names,
    /// Whose messages stand out.
    own: Option<&'a UserId>,
    /// Shift is held, so Delete does not ask first.
    shift: bool,
    /// What custom emoji and stickers that move go by.
    clock: Clock,
}

impl<'a> Look<'a> {
    /// The same in a window that has the focus, or not.
    #[must_use]
    pub const fn awake(mut self, awake: bool) -> Self {
        self.clock = self.clock.awake(awake);
        self
    }

    const fn emoji(&self) -> emoticon::Source<'a> {
        emoticon::Source {
            pictures: self.pictures,
            clock: self.clock,
        }
    }

    /// How much larger than usual the words of messages are.
    fn scale(&self) -> f32 {
        self.message_size
            .map_or(1.0, |percent| f32::from(percent) / 100.0)
    }
}

/// Where the link of a row leads.
struct Leads<'a> {
    page: Option<Page<'a>>,
    /// The address that shows the game it links to in Steam.
    steam: Option<String>,
}

/// One row's pieces as lines, in the order the row hands them over.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each says one thing of the row, and none rules out another"
)]
struct RowLines<'a> {
    lines: Vec<Element<'a, Message>>,
    /// The row's id, which its action bar button names.
    id: &'a Arc<str>,
    /// The row's event, which its reaction chips and action bar act on; `None` for a local
    /// echo.
    event: Option<&'a EventId>,
    place: Place,
    /// The row's action bar shows.
    bar_open: bool,
    /// The row's action menu, with the actions past the bar's, is open.
    menu_open: bool,
    /// The row whose picture has its menu open.
    picture_menu: Option<&'a Arc<str>>,
    /// The reactions the bar offers.
    quick: QuickReactions,
    /// The row's "⋯" and, while open, its action bar before it, at the name line's end.
    bar: Option<Element<'a, Message>>,
    /// What kind of row this is: a message, or a notice drawn as one quiet line.
    kind: RowKind,
    /// The message goes on from the one above, so it is drawn without its sender.
    goes_on: bool,
    /// The row's file or picture says its name or caption below, so its words need not.
    said_below: bool,
    /// The time of a notice, which follows its words on the line, or of a message that goes on.
    time: Option<Arc<str>>,
    /// Who sent the row, once its header is drawn, kept only while the bar shows; a reply
    /// names them.
    sender: Option<Arc<str>>,
    /// What the row says, once its body is drawn, kept only while the bar shows; the delete
    /// card shows it.
    body: Option<Arc<str>>,
    /// The row's picture or file, once drawn, kept only while the bar shows; Save and Open
    /// act on it.
    file: Option<(MediaKey, Arc<str>)>,
    /// What hides the row's picture, while it shows.
    hide: Option<Message>,
    /// What copies that file, when it is a picture.
    copy: Option<Message>,
    /// Who has read up to the message, at the name line's end.
    readers: Option<Element<'a, Message>>,
    /// What the row's link leads to, and its address.
    leads: Leads<'a>,
    /// The sender's picture, which the header draws.
    avatar: Option<MediaKey>,
    /// What shows the row's picture, while it is covered.
    uncover: Option<Message>,
    /// What the menu can hide everywhere: its line, and the picture.
    hideable: Vec<(String, MediaKey)>,
    /// Where the custom emoji come from. `None` while pictures from the sender are covered.
    emoji: Option<emoticon::Source<'a>>,
    look: Look<'a>,
    /// Where the row's links go, kept only while the bar shows; the bar offers to open them.
    links: Vec<Arc<str>>,
    /// The person asked to see all of the row's long message.
    open_long: bool,
    /// The spoilers the person opened, in every row.
    open_spoilers: &'a HashSet<(Arc<str>, u32)>,
    /// The row's first spoiler still closed, kept only while the bar shows; the bar opens it.
    closed_spoiler: Option<u32>,
    /// The day divider above the row, drawn across the whole width.
    day_line: Option<Element<'a, Message>>,
    /// The sender's disc, beside the row's lines.
    face: Option<Element<'a, Message>>,
    /// The sender's name and the time, the first line beside the disc.
    head: Option<Vec<Element<'a, Message>>>,
}

impl RowLines<'_> {
    /// A voice message, a video or a song where it can play, and otherwise its name, as for any file.
    fn clip_or_file(&mut self, attachment: &Attachment, name: &Arc<str>) {
        if let Attachment::Voice {
            key,
            length,
            loudness,
            ..
        } = attachment
            && self.look.voice.can_play
        {
            self.push(self.look.voice.view(key, *length, loudness));
            return;
        }
        let videos = self.look.videos;
        if videos.can_play
            && let Some(video) = videos.view(attachment, self.event, self.look.pictures)
        {
            self.push(video);
            return;
        }
        if let Attachment::File { size, key, .. } = attachment {
            self.push(file_line(&MediaKey::new(Arc::clone(key)), name, *size));
        } else {
            self.push(text(name.to_string()).size(12).boxed());
        }
        if let Attachment::Audio { caption, .. }
        | Attachment::File { caption, .. }
        | Attachment::Video { caption, .. } = attachment
            && let Some(caption) = caption
        {
            self.push(text(caption.to_string()).size(look::size::BODY * self.look.scale()).boxed());
        }
    }

    /// A sticker, which moves if it can. Until it has come its name shows, and when it is refused
    /// as too large, its name opens it in the viewer, which takes larger ones.
    fn sticker(&mut self, name: &Arc<str>, key: &Arc<str>, media: &MediaKey) {
        let picture: Element<'_, Message> =
            match self.look.pictures.get(media, PictureSize::Sticker) {
                Some(Shown::Ready {
                    handle,
                    width,
                    height,
                }) => {
                    let drawn = fit_within((*width, *height), STICKER_BOX);
                    image(handle.clone())
                        .width(drawn.width)
                        .height(drawn.height)
                        .boxed()
                }
                Some(Shown::Moving {
                    frames,
                    width,
                    height,
                }) => {
                    let drawn = fit_within((*width, *height), STICKER_BOX);
                    playing(frames.clone(), drawn).by(self.look.clock).boxed()
                }
                Some(Shown::Failed(_)) => {
                    let open = Message::Viewer(ViewerMsg::Open {
                        key: Arc::clone(key),
                        name: Arc::clone(name),
                    });
                    focusable_button(text(name.to_string()), open)
                        .style(look::ghost)
                        .boxed()
                }
                Some(Shown::Loading) | None => text(name.to_string()).style(look::quiet_text).boxed(),
            };
        let says = container(text(name.to_string()).size(look::size::SMALL))
            .padding([4, 8])
            .style(look::raised);
        self.push(
            picture_menu::under(
                tooltip(picture, says)
                    .position(tooltip::Position::Bottom)
                    .gap(4)
                    .boxed(),
                self.id,
                (media, name),
                self.picture_menu == Some(self.id),
            ),
        );
    }

    /// A picture.
    fn sight(&mut self, attachment: &Attachment, name: &Arc<str>, key: &Arc<str>, media: &MediaKey) {
        if matches!(attachment, Attachment::Sticker { .. }) {
            self.sticker(name, key, media);
            return;
        }
        let picture: Element<'_, Message> =
            match self.look.pictures.get(media, PictureSize::Thumbnail) {
                Some(Shown::Ready {
                    handle,
                    width,
                    height,
                }) => {
                    let drawn = fit_within((*width, *height), THUMBNAIL_BOX);
                    // It fills the still picture's place, so nothing around it moves. The
                    // viewer may hold the frames too, so ask whether this row plays.
                    match self.look.pictures.get(media, PictureSize::Moving) {
                        Some(Shown::Moving { frames, .. }) if self.bar_open => {
                            playing(frames.clone(), drawn).boxed()
                        }
                        _ => image(handle.clone())
                            .width(drawn.width)
                            .height(drawn.height)
                            .boxed(),
                    }
                }
                Some(Shown::Failed(_)) => {
                    text((self.look.say)(MessageId::ImageUnavailable)).boxed()
                }
                Some(Shown::Moving { .. } | Shown::Loading) | None => {
                    let loading = text(tr(LOADING_PICTURE));
                    // Its place is as large as it will be, so the messages around it stay where
                    // they are when it comes.
                    let said = match attachment {
                        Attachment::Image { width, height, .. } => width.zip(*height),
                        _ => None,
                    };
                    match self.look.pictures.size_of(media).or(said) {
                        Some(natural) => {
                            let drawn = fit_within(natural, THUMBNAIL_BOX);
                            container(loading)
                                .width(drawn.width)
                                .height(drawn.height)
                                .clip(true)
                                .boxed()
                        }
                        None => loading.boxed(),
                    }
                }
            };
        let moves = matches!(attachment, Attachment::Image { moves: true, .. });
        let mark = if moves { MOVES } else { "" };
        let open = Message::Viewer(ViewerMsg::Open {
            key: Arc::clone(key),
            name: Arc::clone(name),
        });
        let by_key = PictureMenuMsg::OpenByKey(Arc::clone(self.id));
        let button = focusable_button(
            column![picture, text(format!("{mark}{name}")).size(12)],
            open,
        )
        .on_menu(Message::PictureMenu(by_key))
        .style(look::ghost)
        .boxed();
        self.push(picture_menu::under(
            button,
            self.id,
            (media, name),
            self.picture_menu == Some(self.id),
        ));
    }
}

impl RowParts for RowLines<'_> {
    fn row(&mut self, _id: &str, kind: RowKind) {
        self.kind = kind;
    }

    fn day(&mut self, day: &str) {
        self.day_line = Some(day_divider(day));
    }

    fn avatar(&mut self, key: &str) {
        self.avatar = Some(MediaKey::new(Arc::from(key)));
    }

    fn header(&mut self, sender: &str, sender_id: &UserId, time: &str) {
        if self.kind != RowKind::Message {
            // A notice's sentence names who did it; only its time is kept, for after it.
            self.time = Some(Arc::from(time));
            return;
        }
        if self.bar_open {
            self.sender = Some(Arc::from(sender));
        }
        if self.goes_on {
            self.time = Some(Arc::from(time));
            return;
        }
        let picture = self
            .avatar
            .as_ref()
            .and_then(|key| self.look.pictures.get(key, PictureSize::Avatar));
        let compact = self.look.compact;
        self.face = (!compact).then(|| sender_avatar(sender, sender_id, picture));
        let (id, names) = (sender_id.clone(), self.look.names);
        let name_style = move |theme: &Theme| text::Style {
            color: Some(name_colour(&id, names, theme)),
            ..text::default(theme)
        };
        let size = if compact {
            look::size::BODY * self.look.scale()
        } else {
            look::size::BODY
        };
        let name = text(sender.to_owned())
            .size(size)
            .font(mention_font())
            .style(name_style);
        let name = if compact {
            // A long name takes more lines, not the room of what is said.
            container(name).width(iced::Fit.max(COMPACT_NAME))
        } else {
            container(name)
        };
        let name = focusable_button(name, Message::OpenProfile(sender_id.clone()))
            .padding(0)
            .style(bare)
            .boxed();
        let time = text(time.to_owned())
            .size(look::size::SMALL)
            .style(look::faint_text);
        self.head = Some(if compact {
            // As tall as a line of the words, so the small time stands level with them.
            let line = look::size::BODY * 1.3 * self.look.scale();
            vec![container(time).center_y(line).boxed(), name]
        } else {
            vec![name, time.boxed()]
        });
    }

    fn trust(&mut self, issue: TrustIssue) {
        // Only a message has a name line, and only a message carries an issue.
        if let Some(head) = &mut self.head {
            head.push(trust::mark(issue));
        }
    }

    fn readers(&mut self, readers: &ReadersRow) {
        self.readers = Some(readers::faces(readers, self.look.pictures));
    }

    fn quote(&mut self, quote: &str, quoted: Option<&EventId>) {
        let line = row![
            container(iced::widget::Space::new())
                .width(2)
                .height(16)
                .style(|theme| container::Style::default().background(look::accent(theme))),
            text(quote.to_owned())
                .size(look::size::SMALL)
                .style(look::quiet_text)
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        self.push(match quoted {
            Some(event) => {
                let answered = event.clone();
                let go = Message::Jump(self.event.map_or_else(
                    || JumpMsg::ShowMessage(event.clone()),
                    |reply| JumpMsg::ShowAnswered {
                        reply: reply.clone(),
                        answered,
                    },
                ));
                focusable_button(line, go).padding(0).style(bare).boxed()
            }
            None => line.boxed(),
        });
    }

    fn body(
        &mut self,
        body: &str,
        mentions: &[MentionSpan],
        links: &[LinkSpan],
        _mentions_me: bool,
    ) {
        if self.kind != RowKind::Message {
            let time = self.time.as_deref().unwrap_or_default();
            let size = if self.kind == RowKind::Call {
                look::size::MESSAGE
            } else {
                look::size::SMALL
            };
            // A notice ends with its link, if it has one, which is a button for the keyboard.
            let link = links.last().and_then(|link| {
                Some((body.get(..link.start)?, body.get(link.start..link.end)?, link))
            });
            let words = link.map_or(body, |(words, ..)| words.trim_end());
            let words = text(format!("{words}   {time}"))
                .size(size)
                .style(look::quiet_text);
            self.push(match link {
                Some((_, label, link)) => {
                    let go = TimelineMsg::OpenLink(Arc::clone(&link.href));
                    let label = text(label.to_owned()).size(size);
                    row![words, focusable_button(label, Message::Timeline(go)).padding([2, 8])]
                        .spacing(8)
                        .align_y(iced::Alignment::Center)
                        .wrap()
                        .boxed()
                }
                None => words.boxed(),
            });
            return;
        }
        if self.bar_open {
            self.body = Some(Arc::from(body));
            self.links = links.iter().map(|link| Arc::clone(&link.href)).collect();
        }
        // Words that lead somewhere stay, as the name below a picture does not.
        if self.said_below && mentions.is_empty() && links.is_empty() {
            self.push_translation();
            return;
        }
        // A message's words can be selected with the mouse, across messages too, and copied
        // with Ctrl+C (Cmd+C on macOS): iced's own text selection (spec 017 R2).
        if mentions.is_empty() && links.is_empty() {
            self.push_words(
                body,
                text(body.to_owned())
                    .size(look::size::MESSAGE * self.look.scale())
                    .style(look::main_text)
                    .selectable(true)
                    .boxed(),
            );
            self.push_translation();
            return;
        }
        // Each mention stands out in bold, the row itself lit when it is this account; each
        // link is underlined and opens on a press.
        let bold = mention_font();
        let spans: Vec<text::Span<'_, Arc<str>>> = body_runs(body, mentions, links)
            .into_iter()
            .map(|run| {
                let piece = span(run.text.to_owned()).font_maybe(run.mention.then_some(bold));
                match run.link {
                    Some(href) => piece.link(Arc::clone(href)).underline(true),
                    None => piece,
                }
            })
            .collect();
        self.push_words(
            body,
            finger_tap(
                rich_text(spans)
                    .size(look::size::MESSAGE * self.look.scale())
                    .style(look::main_text)
                    .selectable(true)
                    .on_link_click(|href| Message::Timeline(TimelineMsg::OpenLink(href)))
                    .boxed(),
            ),
        );
        self.push_preview();
    }

    fn formatted(
        &mut self,
        formatted: &FormattedBody,
        body: &str,
        links: &[LinkSpan],
        mentions_me: bool,
    ) {
        if self.kind != RowKind::Message {
            self.body(body, &[], links, mentions_me);
            return;
        }
        let row = self.id;
        let opened = self.open_spoilers;
        let open = |index| opened.contains(&(Arc::clone(row), index));
        if self.bar_open {
            self.body = Some(Arc::from(body));
            self.links = formatted::addresses(formatted, open);
            self.closed_spoiler = formatted::next_closed(formatted, open);
        }
        let scale = self.look.scale();
        let drawn = formatted::Drawn {
            row,
            scale,
            open: &open,
            emoji: self.emoji,
        };
        self.push_words(body, formatted::view(formatted, drawn));
        self.push_preview();
    }

    fn attachment(&mut self, attachment: &Attachment) {
        let (Attachment::Image { name, key, .. }
        | Attachment::Sticker { name, key, .. }
        | Attachment::Audio { name, key, .. }
        | Attachment::Video { name, key, .. }
        | Attachment::Voice { name, key, .. }
        | Attachment::File { name, key, .. }) = attachment;
        let media = MediaKey::new(Arc::clone(key));
        if self.bar_open {
            self.file = Some((media.clone(), Arc::clone(name)));
            self.copy = matches!(
                attachment,
                Attachment::Image { .. } | Attachment::Sticker { .. }
            )
            .then(|| picture_menu::copy(&media, name));
        }
        if matches!(
            attachment,
            Attachment::Audio { .. }
                | Attachment::File { .. }
                | Attachment::Video { .. }
                | Attachment::Voice { .. }
        ) {
            self.clip_or_file(attachment, name);
            return;
        }
        if let Some(show) = self.uncover.take() {
            let words = text(show_label(name)).size(look::size::SMALL);
            self.push(
                focusable_button(words, show)
                    .padding([4, 10])
                    .style(look::secondary)
                    .boxed(),
            );
            return;
        }
        if self.bar_open {
            let hide = TimelineMsg::HidePicture(Arc::clone(self.id));
            self.hide = Some(Message::Timeline(hide));
        }
        self.sight(attachment, name, key, &media);
    }

    fn planned_call(&mut self, call: &PlannedCallRow, body: &str) {
        if self.bar_open {
            self.body = Some(Arc::from(body));
        }
        let reminder = self.event.and_then(|event| self.look.saved.reminder(event));
        self.push(planned_calls::planned_call(call, self.event, reminder));
        self.push_translation();
    }

    fn poll(&mut self, poll: &PollRow, body: &str) {
        if self.bar_open {
            self.body = Some(Arc::from(body));
        }
        self.push(polls::poll(poll, self.event));
        self.push_translation();
    }

    fn reactions(&mut self, chips: &[ReactionChip]) {
        let Some(event) = self.event else {
            // Nothing can act on a local echo yet: its chips are words.
            let labels: Vec<&str> = chips.iter().map(|chip| &*chip.label).collect();
            self.push(text(labels.join("  ")).size(12).boxed());
            return;
        };
        let chips = chips.iter().map(|chip| {
            let press = Message::Timeline(TimelineMsg::React {
                event: event.clone(),
                key: Arc::clone(&chip.key),
            });
            // Edged in the accent when this account is one of the reactors, so pressing takes
            // it back.
            let pill = focusable_button(text(chip.label.to_string()).size(look::size::SMALL), press)
                .padding([2, 8])
                .style(chip_style(chip.mine));
            who_reacted(pill.boxed(), chip)
        });
        self.push(row(chips).spacing(4).boxed());
    }

    fn call_back(&mut self, call: CallBack) {
        let button = focusable_button(
            text(call.label()).size(look::size::SMALL),
            Message::CallBack(call.kind),
        )
        .padding([2, 8])
        .style(look::secondary)
        .boxed();
        self.push(button);
    }

    fn thread(&mut self, link: &ThreadLink) {
        let open = Message::Timeline(TimelineMsg::OpenThread(link.root.clone()));
        self.push(
            focusable_button(
                text(link.label.to_string())
                    .size(look::size::SMALL)
                    .style(look::accent_text),
                open,
            )
            .padding([2, 8])
            .style(look::secondary)
            .boxed(),
        );
    }

    fn status(&mut self, status: &SendStatus, cancel: Option<&UnsentId>) {
        let line = match status {
            SendStatus::Uploading(percent) => {
                transfers::upload(status.label().into_owned(), *percent)
            }
            SendStatus::Sending => text(status.label())
                .size(look::size::SMALL)
                .style(look::faint_text)
                .boxed(),
            SendStatus::NotSent(unsent) => unsent::line(unsent),
        };
        self.push(match cancel {
            Some(message) => unsent::on_its_way(line, message),
            None => line,
        });
    }

    fn edited(&mut self) {
        let mark = text(tr(EDITED)).size(look::size::SMALL).style(look::faint_text);
        let mark = if let Some(event) = self.event {
            let see = Message::Edits(EditsMsg::Open(event.clone()));
            focusable_button(mark, see).padding(0).style(look::ghost).boxed()
        } else {
            mark.boxed()
        };
        self.push(mark);
    }

    fn actions(&mut self, actions: RowActions<'_>) {
        if let (Some(unlock), Some(event)) = (actions.acts.unlock, actions.event_id) {
            self.push(unreadable::button(unlock, event));
        }
        if let (true, Some(event)) = (actions.acts.uncover, actions.event_id) {
            self.push(hidden_words::button(event));
        }
        // No bar on a notice or a local echo.
        if self.kind != RowKind::Message {
            return;
        }
        let Some(event) = actions.event_id else {
            return;
        };
        // The "⋯" keeps its place in the tree whether the bar is open or not, after the
        // quick actions, so keyboard focus stays on it as the bar opens.
        let mut quick = iced::widget::Row::new().spacing(0);
        if self.bar_open {
            // Where there is no room for these, the menu has them.
            if self.quick_fit() {
                quick = quick.extend(self.quick_reactions(event));
            }
            let more = Message::Timeline(TimelineMsg::PickEmoji(event.clone()));
            let plus = focusable_button(text(MORE_REACTIONS).size(look::size::BODY), more)
                .named(tr!("React with another emoji"))
                .padding([1, 5])
                .style(look::ghost);
            quick = quick.push(plus.boxed());
            // What is written under a thread answers all of it.
            if matches!(self.place, Place::Room | Place::RoomWindow) {
                let reply = Message::Timeline(TimelineMsg::Reply {
                    event: event.clone(),
                    sender: self.sender.clone().unwrap_or_else(|| Arc::from("")),
                });
                let label = text(tr!("Reply")).size(look::size::SMALL).boxed();
                quick = quick.push(bar_button(label, reply));
            }
        }
        // Every message of one person with a "⋯" would be a column of them: it shows with the
        // bar, or always where there may be no pointer.
        let resting = self.goes_on && !self.bar_open && self.look.actions_fit;
        let menu = self.menu_open.then(|| self.menu(event, &actions));
        let id = Arc::clone(self.id);
        // Closed, "⋯" opens the bar; open, it opens the menu; with the menu open, it closes
        // both.
        let toggle = Message::Timeline(match (self.bar_open, self.menu_open) {
            (false, _) => TimelineMsg::ToggleActions(id),
            (true, false) => TimelineMsg::ToggleMenu(id),
            (true, true) => TimelineMsg::CloseMenu(id),
        });
        let more = iced::widget::popover(
            focusable_button(text(ACTIONS_LABEL).size(look::size::SMALL), toggle)
                .named(tr!("Message actions"))
                .id(actions_id(self.id))
                .padding([1, 5])
                .style(move |theme, status| {
                    let mut style = look::ghost(theme, status);
                    if resting && status == button::Status::Active {
                        style.text_color = iced::Color::TRANSPARENT;
                    }
                    style
                }),
            menu,
        )
        .position(iced::widget::popover::Position::Bottom)
        .gap(4)
        .on_close(Message::Timeline(TimelineMsg::CloseMenu(Arc::clone(self.id))));
        let bar = container(row![quick, more].align_y(iced::Alignment::Center))
            .height(BAR_HEIGHT)
            .align_y(iced::Alignment::Center);
        self.bar = Some(if self.bar_open {
            bar.style(look::raised).boxed()
        } else {
            bar.boxed()
        });
    }
}

impl<'a> RowLines<'a> {
    fn push(&mut self, line: impl Into<Element<'a, Message>>) {
        self.lines.push(line.into());
    }

    /// The message in another language, if that was asked for.
    fn push_translation(&mut self) {
        let look = self.look;
        self.lines.extend(self.event.and_then(|event| look.translations.view(event, look.scale())));
    }

    /// Whether the reactions used most fit beside the name.
    const fn quick_fit(&self) -> bool {
        self.look.actions_fit && !self.goes_on
    }

    /// A button for each of the reactions used most.
    fn quick_reactions(&self, event: &EventId) -> impl Iterator<Item = Element<'a, Message>> {
        let event = event.clone();
        self.quick.into_iter().map(move |key| {
            let press = Message::Timeline(TimelineMsg::React {
                event: event.clone(),
                key: Arc::from(key),
            });
            bar_button(text(key).size(look::size::BODY).boxed(), press)
        })
    }

    /// The translation, the card of the page the row links to, if it is known, and the button that shows a game
    /// in Steam.
    fn push_preview(&mut self) {
        self.push_translation();
        if let Some(page) = self.leads.page {
            let pictures = (!page.covered).then_some(self.look.pictures);
            let card = link_previews::card(page.href, page.preview, pictures);
            self.push(card);
        }
        if let Some(href) = self.leads.steam.take() {
            let open = Message::Timeline(TimelineMsg::OpenLink(href.into()));
            self.push(
                focusable_button(text(tr(OPEN_IN_STEAM)).size(look::size::SMALL), open)
                    .padding([4, 8])
                    .style(look::secondary)
                    .boxed(),
            );
        }
    }

    /// Add a message's `words`, which say `body`, folded when they are very long.
    fn push_words(&mut self, body: &str, words: Element<'a, Message>) {
        if !may_be_long(body) {
            return self.push(words);
        }
        let label = if self.open_long { tr(SHOW_LESS) } else { tr(SHOW_ALL) };
        let toggle = TimelineMsg::ToggleLong(Arc::clone(self.id));
        let toggle = focusable_button(
            text(label).size(look::size::SMALL),
            Message::Timeline(toggle),
        )
        .style(look::ghost)
        .boxed();
        self.push(long_message(words, toggle, self.open_long, self.look.scale()));
    }

    /// The menu's lines about the row's file: copy it when it is a picture, save it, open it.
    fn file_lines(&mut self) -> Vec<Element<'a, Message>> {
        let Some((key, name)) = self.file.take() else {
            return Vec::new();
        };
        let copy = self.copy.take();
        let copy = copy.map(|copy| menu_line(Icon::Copy, tr(picture_menu::COPY), copy));
        let kept = [
            (Icon::Download, MessageId::SaveFile, false),
            (Icon::ExternalLink, MessageId::OpenFile, true),
        ];
        let kept = kept.map(|(icon, label, open)| {
            let save = FilesMsg::Save {
                key: key.clone(),
                name: Arc::clone(&name),
                open,
            };
            menu_line(icon, (self.look.say)(label), Message::Files(save))
        });
        copy.into_iter().chain(kept).collect()
    }

    /// The menu's lines that answer the message, change it or keep it for later.
    fn use_lines(&self, event: &EventId, actions: &RowActions<'_>) -> [Vec<Element<'a, Message>>; 2] {
        let mut answers = Vec::new();
        if let Some(cap) = actions.edit {
            let edit = TimelineMsg::Edit {
                event: event.clone(),
                body: self.body.clone().unwrap_or_else(|| Arc::from("")),
                cap: *cap,
            };
            answers.push(menu_line(Icon::Pencil, tr!("Edit"), Message::Timeline(edit)));
        }
        let in_room = self.place == Place::Room;
        if in_room || self.place == Place::RoomWindow {
            let thread = Message::Timeline(TimelineMsg::OpenThread(event.clone()));
            answers.push(menu_line(Icon::MessagesSquare, tr(REPLY_IN_THREAD), thread));
        }
        if actions.acts.forward {
            let forward = Message::Forward(ForwardMsg::Open(event.clone()));
            answers.push(menu_line(Icon::Forward, tr(FORWARD), forward));
        }
        let mut keeps = Vec::new();
        if let Some(body) = self.body.as_ref().filter(|body| !body.is_empty()) {
            let words = Message::Timeline(TimelineMsg::CopyText(Arc::clone(body)));
            keeps.push(menu_line(Icon::Copy, tr(COPY_TEXT), words));
        }
        let link = Message::Timeline(TimelineMsg::CopyLink(event.clone()));
        keeps.push(menu_line(Icon::Link, tr(COPY_LINK), link));
        if in_room {
            let unread = Message::UnreadFrom(event.clone());
            keeps.push(menu_line(Icon::Mail, tr(UNREAD_FROM), unread));
        }
        // A window of its own may show another room than the one whose pins are known.
        if !matches!(self.place, Place::RoomWindow | Place::Window)
            && let Some((label, press)) = self.look.pins.offer(event)
        {
            keeps.push(menu_line(Icon::Pin, label, press));
        }
        let (label, press) = self.look.saved.offer(event);
        keeps.push(menu_line(Icon::Bookmark, label, press));
        let remind = RemindMsg::Open {
            room: None,
            event: event.clone(),
        };
        keeps.push(menu_line(Icon::AlarmClock, tr(REMIND_ME), Message::Remind(remind)));
        if in_room {
            let select = Message::Selection(SelectionMsg::Start(event.clone()));
            keeps.push(menu_line(Icon::ListChecks, tr(SELECT), select));
        }
        [answers, keeps]
    }

    /// The menu's lines about what the message holds, and about reading it.
    fn content_lines(&mut self, event: &EventId) -> [Vec<Element<'a, Message>>; 2] {
        let mut holds = Vec::new();
        // A spoiler, or a link in the text, is pressed with the pointer; these reach them from
        // the keyboard.
        if let Some(index) = self.closed_spoiler {
            let row = Arc::clone(self.id);
            let reveal = Message::Timeline(TimelineMsg::RevealSpoiler { row, index });
            holds.push(menu_line(Icon::Eye, tr(SHOW_SPOILER), reveal));
        }
        for href in self.links.iter().take(LINK_BUTTONS) {
            let open = Message::Timeline(TimelineMsg::OpenLink(Arc::clone(href)));
            holds.push(menu_line(Icon::ExternalLink, link_label(href), open));
        }
        holds.extend(self.file_lines());
        let mut reads = Vec::new();
        // Not while a spoiler is closed, as reading it would give it away.
        if self.closed_spoiler.is_none()
            && let Some((label, press)) = self.look.aloud.offer(event)
        {
            reads.push(menu_line(Icon::Volume, label, press));
        }
        // Nor would a translation keep it covered. A file has no words to translate.
        if self.closed_spoiler.is_none()
            && self.body.is_some()
            && let Some((label, press)) = self.look.translations.offer(event)
        {
            reads.push(menu_line(Icon::Languages, label, press));
        }
        let source = Message::Source(SourceMsg::Open(event.clone()));
        reads.push(menu_line(Icon::Code, tr(VIEW_SOURCE), source));
        [holds, reads]
    }

    /// The menu's lines that take the message, or a part of it, out of sight.
    fn ending_lines(&mut self, event: &EventId, actions: &RowActions<'_>) -> Vec<Element<'a, Message>> {
        let mut ends = Vec::new();
        if let Some(hide) = self.hide.take() {
            ends.push(menu_line(Icon::EyeOff, tr(HIDE), hide));
        }
        for (label, picture) in self.hideable.drain(..) {
            ends.push(menu_line(Icon::EyeOff, label, Message::HideEmoji(picture)));
        }
        if actions.acts.report {
            let report = Message::Report(ReportMsg::Open(event.clone()));
            ends.push(menu_line(Icon::Flag, tr(REPORT), report));
        }
        if let Some(cap) = actions.redact {
            let label = if self.look.shift { tr(DELETE_NOW) } else { tr!("Delete") };
            let ask = TimelineMsg::AskDelete {
                event: event.clone(),
                preview: self.body.clone().unwrap_or_else(|| Arc::from("")),
                cap: *cap,
            };
            let face = crate::menu::face(Icon::Trash, label, true);
            ends.push(menu_press(face, Message::Timeline(ask)));
        }
        ends
    }

    /// The actions past the bar's, as a menu card under its "⋯".
    fn menu(&mut self, event: &EventId, actions: &RowActions<'_>) -> Element<'a, Message> {
        let [answers, keeps] = self.use_lines(event, actions);
        let [holds, reads] = self.content_lines(event);
        let ends = self.ending_lines(event, actions);
        let quick = if self.quick_fit() {
            Vec::new()
        } else {
            let row = iced::widget::Row::new().extend(self.quick_reactions(event));
            vec![row.boxed()]
        };
        container(crate::menu::grouped([quick, answers, keeps, holds, reads, ends]))
            .width(220)
            .padding(4)
            .style(look::raised)
            .boxed()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use iced_test::simulator;
    use photon_api::RoomId;
    use photon_api::pins::PinnedRow;
    use photon_api::pins::PinnedVm;
    use photon_api::timeline::TimelineRow;
    use photon_api::translations::Translation;
    use photon_api::translations::TranslationState;
    use photon_api::translations::TranslationsVm;

    use super::*;

    pub fn row_with(quote: &str, edited: bool) -> TimelineRow {
        TimelineRow {
            id: Arc::from("a"),
            event_id: None,
            sender: Arc::from("Alice"),
            sender_id: photon_api::UserId::new("@alice:example.org"),
            avatar: None,
            time: Arc::from("09:30"),
            body: Arc::from("hello"),
            status: None,
            cancel: None,
            day: None,
            thread: None,
            quote: Some(Arc::from(quote)),
            quoted: Some(EventId::new("$asked")),
            reactions: Arc::from([]),
            edited,
            edit: None,
            redact: None,
            acts: photon_api::timeline::MessageActs::default(),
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

    /// The words of the tests: each one's name, which is enough to find it.
    fn say(_: MessageId) -> &'static str {
        "?"
    }

    fn shows(area: &TimelineArea, text: &str) -> bool {
        let pictures = Pictures::default();
        simulator(area.view(&pictures, say)).find(text).is_ok()
    }

    #[test]
    fn a_message_in_doubt_says_why_beside_its_name() {
        let doubted = TimelineRow {
            trust: Some(TrustIssue::UnsignedDevice),
            ..row_with("", false)
        };
        assert!(shows(&area_with(vec![doubted]), "⚠ Unverified device"));
        let plain = area_with(vec![row_with("", false)]);
        assert!(!shows(&plain, "⚠ Unverified device"));
    }

    #[test]
    fn a_reply_shows_its_quote_and_an_edit_says_so() {
        let mut area = TimelineArea::default();
        area.show_timeline(&TimelineVm {
            room: Some(RoomId::new("!room:example.org")),
            rows: Arc::from([row_with("Bob: lunch?", true)]),
            ..TimelineVm::default()
        });
        assert!(shows(&area, "Bob: lunch?"), "the quote is not shown");
        assert!(shows(&area, "(edited)"), "the edit mark is not shown");
        assert!(shows(&area, "hello"), "the body is not shown");
    }

    fn opened(at_start: bool, loading_older: bool) -> TimelineArea {
        let mut area = TimelineArea::default();
        area.show_timeline(&TimelineVm {
            room: Some(RoomId::new("!room:example.org")),
            at_start,
            loading_older,
            ..TimelineVm::default()
        });
        area
    }

    #[test]
    fn older_history_is_asked_for_only_while_there_is_more_and_none_is_loading() {
        let ask = TimelineMsg::LoadOlder;
        assert_eq!(
            opened(false, false).update(ask.clone()),
            Some(TimelineRequest::LoadOlder)
        );
        assert_eq!(opened(true, false).update(ask.clone()), None, "past the start");
        assert_eq!(opened(false, true).update(ask.clone()), None, "asked twice");
        assert_eq!(TimelineArea::default().update(ask), None, "no room open");
    }

    type Ui<'a> = iced_test::Simulator<'a, Message>;

    /// `area` in a window `height` pixels tall, drawn once.
    fn drawn<'a>(area: &'a TimelineArea, pictures: &'a Pictures, height: f32) -> Ui<'a> {
        let mut ui = iced_test::Simulator::with_size(
            iced::Settings::default(),
            Size::new(600.0, height),
            area.view(pictures, say),
        );
        ui.draw(&Theme::Light);
        ui
    }

    /// How often `ui` has asked for older history since it was last looked at.
    fn asked(ui: &mut Ui<'_>) -> usize {
        ui.drain()
            .filter(|message| matches!(message, Message::Timeline(TimelineMsg::LoadOlder)))
            .count()
    }

    /// How often `area` asks for older history by itself in a window `height` pixels tall.
    fn asks(area: &TimelineArea, height: f32) -> usize {
        let pictures = Pictures::default();
        let mut ui = drawn(area, &pictures, height);
        ui.draw(&Theme::Light);
        asked(&mut ui)
    }

    /// An open room with older history and messages `rows`, each saying its number.
    fn numbered(rows: std::ops::Range<usize>) -> TimelineArea {
        let mut area = opened(false, false);
        let mut vm = area.timeline.clone();
        vm.rows = rows
            .map(|at| TimelineRow {
                id: Arc::from(format!("r{at}")),
                event_id: Some(EventId::new(format!("$e{at}"))),
                quote: None,
                body: format!("message {at}").into(),
                ..row_with("", false)
            })
            .collect();
        area.show_timeline(&vm);
        area
    }

    fn wheel_up(ui: &mut Ui<'_>, pixels: f32) {
        ui.point_at(iced::Point::new(300.0, 150.0));
        ui.scroll(iced::mouse::ScrollDelta::Pixels { x: 0.0, y: pixels });
        ui.draw(&Theme::Light);
    }

    #[test]
    fn a_room_too_short_to_scroll_asks_for_older_history_by_itself() {
        assert_eq!(asks(&numbered(0..1), 900.0), 1);
        assert_eq!(asks(&opened(false, true), 900.0), 0, "asked while loading");
        assert_eq!(asks(&opened(true, false), 900.0), 0, "asked past the start");
    }

    #[test]
    fn a_scroll_near_the_top_asks_for_older_history_once() {
        let area = numbered(0..100);
        let pictures = Pictures::default();
        let mut ui = drawn(&area, &pictures, 300.0);
        assert_eq!(asked(&mut ui), 0, "asked at the newest message");
        wheel_up(&mut ui, 100.0);
        assert_eq!(asked(&mut ui), 0, "asked far from the top");
        wheel_up(&mut ui, 100_000.0);
        wheel_up(&mut ui, 10.0);
        assert_eq!(asked(&mut ui), 1);
    }

    #[test]
    fn a_page_that_leaves_the_view_near_the_top_brings_the_next() {
        let pictures = Pictures::default();
        let first = numbered(1..2);
        let mut second = numbered(1..2);
        // The next timeline shown, as after a page with nothing to show.
        second.shown = first.shown.wrapping_add(1);
        let mut ui = drawn(&first, &pictures, 900.0);
        ui.draw(&Theme::Light);
        assert_eq!(asked(&mut ui), 1);
        let mut ui = ui.rebuild(second.view(&pictures, say));
        ui.draw(&Theme::Light);
        assert_eq!(asked(&mut ui), 1, "stopped with the view not filled");
    }

    #[test]
    fn older_messages_leave_the_ones_in_view_where_they_were() {
        let pictures = Pictures::default();
        let before = numbered(50..100);
        let after = numbered(0..100);
        let mut ui = drawn(&before, &pictures, 300.0);
        wheel_up(&mut ui, 100_000.0);
        let place = |ui: &mut Ui<'_>| ui.find("message 51").ok()?.visible_bounds();
        let was = place(&mut ui);
        assert!(was.is_some(), "the message is not drawn");
        let mut ui = ui.rebuild(after.view(&pictures, say));
        ui.draw(&Theme::Light);
        assert_eq!(place(&mut ui), was, "the view jumped");
        assert_eq!(asked(&mut ui), 1, "only the scroll before the page asked");
    }

    #[test]
    fn the_loading_line_shows_until_the_start_of_the_room() {
        assert!(shows(&opened(false, false), tr(LOADING_OLDER)));
        assert!(shows(&opened(false, true), tr(LOADING_OLDER)));
        assert!(!shows(&opened(true, false), tr(LOADING_OLDER)), "loading past the start");
        assert!(!shows(&opened(false, false), tr(RETRY_OLDER)), "a button with no failure");
    }

    #[test]
    fn a_failed_load_says_so_and_offers_it_again() {
        let mut area = opened(false, false);
        let mut vm = area.timeline.clone();
        vm.older_failed = true;
        area.show_timeline(&vm);
        assert!(shows(&area, tr(OLDER_FAILED)));
        assert!(shows(&area, tr(RETRY_OLDER)), "no way to try again");
        assert!(!shows(&area, tr(LOADING_OLDER)), "loading after it failed");
        assert_eq!(asks(&area, 300.0), 0, "asked again with nobody asking");
        assert_eq!(
            area.update(TimelineMsg::LoadOlder),
            Some(TimelineRequest::LoadOlder),
            "Try again did nothing"
        );
    }

    #[test]
    fn the_new_messages_line_goes_above_its_message() {
        let mut first = row_with("", false);
        first.quote = None;
        first.event_id = Some(EventId::new("$e1"));
        let mut second = first.clone();
        second.id = Arc::from("b");
        second.event_id = Some(EventId::new("$e2"));
        let mut area = opened(true, false);
        let mut vm = area.timeline.clone();
        vm.rows = Arc::from([first, second]);
        vm.new_messages_line = Some(EventId::new("$e2"));
        area.show_timeline(&vm);
        let starts: Vec<bool> = vm.rows.iter().map(|row| starts_new(&vm, row)).collect();
        assert_eq!(starts, [false, true]);
        assert!(shows(&area, tr(NEW_MESSAGES)));
        vm.new_messages_line = None;
        area.show_timeline(&vm);
        assert!(!shows(&area, tr(NEW_MESSAGES)), "a line with nothing new");
    }

    #[test]
    fn the_scroll_bar_covers_nothing_of_the_new_messages_line() {
        let area = with_line(3, 2, 1);
        let pictures = Pictures::default();
        let mut ui = simulator(area.view(&pictures, say));
        let right = ui
            .find(tr(NEW_MESSAGES))
            .map(|line| line.bounds().x + line.bounds().width);
        assert!(
            right.as_ref().is_ok_and(|right| *right <= 1024.0 - 10.0),
            "the bar is over it: {right:?}"
        );
    }

    #[test]
    fn a_fold_has_the_new_messages_line_only_when_it_starts_there() {
        let area = folded_area(false);
        assert!(!shows(&area, tr(NEW_MESSAGES)), "a line above a fold with nothing new");
        let mut area = folded_area(false);
        let mut vm = area.timeline.clone();
        vm.new_messages_line = Some(EventId::new("$s0"));
        area.show_timeline(&vm);
        assert!(shows(&area, tr(NEW_MESSAGES)), "no line above the fold it starts");
    }

    /// An open room of `count` messages whose "New messages" line sits above message `line`,
    /// with `new` messages from the line on.
    fn with_line(count: usize, line: usize, new: usize) -> TimelineArea {
        let rows: Vec<TimelineRow> = (0..count)
            .map(|at| TimelineRow {
                id: Arc::from(format!("r{at}")),
                event_id: Some(EventId::new(format!("$e{at}"))),
                quote: None,
                ..row_with("", false)
            })
            .collect();
        let mut area = TimelineArea::default();
        area.show_timeline(&TimelineVm {
            room: Some(RoomId::new("!room:example.org")),
            at_start: true,
            rows: rows.into(),
            new_messages_line: Some(EventId::new(format!("$e{line}"))),
            new_messages: new,
            ..TimelineVm::default()
        });
        area
    }

    /// Where [`marked_spot`] finds the line in `area` drawn `height` pixels tall.
    // expect: the finder answers every time it is run, by design.
    #[allow(clippy::expect_used)]
    fn spot_in(area: &TimelineArea, height: f32) -> Option<LineSpot> {
        let pictures = Pictures::default();
        let mut ui = iced_test::Simulator::with_size(
            iced::Settings::default(),
            Size::new(600.0, height),
            area.view(&pictures, say),
        );
        ui.draw(&Theme::Light);
        let found = Arc::new(std::sync::Mutex::new(None));
        let keep = Arc::clone(&found);
        let mut finder = operation::map(Box::new(marked_spot(area.scroll_id())), move |spot| {
            if let Ok(mut found) = keep.lock() {
                *found = Some(spot);
            }
        });
        ui.operate(&mut finder);
        let _ = finder.finish();
        let spot = found.lock().expect("the finder's answer").take();
        spot.expect("the finder answers")
    }

    // expect: the line is drawn in this room by design, and the test says so if not.
    #[test]
    #[allow(clippy::expect_used)]
    fn the_line_is_found_above_the_view_when_many_new_messages_push_it_up() {
        let spot = spot_in(&with_line(40, 2, 38), 300.0).expect("the line is drawn");
        assert!(spot.above, "the line is in view");
        assert!(spot.jump > 0.0, "the jump stays at the bottom");
    }

    // expect: the line is drawn in this room by design, and the test says so if not.
    #[test]
    #[allow(clippy::expect_used)]
    fn the_line_is_in_view_when_it_sits_near_the_bottom() {
        let spot = spot_in(&with_line(40, 39, 1), 300.0).expect("the line is drawn");
        assert!(!spot.above, "the line is in view, yet above");
        assert!(spot.jump.abs() < f32::EPSILON, "the jump moves a view at the bottom");
    }

    #[test]
    fn no_line_is_found_when_nothing_is_new() {
        let mut area = with_line(5, 2, 3);
        let mut vm = area.timeline.clone();
        vm.new_messages_line = None;
        area.show_timeline(&vm);
        assert_eq!(spot_in(&area, 300.0), None);
    }

    #[test]
    fn the_pill_shows_only_while_the_line_is_out_of_view_above() {
        let mut area = with_line(5, 3, 2);
        assert!(!shows(&area, "↑  2 new messages"), "a pill before the line is placed");
        area.update(TimelineMsg::LinePlaced(true));
        assert_eq!(area.pill().as_deref(), Some("↑  2 new messages"));
        assert!(shows(&area, "↑  2 new messages"), "no pill with the line above");
        area.update(TimelineMsg::LinePlaced(false));
        assert!(!shows(&area, "↑  2 new messages"), "a pill with the line in view");
    }

    #[test]
    fn a_room_without_a_line_has_no_pill_and_nothing_to_place() {
        let mut area = area_with(vec![row_with("", false)]);
        area.update(TimelineMsg::LinePlaced(true));
        assert_eq!(area.pill(), None);
        assert_eq!(area.update(TimelineMsg::Scrolled { away: false }), None);
        assert_eq!(area.update(TimelineMsg::JumpToNew), None);
    }

    #[test]
    fn a_scroll_with_a_line_asks_where_it_is() {
        let mut area = with_line(5, 3, 2);
        assert_eq!(
            area.update(TimelineMsg::Scrolled { away: false }),
            Some(TimelineRequest::PlaceLine)
        );
    }

    /// What `area`, drawn 300 pixels tall, asks for when the wheel turns up by `pixels`.
    fn wheeled(area: &TimelineArea, pixels: f32) -> Vec<Message> {
        let pictures = Pictures::default();
        let mut ui = drawn(area, &pictures, 300.0);
        ui.draw(&Theme::Light);
        ui.drain().for_each(drop);
        wheel_up(&mut ui, pixels);
        ui.draw(&Theme::Light);
        ui.drain()
            .filter(|message| matches!(message, Message::Timeline(TimelineMsg::Scrolled { .. })))
            .collect()
    }

    #[test]
    fn only_a_scroll_well_away_from_the_newest_message_says_so() {
        let area = numbered(0..60);
        let away = Message::Timeline(TimelineMsg::Scrolled { away: true });
        assert_eq!(wheeled(&area, 50.0), []);
        assert_eq!(wheeled(&area, 600.0), [away]);
    }

    #[test]
    fn a_room_is_left_at_the_first_message_in_view_or_at_its_newest() {
        let mut area = numbered(0..60);
        wheeled(&area, 600.0);
        assert_eq!(area.left_at(), None, "at the newest messages");

        area.update(TimelineMsg::Scrolled { away: true });
        let left = area.left_at();
        let among = |event: &EventId| (20..50).any(|at| event.as_str() == format!("$e{at}"));
        assert!(left.as_ref().is_some_and(among), "left at {left:?}");

        area.show_timeline(&TimelineVm {
            room: Some(RoomId::new("!elsewhere:example.org")),
            ..TimelineVm::default()
        });
        assert_eq!(area.left_at(), None);
    }

    #[test]
    fn a_room_left_among_replies_in_threads_is_left_at_the_nearest_other_message() {
        let mut area = numbered(0..60);
        wheeled(&area, 600.0);
        area.update(TimelineMsg::Scrolled { away: true });
        let at = |area: &TimelineArea| {
            let left = area.left_at()?;
            left.as_str().strip_prefix("$e")?.parse::<usize>().ok()
        };
        let first = at(&area).unwrap_or_default();
        assert!((20..50).contains(&first), "left at {first}");
        let mut in_thread = |rows: std::ops::Range<usize>| {
            let mut all = area.timeline.rows.to_vec();
            for (index, row) in all.iter_mut().enumerate() {
                let root = if rows.contains(&index) { 0 } else { index };
                row.thread = Some(ThreadLink {
                    root: EventId::new(format!("$e{root}")),
                    label: Arc::from("In a thread"),
                });
            }
            area.timeline.rows = all.into();
            at(&area)
        };

        assert_eq!(in_thread(0..0), Some(first), "one that starts a thread will do");
        assert_eq!(in_thread(first - 5..first + 2), Some(first + 2));
        assert_eq!(in_thread(first - 1..first + 9), Some(first - 2));
        assert_eq!(in_thread(1..60), Some(0));
    }

    #[test]
    fn scrolled_away_from_the_newest_message_there_is_a_way_back() {
        let mut area = numbered(0..60);
        assert!(!shows(&area, tr(jump::SHOW_LATEST)));
        area.update(TimelineMsg::Scrolled { away: true });
        assert_eq!(
            click(&area, tr(jump::SHOW_LATEST)),
            [Message::Jump(JumpMsg::ShowLatest)]
        );
        let other = TimelineVm {
            room: Some(RoomId::new("!other:example.org")),
            ..area.timeline.clone()
        };
        area.show_timeline(&other);
        assert!(!shows(&area, tr(jump::SHOW_LATEST)), "another room starts at its newest");
    }

    /// How tall everything in `ui`'s timeline is, and how far it is scrolled up from the newest
    /// message.
    fn scrolled(ui: &mut Ui<'_>) -> (f32, f32) {
        struct Scrolled(f32, f32);
        impl Operation for Scrolled {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }

            fn scrollable(
                &mut self,
                _id: Option<&iced::widget::Id>,
                bounds: Rectangle,
                content: Size,
                translation: Vector,
                _state: &mut dyn operation::Scrollable,
            ) {
                self.0 = content.height;
                self.1 = content.height - bounds.height - translation.y;
            }
        }
        let mut found = Scrolled(f32::NAN, f32::NAN);
        ui.operate(&mut found);
        (found.0, found.1)
    }

    fn from_newest(ui: &mut Ui<'_>) -> f32 {
        scrolled(ui).1
    }

    /// How far up `area` is once it has been scrolled up by 600 pixels and `then` shows in its
    /// place, as after a message or a sync.
    fn scrolled_then(area: &TimelineArea, then: &TimelineArea) -> f32 {
        let pictures = Pictures::default();
        let mut ui = drawn(area, &pictures, 300.0);
        wheel_up(&mut ui, 600.0);
        let up = from_newest(&mut ui);
        assert!((up - 600.0).abs() < 1.0, "the wheel moved the view by {up}");
        let mut ui = ui.rebuild(then.view(&pictures, say));
        ui.draw(&Theme::Light);
        from_newest(&mut ui)
    }

    #[test]
    fn the_view_stays_where_it_was_scrolled_to_when_the_way_back_shows() {
        let mut away = numbered(0..60);
        away.update(TimelineMsg::Scrolled { away: true });
        assert!(shows(&away, tr(jump::SHOW_LATEST)));
        let up = scrolled_then(&numbered(0..60), &away);
        assert!((up - 600.0).abs() < 1.0, "the view went to {up}");
        let up = scrolled_then(&away, &numbered(0..60));
        assert!((up - 600.0).abs() < 1.0, "the view went to {up} as the pill left");
    }

    #[test]
    fn the_view_stays_where_it_was_scrolled_to_when_the_new_messages_pill_shows() {
        let mut above = with_line(60, 3, 57);
        above.update(TimelineMsg::LinePlaced(true));
        assert!(above.pill().is_some());
        let up = scrolled_then(&with_line(60, 3, 57), &above);
        assert!((up - 600.0).abs() < 1.0, "the view went to {up}");
    }

    #[test]
    fn the_view_stays_where_it_was_scrolled_to_when_the_pinned_banner_shows() {
        let mut pinned = numbered(0..60);
        pinned.pins.show(Some(&PinnedVm {
            room: RoomId::new("!room:example.org"),
            messages: Arc::from([PinnedRow {
                event: EventId::new("$e1"),
                sender: None,
                text: Arc::from("pinned words"),
                trust: None,
            }]),
            may_pin: false,
        }));
        assert!(shows(&pinned, "pinned words"));
        let up = scrolled_then(&numbered(0..60), &pinned);
        assert!((up - 600.0).abs() < 1.0, "the view went to {up}");
        let up = scrolled_then(&pinned, &numbered(0..60));
        assert!((up - 600.0).abs() < 1.0, "the view went to {up} as the banner left");
    }

    #[test]
    fn another_room_opens_at_its_newest_message() {
        let area = numbered(0..60);
        let mut other = numbered(0..60);
        other.show_timeline(&TimelineVm {
            room: Some(RoomId::new("!other:example.org")),
            ..area.timeline.clone()
        });
        let up = scrolled_then(&area, &other);
        assert!(up.abs() < 1.0, "the new room opened {up} pixels up");
    }

    #[test]
    fn pressing_the_pill_jumps_to_the_line_and_hides_the_pill() {
        let mut area = with_line(5, 3, 2);
        area.update(TimelineMsg::LinePlaced(true));
        assert_eq!(
            click(&area, "↑  2 new messages"),
            [Message::Timeline(TimelineMsg::JumpToNew)]
        );
        assert_eq!(
            area.update(TimelineMsg::JumpToNew),
            Some(TimelineRequest::JumpToLine)
        );
        assert_eq!(area.pill(), None, "the pill stays after the jump");
    }

    #[test]
    fn an_open_thread_has_no_pill() {
        let mut area = with_line(5, 3, 2);
        area.update(TimelineMsg::LinePlaced(true));
        area.show_thread(&ThreadVm {
            room: Some(RoomId::new("!room:example.org")),
            root: Some(EventId::new("$e0")),
            ..ThreadVm::default()
        });
        assert_eq!(area.pill(), None);
    }

    #[test]
    fn a_sender_without_a_loaded_picture_shows_their_initial() {
        let area = area_with(vec![row_with("", false)]);
        assert!(shows(&area, "A"), "no initial for Alice");
    }

    #[test]
    fn each_senders_picture_is_wanted_once_at_avatar_size() {
        let pictured = |id: &str| TimelineRow {
            id: Arc::from(id),
            avatar: Some(Arc::from("mxc://example.org/alice")),
            ..row_with("", false)
        };
        let area = area_with(vec![pictured("a"), pictured("b")]);
        assert_eq!(
            area.wanted_pictures(),
            [(
                MediaKey::new(Arc::from("mxc://example.org/alice")),
                PictureSize::Avatar
            )]
        );
    }

    #[test]
    fn who_is_typing_is_worded_as_in_every_gui() {
        let mut area = area_with(vec![row_with("", false)]);
        let mut vm = area.timeline.clone();
        vm.typing = Arc::from([Arc::from("Bob"), Arc::from("Carol")]);
        area.show_timeline(&vm);
        assert!(shows(&area, "Bob and Carol are typing…"));
    }

    #[test]
    fn messages_stay_where_they_are_as_people_start_and_stop_typing() {
        let mut area = numbered(0..60);
        let newest = |area: &TimelineArea| {
            let pictures = Pictures::default();
            let mut ui = drawn(area, &pictures, 300.0);
            ui.find("message 59").ok()?.visible_bounds()
        };
        let before = newest(&area);
        assert!(before.is_some(), "the newest message is not drawn");
        let mut vm = area.timeline.clone();
        let long: Arc<str> = "a very long name ".repeat(40).into();
        for names in [vec![Arc::from("Bob")], vec![Arc::from("Bob"), long]] {
            vm.typing = names.into();
            area.show_timeline(&vm);
            assert_eq!(newest(&area), before);
        }
    }

    #[test]
    fn a_picture_that_loads_is_measured_again_and_an_unchanged_row_is_not() {
        let mut pictured = row_with("", false);
        pictured.attachment = Some(Attachment::Image {
            name: Arc::from("cat.png"),
            key: Arc::from("mxc://example.org/cat"),
            width: None,
            height: None,
            moves: false,
        });
        let area = area_with(vec![pictured, row_with("", false)]);
        let sized = |pictures: &Pictures| -> Vec<Row> {
            let look = Look {
                compact: false,
                actions_fit: true,
                message_size: None,
                names: Names::Coloured,
                own: None,
                shift: false,
                clock: Clock::Shared,
                pictures,
                pins: &area.pins,
                aloud: &area.aloud,
                translations: &area.translations,
                voice: &area.voice,
                videos: &area.videos,
                saved: &area.saved,
                say,
            };
            let placed = area.lines.placed.iter().zip(area.timeline.rows.iter());
            placed
                .map(|(&(_, placed), row)| area.with_look(placed, row, Place::Room, look))
                .collect()
        };
        let mut loaded = Pictures::default();
        loaded.hold_ready("mxc://example.org/cat", PictureSize::Thumbnail);
        let (before, after) = (sized(&Pictures::default()), sized(&loaded));
        assert_ne!(before.first(), after.first(), "the loaded picture keeps its old height");
        assert_eq!(before.get(1), after.get(1));
    }

    #[test]
    fn a_sticker_is_its_picture_alone() {
        let mut sticker = row_with("", false);
        sticker.quote = None;
        sticker.body = Arc::from("Sticker: wave");
        sticker.attachment = Some(Attachment::Sticker {
            name: Arc::from("wave"),
            key: Arc::from("mxc://example.org/wave"),
            moves: false,
        });
        let area = area_with(vec![sticker]);
        assert_eq!(area.wanted_pictures(), [], "it is asked for once it is near the view");
        let wave = MediaKey::new(Arc::from("mxc://example.org/wave"));
        let near = area.timeline.rows.first().map(|row| area.emoji_of(row));
        assert_eq!(near.as_deref(), Some(&[(wave, PictureSize::Sticker)][..]));
        assert!(shows(&area, "wave"), "its name shows until it has come");
        assert!(!shows(&area, "Sticker: wave"), "its words show as a message");
    }

    /// How tall everything in `ui`'s timeline is.
    fn content_height(ui: &mut Ui<'_>) -> f32 {
        scrolled(ui).0
    }

    #[test]
    fn a_picture_that_loads_out_of_view_changes_the_height_of_the_timeline() {
        let mut area = numbered(0..100);
        let mut vm = area.timeline.clone();
        let mut rows = vm.rows.to_vec();
        if let Some(first) = rows.first_mut() {
            first.attachment = Some(Attachment::Image {
                name: Arc::from("cat.png"),
                key: Arc::from("mxc://example.org/cat"),
                width: None,
                height: None,
                moves: false,
            });
        }
        vm.rows = rows.into();
        area.show_timeline(&vm);
        let loading = Pictures::default();
        let mut loaded = Pictures::default();
        loaded.hold_ready("mxc://example.org/cat", PictureSize::Thumbnail);

        let mut ui = drawn(&area, &loading, 300.0);
        let was = content_height(&mut ui);
        let mut ui = ui.rebuild(area.view(&loaded, say));
        let is = content_height(&mut ui);
        assert!((is - was).abs() > 1.0, "the picture's row keeps its old height");
        let fresh = content_height(&mut drawn(&area, &loaded, 300.0));
        assert!((is - fresh).abs() < 0.01, "{is} tall, yet {fresh} when first drawn");
    }

    fn cat(at: usize, size: Option<(u32, u32)>) -> Attachment {
        Attachment::Image {
            name: Arc::from("cat.png"),
            key: Arc::from(format!("mxc://example.org/cat{at}")),
            width: size.map(|size| size.0),
            height: size.map(|size| size.1),
            moves: false,
        }
    }

    fn thumbnail(at: usize) -> Wanted {
        let key = MediaKey::new(Arc::from(format!("mxc://example.org/cat{at}")));
        (key, PictureSize::Thumbnail)
    }

    /// [`numbered`], with a picture in every tenth message.
    fn with_cats(rows: std::ops::Range<usize>) -> TimelineArea {
        let mut area = numbered(rows);
        let mut vm = area.timeline.clone();
        let mut rows = vm.rows.to_vec();
        for (at, row) in rows.iter_mut().enumerate().skip(5).step_by(10) {
            row.attachment = Some(cat(at, None));
        }
        vm.rows = rows.into();
        area.show_timeline(&vm);
        area
    }

    /// Draw `area`, `up` pixels from its newest message, and tell it what the rows then ask for.
    fn seen(area: &mut TimelineArea, up: f32) {
        let pictures = Pictures::default();
        let asked: Vec<_> = {
            let mut ui = drawn(area, &pictures, 300.0);
            wheel_up(&mut ui, up);
            ui.drain().collect()
        };
        for message in asked {
            if let Message::Timeline(message @ TimelineMsg::PicturesNear(_)) = message {
                assert_eq!(area.update(message), Some(TimelineRequest::Emoji(Arc::from([]))));
            }
        }
    }

    #[test]
    fn a_picture_is_wanted_once_its_message_comes_near_the_view() {
        let mut area = with_cats(0..100);
        assert_eq!(area.wanted_pictures(), [], "nothing was drawn yet");
        seen(&mut area, 0.0);
        let wanted = area.wanted_pictures();
        assert!(wanted.contains(&thumbnail(95)), "{wanted:?}");
        assert!(!wanted.contains(&thumbnail(5)), "{wanted:?}");
        seen(&mut area, 100_000.0);
        let wanted = area.wanted_pictures();
        assert!(wanted.contains(&thumbnail(5)), "{wanted:?}");
        assert!(wanted.contains(&thumbnail(95)), "one seen lately is let go");
    }

    #[test]
    fn the_pictures_of_a_room_are_asked_for_again_when_it_is_opened_again() {
        let area = with_cats(0..20);
        let mut again = with_cats(0..20);
        let vm = again.timeline.clone();
        // Another room comes and goes between two frames.
        again.show_timeline(&TimelineVm {
            room: Some(RoomId::new("!other:example.org")),
            ..vm.clone()
        });
        again.show_timeline(&vm);
        let pictures = Pictures::default();
        let near = |ui: &mut Ui<'_>| {
            let is_near = |message: &Message| {
                matches!(message, Message::Timeline(TimelineMsg::PicturesNear(_)))
            };
            ui.drain().filter(is_near).count()
        };
        let mut ui = drawn(&area, &pictures, 300.0);
        assert!(near(&mut ui) > 0);
        let mut ui = ui.rebuild(area.view(&pictures, say));
        ui.draw(&Theme::Light);
        assert_eq!(near(&mut ui), 0, "it asks once");
        let mut ui = ui.rebuild(again.view(&pictures, say));
        ui.draw(&Theme::Light);
        assert!(near(&mut ui) > 0, "its pictures never come");
    }

    #[test]
    fn the_pictures_seen_longest_ago_are_let_go_when_they_take_too_much_memory() {
        let mut area = with_cats(0..30);
        for at in [15, 5, 25] {
            area.update(TimelineMsg::PicturesNear(Arc::from([thumbnail(at)])));
        }
        let mut pictures = Pictures::default();
        for at in [5, 15, 25] {
            pictures.hold_sized(&format!("mxc://example.org/cat{at}"), 2400, 2400);
        }
        area.fit_pictures(&pictures);
        assert_eq!(area.wanted_pictures(), [thumbnail(5), thumbnail(25)]);
    }

    #[test]
    fn a_message_keeps_its_height_as_its_picture_comes_and_is_let_go() {
        let tall = |area: &TimelineArea, pictures: &Pictures| {
            content_height(&mut drawn(area, pictures, 300.0))
        };
        let with = |size| {
            let mut row = row_with("", false);
            row.attachment = Some(cat(0, size));
            area_with(vec![row])
        };
        let mut pictures = Pictures::default();
        let loading = tall(&with(Some((4000, 3000))), &pictures);
        pictures.hold_sized("mxc://example.org/cat0", 960, 720);
        let loaded = tall(&with(None), &pictures);
        assert!((loading - loaded).abs() < 0.1, "{loading} became {loaded}");
        pictures.drop_all();
        assert!(pictures.get(&thumbnail(0).0, PictureSize::Thumbnail).is_none());
        let gone = tall(&with(None), &pictures);
        assert!((gone - loaded).abs() < 0.1, "{loaded} became {gone}");
        // Sizes that the sender said and the picture does not have.
        let lied = tall(&with(Some((10, 4000))), &pictures);
        assert!((lied - loaded).abs() < 0.1, "{loaded} became {lied}");
    }

    /// Every row's version is what [`TimelineArea::with_look`] makes of it, though only those it
    /// can change are put to it.
    #[test]
    fn a_row_that_is_passed_over_would_have_stayed_as_it_is() {
        let link: Arc<str> = Arc::from("https://example.org/page");
        let mut area = with_cats(0..40);
        let mut vm = area.timeline.clone();
        let mut rows = vm.rows.to_vec();
        if let Some(row) = rows.get_mut(3) {
            row.body = Arc::clone(&link);
            row.links = Arc::from([LinkSpan {
                start: 0,
                end: link.len(),
                href: Arc::clone(&link),
                name: None,
            }]);
        }
        if let Some(row) = rows.get_mut(4) {
            row.attachment = Some(Attachment::Sticker {
                name: Arc::from("wave"),
                key: Arc::from("mxc://example.org/wave"),
                moves: false,
            });
        }
        vm.rows = rows.into();
        area.show_timeline(&vm);
        let page = LinkPreview {
            title: Arc::from("A page"),
            opens: Arc::from("example.org"),
            site: None,
            description: None,
            picture: Some(Arc::from("mxc://example.org/page")),
        };
        area.previews = LinkPreviewsVm {
            room: vm.room.clone(),
            cards: Arc::new([(link, page)].into()),
        };
        let mut pictures = Pictures::default();
        pictures.hold_ready("mxc://example.org/cat15", PictureSize::Thumbnail);
        pictures.hold_ready("mxc://example.org/wave", PictureSize::Sticker);

        let changed = |area: &TimelineArea, what: &str| -> Vec<usize> {
            let (rows, lines) = (&area.timeline.rows, &area.lines);
            let look = area.look(&pictures, say);
            let sized = area.sized(rows, lines, Place::Room, look);
            let placed = lines.placed.iter().zip(rows.iter());
            let all: Vec<Row> = placed
                .map(|(&(_, placed), row)| area.with_look(placed, row, Place::Room, look))
                .collect();
            assert_eq!(sized, all, "{what}");
            let differ = |(at, (row, (_, placed))): (usize, (&Row, &(Line, Row)))| {
                (row != placed).then_some(at)
            };
            let pairs = sized.iter().zip(&lines.placed).enumerate();
            pairs.filter_map(differ).collect()
        };
        assert_eq!(changed(&area, "as it opens"), [3, 4, 15]);
        area.update(TimelineMsg::Hover(Arc::from("r7")));
        assert_eq!(changed(&area, "a bar"), [3, 4, 7, 15]);
        area.update(TimelineMsg::ToggleLong(Arc::from("r8")));
        assert_eq!(changed(&area, "a long message"), [3, 4, 7, 8, 15]);
        area.translations.show(TranslationsVm {
            messages: [(
                EventId::new("$e9"),
                Translation {
                    from: None,
                    into: Arc::from("de"),
                    state: TranslationState::Working,
                },
            )]
            .into(),
            ..TranslationsVm::default()
        });
        assert_eq!(changed(&area, "a translation"), [3, 4, 7, 8, 9, 15]);
        area.show_message_size(150);
        assert_eq!(changed(&area, "large words").len(), 40);
    }

    #[test]
    fn the_lines_follow_what_changes_around_the_same_rows() {
        let new_line = |area: &TimelineArea| {
            let mut lines = area.lines.placed.iter();
            lines.position(|(line, _)| *line == Line::New)
        };
        let mut area = numbered(0..5);
        let mut vm = area.timeline.clone();
        vm.new_messages_line = Some(EventId::new("$e3"));
        area.show_timeline(&vm);
        assert_eq!(new_line(&area), Some(3));
        assert_eq!(area.lines.new_line, Some(3));
        vm.new_messages_line = None;
        area.show_timeline(&vm);
        assert_eq!(new_line(&area), None);

        let mut area = folded_area(false);
        let mut vm = area.timeline.clone();
        let folded = area.lines.placed.len();
        vm.folds = Arc::from([]);
        area.show_timeline(&vm);
        assert!(area.lines.placed.len() > folded, "the fold is still there");
    }

    #[test]
    fn the_words_of_messages_take_the_size_chosen_for_them() {
        let pictures = Pictures::default();
        let mut area = numbered(0..2);
        let tall = |area: &TimelineArea| {
            let drawn = container(area.view(&pictures, say)).width(600).height(400);
            let mut ui = iced_test::simulator(drawn);
            let words = ui.find("message 1").ok();
            words
                .and_then(|words| words.visible_bounds())
                .map_or(0.0, |it| it.height)
        };
        let usual = tall(&area);
        assert!(usual > 0.0, "the message does not show");
        area.show_message_size(150);
        assert!(tall(&area) > usual * 1.4, "the words did not grow");
        area.show_message_size(100);
        assert!((tall(&area) - usual).abs() < 0.1);
    }

    #[test]
    fn a_row_is_measured_again_when_it_changes_or_its_bar_opens() {
        let mut area = numbered(0..2);
        let pictures = Pictures::default();
        let sized = |area: &TimelineArea| -> Vec<Row> {
            let look = Look { pictures: &pictures, pins: &area.pins, aloud: &area.aloud, translations: &area.translations, saved: &area.saved, voice: &area.voice, videos: &area.videos, say, compact: area.compact, actions_fit: true, clock: Clock::Shared, shift: area.shift, names: Names::Coloured, message_size: area.message_size, own: None };
            let placed = area.lines.placed.iter().zip(area.timeline.rows.iter());
            placed
                .map(|(&(_, placed), row)| area.with_look(placed, row, Place::Room, look))
                .collect()
        };
        let first = sized(&area);

        area.update(TimelineMsg::ToggleActions(Arc::from("r1")));
        let open = sized(&area);
        assert_eq!(open.first(), first.first());
        assert_ne!(open.get(1), first.get(1), "the open bar did not count");
        area.update(TimelineMsg::ToggleActions(Arc::from("r1")));

        let mut vm = area.timeline.clone();
        let mut rows = vm.rows.to_vec();
        if let Some(last) = rows.last_mut() {
            last.edited = true;
        }
        vm.rows = rows.into();
        area.show_timeline(&vm);
        let edited = sized(&area);
        assert_eq!(edited.first(), first.first());
        assert_ne!(edited.get(1), first.get(1), "the edit did not count");
    }

    #[test]
    fn an_open_fold_that_starts_the_new_messages_has_one_line() {
        let mut area = folded_area(false);
        let mut vm = area.timeline.clone();
        vm.new_messages_line = Some(EventId::new("$s0"));
        area.show_timeline(&vm);
        let first = vm.folds.first().map(|fold| Arc::clone(&fold.first));
        area.update(TimelineMsg::ToggleFold(first.unwrap_or_else(|| Arc::from(""))));
        let lines = area.lines.placed.iter();
        assert_eq!(lines.filter(|(line, _)| *line == Line::New).count(), 1);
    }

    #[test]
    fn a_local_echo_never_starts_the_new_messages_line() {
        let mut area = opened(true, false);
        let mut vm = area.timeline.clone();
        vm.new_messages_line = None;
        area.show_timeline(&vm);
        assert!(!starts_new(&vm, &row_with("", false)), "no event id, yet the line");
    }

    #[test]
    fn the_new_messages_rule_is_the_accent() {
        let theme = Theme::Light;
        assert_eq!(new_messages_rule(&theme).color, theme.palette().primary.base.color);
    }

    #[test]
    fn a_new_day_is_marked_above_its_first_message() {
        let row = TimelineRow {
            day: Some(Arc::from("Saturday 19 December")),
            ..row_with("", false)
        };
        let area = area_with(vec![row]);

        assert!(
            shows(&area, "Saturday 19 December"),
            "the day separator is not shown"
        );
    }

    fn reacted(event: &str, reactions: &[(&str, bool)]) -> TimelineRow {
        TimelineRow {
            id: Arc::from(format!("item-{event}")),
            event_id: Some(EventId::new(format!("${event}"))),
            quote: None,
            reactions: reactions
                .iter()
                .map(|(key, mine)| ReactionChip {
                    key: Arc::from(*key),
                    label: Arc::from(format!("{key} 2")),
                    mine: *mine,
                    who: Arc::from(format!("Bob reacted with {key}")),
                })
                .collect(),
            ..row_with("", false)
        }
    }

    fn area_with(rows: Vec<TimelineRow>) -> TimelineArea {
        let mut area = TimelineArea::default();
        area.show_timeline(&TimelineVm {
            room: Some(RoomId::new("!room:example.org")),
            rows: rows.into(),
            ..TimelineVm::default()
        });
        area
    }

    /// What clicking `label` sends, leaving out the pointer entering and leaving rows.
    fn click(area: &TimelineArea, label: &str) -> Vec<Message> {
        let pictures = Pictures::default();
        let mut ui = simulator(area.view(&pictures, say));
        if ui.click(label).is_err() {
            return Vec::new();
        }
        ui.into_messages()
            .filter(|message| {
                !matches!(
                    message,
                    Message::Timeline(TimelineMsg::Hover(_) | TimelineMsg::Unhover(_))
                )
            })
            .collect()
    }

    fn react(event: &str, key: &str) -> Message {
        Message::Timeline(TimelineMsg::React {
            event: EventId::new(format!("${event}")),
            key: Arc::from(key),
        })
    }

    #[test]
    fn pressing_a_reaction_chip_toggles_that_reaction() {
        let area = area_with(vec![reacted("e1", &[("👍", true), ("🎉", false)])]);
        assert_eq!(click(&area, "👍 2"), vec![react("e1", "👍")]);
        assert_eq!(click(&area, "🎉 2"), vec![react("e1", "🎉")]);
    }

    #[test]
    fn a_local_echo_shows_its_chips_but_nothing_presses_them() {
        let mut echo = reacted("e1", &[("👍", true)]);
        echo.event_id = None;
        let area = area_with(vec![echo]);
        assert!(shows(&area, "👍 2"), "the chip is not shown");
        assert!(
            click(&area, "👍 2").is_empty(),
            "a local echo was reacted to"
        );
        assert!(
            click(&area, ACTIONS_LABEL).is_empty(),
            "a local echo has actions"
        );
    }

    #[test]
    fn the_quick_reactions_show_once_the_bar_is_opened() {
        let mut area = area_with(vec![reacted("e1", &[])]);
        assert!(!shows(&area, "😂"), "the bar shows before it is opened");
        assert_eq!(
            click(&area, ACTIONS_LABEL),
            vec![Message::Timeline(TimelineMsg::ToggleActions(Arc::from(
                "item-e1"
            )))]
        );
        assert_eq!(
            area.update(TimelineMsg::ToggleActions(Arc::from("item-e1"))),
            None
        );
        for key in QUICK_REACTIONS {
            assert_eq!(click(&area, key), vec![react("e1", key)], "{key}");
        }
        let _ = area.update(TimelineMsg::ToggleActions(Arc::from("item-e1")));
        assert!(!shows(&area, "😂"), "a second press does not close the bar");
    }

    /// Where the text `label` is drawn in `area`, when it is.
    fn bounds_of(area: &TimelineArea, label: &str) -> Option<Rectangle> {
        let pictures = Pictures::default();
        simulator(area.view(&pictures, say))
            .find(label)
            .map(|found| found.bounds())
            .ok()
    }

    #[test]
    fn opening_the_bar_moves_no_message_and_covers_none_of_its_words() {
        let second = TimelineRow {
            body: Arc::from("second"),
            ..reacted("e2", &[])
        };
        let mut area = area_with(vec![reacted("e1", &[]), second]);
        let places = |area: &TimelineArea| {
            ["Alice", "hello", "second"].map(|label| bounds_of(area, label))
        };
        let before = places(&area);
        assert!(before.iter().all(Option::is_some), "{before:?}");
        let _ = area.update(TimelineMsg::Hover(Arc::from("item-e1")));
        assert!(shows(&area, "😂"), "hovering showed no bar");
        assert_eq!(places(&area), before, "a message moved");
        let reply = bounds_of(&area, tr!("Reply"));
        assert!(
            before.iter().flatten().all(|words| reply
                .is_some_and(|reply| words.intersection(&reply).is_none())),
            "the bar covers a message's words: {reply:?} over {before:?}"
        );
    }

    #[test]
    #[allow(clippy::expect_used, reason = "a message not drawn is a failing test")]
    fn the_bar_stays_in_a_narrow_chat() {
        let mut area = area_with(vec![reacted("e1", &[])]);
        let _ = area.update(TimelineMsg::Hover(Arc::from("item-e1")));
        let pictures = Pictures::default();
        let window = Size::new(240.0, 300.0);
        let mut ui = iced_test::Simulator::with_size(
            iced::Settings::default(),
            window,
            area.view_in(&pictures, say, false, None),
        );
        for label in [tr!("Reply"), MORE_REACTIONS, ACTIONS_LABEL] {
            let button = ui.find(label).expect("the button").bounds();
            assert!(button.x + button.width <= window.width, "{label}: {button:?}");
        }
        assert!(ui.find("Alice").is_ok());
        assert!(ui.find("😂").is_err(), "the + has them all");
    }

    #[test]
    #[allow(clippy::expect_used, reason = "a message not drawn is a failing test")]
    fn a_compact_message_is_one_line_with_no_picture() {
        let mut area = area_with(vec![reacted("e1", &[]), row_with("", false)]);
        let pictures = Pictures::default();
        let height = |area: &TimelineArea| content_height(&mut drawn(area, &pictures, 60.0));
        let roomy = height(&area);
        assert!(shows(&area, "A"), "no picture to leave out");
        area.show_compact(true);
        assert!(!shows(&area, "A"), "the picture still shows");
        assert!(height(&area) < roomy);
        let name = bounds_of(&area, "Alice").expect("the name");
        let words = bounds_of(&area, "hello").expect("the words");
        assert!(words.x > name.x + name.width, "the words are not beside the name");
        assert!((words.y - name.y).abs() < 4.0, "{words:?} is not level with {name:?}");
        area.show_compact(false);
        assert!((height(&area) - roomy).abs() < f32::EPSILON);
    }

    #[test]
    fn plain_names_are_all_the_colour_of_the_words() {
        let [ada, bob] = ["@ada:example.org", "@bob:example.org"].map(UserId::new);
        let theme = look::theme();
        assert_ne!(name_colour(&ada, Names::Coloured, &theme), name_colour(&bob, Names::Coloured, &theme));
        assert_eq!(name_colour(&ada, Names::Plain, &theme), look::main(&theme));
        assert_eq!(name_colour(&bob, Names::Plain, &theme), look::main(&theme));
    }

    #[test]
    fn the_bar_of_a_compact_message_opens_only_when_asked() {
        let mut area = area_with(vec![reacted("e1", &[])]);
        area.show_compact(true);
        let _ = area.update(TimelineMsg::Hover(Arc::from("item-e1")));
        assert!(!shows(&area, "😂"), "the bar covers what is pointed at");
        let open = click(&area, ACTIONS_LABEL);
        assert_eq!(
            open,
            [Message::Timeline(TimelineMsg::ToggleActions(Arc::from("item-e1")))]
        );
        let before = bounds_of(&area, "hello");
        let _ = area.update(TimelineMsg::ToggleActions(Arc::from("item-e1")));
        assert!(shows(&area, "😂"));
        assert_eq!(bounds_of(&area, "hello"), before, "the message moved");
    }

    /// `n` messages of one person, each going on from the one above.
    fn run(n: usize) -> Vec<TimelineRow> {
        (0..n)
            .map(|at| TimelineRow {
                continues: at > 0,
                body: Arc::from(format!("words {at}")),
                ..reacted(&format!("e{at}"), &[])
            })
            .collect()
    }

    #[test]
    fn a_run_of_messages_names_its_sender_once_and_takes_less_room() {
        let mut area = area_with(run(3));
        assert_eq!(area.lines.goes_on, [false, true, true]);
        assert!(shows(&area, "Alice"));
        let top = |words| bounds_of(&area, words).map_or(f32::NAN, |at| at.y);
        let step = top("words 2") - top("words 1");
        assert!(step < 30.0, "{step} between two short messages");
        area.show_compact(true);
        assert_eq!(area.lines.goes_on, [false; 3], "a compact message is one line with its sender");
    }

    #[test]
    fn a_message_that_goes_on_opens_its_actions_and_nothing_moves() {
        let mut area = area_with(run(3));
        assert!(!shows(&area, "Reply"));
        let before = bounds_of(&area, "words 2");
        let _ = area.update(TimelineMsg::Hover(Arc::from("item-e1")));
        assert!(shows(&area, "Reply") && shows(&area, MORE_REACTIONS));
        assert!(shows(&area, "09:30"));
        assert_eq!(bounds_of(&area, "words 2"), before, "the next message moved");
    }

    #[test]
    fn the_first_new_message_says_who_wrote_it() {
        let mut area = TimelineArea::default();
        area.show_timeline(&TimelineVm {
            room: Some(RoomId::new("!room:example.org")),
            rows: run(3).into(),
            new_messages_line: Some(EventId::new("$e1")),
            ..TimelineVm::default()
        });
        assert_eq!(area.lines.goes_on, [false, false, true]);
    }

    #[test]
    fn hovering_a_row_opens_its_bar_and_leaving_it_closes_it() {
        let mut area = area_with(vec![reacted("e1", &[]), reacted("e2", &[])]);
        let _ = area.update(TimelineMsg::Hover(Arc::from("item-e1")));
        assert!(area.bar_open("item-e1"));
        // The next row is entered before the last is left.
        let _ = area.update(TimelineMsg::Hover(Arc::from("item-e2")));
        let _ = area.update(TimelineMsg::Unhover(Arc::from("item-e1")));
        assert!(area.bar_open("item-e2"), "leaving one row closed the next");
        assert!(!area.bar_open("item-e1"));
        let _ = area.update(TimelineMsg::Unhover(Arc::from("item-e2")));
        assert!(!area.bar_open("item-e2"));
    }

    #[test]
    fn reply_in_the_bar_names_the_message_and_its_sender_and_closes_the_bar() {
        let mut area = area_with(vec![reacted("e1", &[])]);
        assert!(
            click(&area, "Reply").is_empty(),
            "Reply shows before the bar opens"
        );
        let _ = area.update(TimelineMsg::ToggleActions(Arc::from("item-e1")));
        let reply = TimelineMsg::Reply {
            event: EventId::new("$e1"),
            sender: Arc::from("Alice"),
        };
        assert_eq!(
            click(&area, "Reply"),
            vec![Message::Timeline(reply.clone())]
        );
        assert_eq!(
            area.update(reply),
            Some(TimelineRequest::Reply {
                event: EventId::new("$e1"),
                sender: Arc::from("Alice"),
            })
        );
        assert!(!area.bar_open("item-e1"), "the bar stays open after Reply");
    }

    fn own(event: &str) -> TimelineRow {
        TimelineRow {
            body: Arc::from("oops, wrong room"),
            redact: Some(CanRedact::granted()),
            ..reacted(event, &[])
        }
    }

    #[test]
    fn delete_asks_on_a_card_and_only_yes_deletes() {
        let mut area = area_with(vec![own("e1")]);
        let _ = area.update(TimelineMsg::ToggleMenu(Arc::from("item-e1")));
        let ask = TimelineMsg::AskDelete {
            event: EventId::new("$e1"),
            preview: Arc::from("oops, wrong room"),
            cap: CanRedact::granted(),
        };
        assert_eq!(click(&area, "Delete"), vec![Message::Timeline(ask.clone())]);
        assert_eq!(area.update(ask.clone()), None, "asking deleted at once");
        assert!(
            !area.bar_open("item-e1"),
            "the bar stays open behind the card"
        );

        let Some(card) = area.delete_card() else {
            return assert!(area.is_deleting(), "no delete card");
        };
        let mut ui = simulator(card);
        assert!(ui.find(tr(DELETE_TITLE)).is_ok(), "the card has no title");
        assert!(
            ui.find("oops, wrong room").is_ok(),
            "the card does not show the message"
        );
        assert!(ui.click("Cancel").is_ok(), "the card has no Cancel");
        assert_eq!(
            ui.into_messages().collect::<Vec<_>>(),
            vec![Message::Timeline(TimelineMsg::CancelDelete)]
        );

        assert_eq!(area.update(TimelineMsg::CancelDelete), None);
        assert!(!area.is_deleting(), "Cancel left the card open");
        assert_eq!(
            area.update(TimelineMsg::ConfirmDelete),
            None,
            "a closed card deleted"
        );

        let _ = area.update(ask);
        let _ = area.update(TimelineMsg::DeleteReason("wrong room".to_owned()));
        assert_eq!(
            area.update(TimelineMsg::ConfirmDelete),
            Some(TimelineRequest::Delete {
                event: EventId::new("$e1"),
                cap: CanRedact::granted(),
                reason: "wrong room".to_owned(),
            })
        );
        assert!(!area.is_deleting(), "the card outlived its Delete");
    }

    #[test]
    fn delete_asks_nothing_while_shift_is_held() {
        let mut area = area_with(vec![own("e1")]);
        let _ = area.update(TimelineMsg::ToggleMenu(Arc::from("item-e1")));
        area.shift_held(true);
        let ask = TimelineMsg::AskDelete {
            event: EventId::new("$e1"),
            preview: Arc::from("oops, wrong room"),
            cap: CanRedact::granted(),
        };
        assert_eq!(
            click(&area, tr(DELETE_NOW)),
            vec![Message::Timeline(ask.clone())]
        );
        assert_eq!(
            area.update(ask.clone()),
            Some(TimelineRequest::Delete {
                event: EventId::new("$e1"),
                cap: CanRedact::granted(),
                reason: String::new(),
            })
        );
        assert!(!area.is_deleting(), "the card opened");
        area.shift_held(false);
        assert_eq!(area.update(ask), None, "Shift let go still skips the card");
        assert!(area.is_deleting());
    }

    #[test]
    fn a_message_the_user_may_not_delete_offers_no_delete() {
        let mut area = area_with(vec![reacted("e1", &[])]);
        let _ = area.update(TimelineMsg::ToggleActions(Arc::from("item-e1")));
        assert!(click(&area, "Delete").is_empty());
        assert!(area.delete_card().is_none());
    }

    #[test]
    fn a_reaction_is_handed_to_the_shell() {
        let mut area = TimelineArea::default();
        assert_eq!(
            area.update(TimelineMsg::React {
                event: EventId::new("$e1"),
                key: Arc::from("👍"),
            }),
            Some(TimelineRequest::React {
                event: EventId::new("$e1"),
                key: Arc::from("👍")
            })
        );
    }

    fn editable(event: &str, body: &str) -> TimelineRow {
        TimelineRow {
            body: Arc::from(body),
            edit: Some(CanEdit::granted()),
            ..reacted(event, &[])
        }
    }

    #[test]
    fn edit_in_the_menu_hands_the_message_and_its_text_to_the_composer() {
        let mut area = area_with(vec![editable("e1", "lunch at 12?")]);
        let _ = area.update(TimelineMsg::ToggleMenu(Arc::from("item-e1")));
        let edit = TimelineMsg::Edit {
            event: EventId::new("$e1"),
            body: Arc::from("lunch at 12?"),
            cap: CanEdit::granted(),
        };
        assert_eq!(click(&area, "Edit"), vec![Message::Timeline(edit.clone())]);
        assert_eq!(
            area.update(edit),
            Some(TimelineRequest::Edit {
                event: EventId::new("$e1"),
                body: Arc::from("lunch at 12?"),
                cap: CanEdit::granted(),
            })
        );
        assert!(!area.bar_open("item-e1"), "the bar stays open after Edit");
    }

    #[test]
    fn a_message_the_user_may_not_edit_offers_no_edit() {
        let mut area = area_with(vec![reacted("e1", &[])]);
        let _ = area.update(TimelineMsg::ToggleActions(Arc::from("item-e1")));
        assert!(click(&area, "Edit").is_empty());
    }

    #[test]
    fn the_last_editable_message_is_the_newest_one_the_user_may_edit() {
        assert_eq!(TimelineArea::default().last_editable(), None);
        let echo = TimelineRow {
            event_id: None,
            ..editable("e3", "sending")
        };
        let area = area_with(vec![
            editable("e1", "first"),
            editable("e2", "second"),
            reacted("e4", &[]),
            echo,
        ]);
        assert_eq!(
            area.last_editable(),
            Some((EventId::new("$e2"), Arc::from("second"), CanEdit::granted()))
        );
    }

    fn threaded(event: &str) -> TimelineRow {
        TimelineRow {
            thread: Some(ThreadLink {
                root: EventId::new(format!("${event}")),
                label: Arc::from("2 replies"),
            }),
            ..reacted(event, &[])
        }
    }

    fn thread_of(room: &str, rows: Vec<TimelineRow>) -> ThreadVm {
        ThreadVm {
            room: Some(RoomId::new(room)),
            root: Some(EventId::new("$e1")),
            rows: rows.into(),
            ..ThreadVm::default()
        }
    }

    #[test]
    fn a_messages_replies_open_its_thread() {
        let mut area = area_with(vec![threaded("e1")]);
        let open = TimelineMsg::OpenThread(EventId::new("$e1"));
        assert_eq!(
            click(&area, "2 replies"),
            vec![Message::Timeline(open.clone())]
        );
        let _ = area.update(TimelineMsg::ToggleActions(Arc::from("item-e1")));
        assert_eq!(
            area.update(open),
            Some(TimelineRequest::OpenThread {
                root: EventId::new("$e1")
            })
        );
        assert!(
            !area.bar_open("item-e1"),
            "the bar stays open after opening the thread"
        );
    }

    #[test]
    fn an_open_thread_takes_the_rooms_place_with_a_way_back() {
        let mut area = area_with(vec![TimelineRow {
            body: Arc::from("in the room"),
            ..reacted("e0", &[])
        }]);
        area.show_thread(&thread_of(
            "!room:example.org",
            vec![TimelineRow {
                body: Arc::from("in the thread"),
                ..editable("e1", "in the thread")
            }],
        ));
        assert_eq!(area.thread_root(), Some(&EventId::new("$e1")));
        assert!(shows(&area, "in the thread"));
        assert!(
            !shows(&area, "in the room"),
            "the room shows under the thread"
        );
        assert!(
            !click(&area, ACTIONS_LABEL).is_empty(),
            "a thread's message offers no actions"
        );
        assert_eq!(
            click(&area, tr(CLOSE_THREAD)),
            vec![Message::Timeline(TimelineMsg::CloseThread)]
        );
        assert_eq!(
            area.update(TimelineMsg::CloseThread),
            Some(TimelineRequest::CloseThread)
        );
    }

    #[test]
    fn a_thread_of_another_room_is_not_shown() {
        let mut area = area_with(vec![TimelineRow {
            body: Arc::from("in the room"),
            ..reacted("e0", &[])
        }]);
        area.show_thread(&thread_of("!other:example.org", Vec::new()));
        assert_eq!(area.thread_root(), None);
        assert!(shows(&area, "in the room"));
        assert_eq!(TimelineArea::default().thread_root(), None);
    }

    #[test]
    fn a_thread_says_while_it_loads_and_when_it_failed() {
        let mut area = area_with(Vec::new());
        area.show_thread(&ThreadVm {
            loading: true,
            ..thread_of("!room:example.org", Vec::new())
        });
        assert!(shows(&area, tr(LOADING_THREAD)));
        area.show_thread(&ThreadVm {
            loading: false,
            failure: Some(photon_api::timeline::ThreadFailed::Failed),
            ..thread_of("!room:example.org", Vec::new())
        });
        assert!(shows(
            &area,
            "Opening the thread failed. The log has details."
        ));
        assert!(!shows(&area, tr(LOADING_THREAD)));
    }

    fn notice(id: &str, body: &str) -> TimelineRow {
        TimelineRow {
            id: Arc::from(id),
            event_id: Some(EventId::new(format!("${id}"))),
            sender: Arc::from("Lace"),
            body: Arc::from(body),
            kind: RowKind::State,
            quote: None,
            ..row_with("", false)
        }
    }

    fn folded_area(open: bool) -> TimelineArea {
        let mut area = TimelineArea::default();
        area.show_timeline(&TimelineVm {
            room: Some(RoomId::new("!room:example.org")),
            rows: Arc::from([notice("s0", "Lace joined"), notice("s1", "Jana joined")]),
            folds: Arc::from([NoticeFold {
                first: Arc::from("s0"),
                len: 2,
                summary: Arc::from("Lace joined, Jana joined"),
            }]),
            ..TimelineVm::default()
        });
        if open {
            area.update(TimelineMsg::ToggleFold(Arc::from("s0")));
        }
        area
    }

    // expect: both rows are drawn on screen by design, and the test says so if not.
    #[test]
    #[allow(clippy::expect_used)]
    fn a_notice_line_is_set_in_from_the_messages() {
        let area = area_with(vec![row_with("", false), notice("s0", "Lace joined")]);
        let pictures = Pictures::default();
        let mut ui = simulator(area.view(&pictures, say));
        let message = ui.find("hello").expect("the message");
        let line = ui.find("Lace joined   09:30").expect("the notice");
        assert!(
            line.bounds().x > message.bounds().x,
            "the notice starts where the messages do"
        );
    }

    #[test]
    fn a_message_that_mentions_this_account_is_tinted_and_outlined() {
        let style = mention_style(&Theme::Light);
        assert!(style.background.is_some(), "no tint");
        assert!(style.border.width > 0.0, "no outline");
    }

    #[test]
    fn a_mention_is_bold() {
        assert_eq!(mention_font().weight, font::Weight::Bold);
    }

    #[test]
    fn a_notice_is_one_quiet_line_with_its_time_and_no_actions() {
        let area = area_with(vec![notice("s0", "Lace joined")]);
        assert!(shows(&area, "Lace joined   09:30"), "the notice line is not shown");
        assert!(!shows(&area, "Lace"), "a notice names its sender on a header");
        assert!(!shows(&area, ACTIONS_LABEL), "a notice offers an action bar");
    }

    #[test]
    fn a_closed_fold_shows_its_summary_and_pressing_it_opens_the_fold() {
        let area = folded_area(false);
        let summary = format!("{FOLD_CLOSED} Lace joined, Jana joined");
        assert!(shows(&area, &summary), "the summary is not shown");
        assert!(!shows(&area, "Lace joined   09:30"), "a closed fold shows its rows");
        assert_eq!(
            click(&area, &summary),
            vec![Message::Timeline(TimelineMsg::ToggleFold(Arc::from("s0")))]
        );
    }

    #[test]
    fn an_open_fold_shows_its_rows_under_its_summary_until_closed_again() {
        let mut area = folded_area(true);
        assert!(shows(&area, &format!("{FOLD_OPEN} Lace joined, Jana joined")));
        assert!(shows(&area, "Lace joined   09:30"));
        assert!(shows(&area, "Jana joined   09:30"));
        area.update(TimelineMsg::ToggleFold(Arc::from("s0")));
        assert!(!shows(&area, "Jana joined   09:30"), "the fold did not close");
    }

    #[test]
    fn a_new_day_is_named_above_its_first_row_and_above_a_fold() {
        let mut message = row_with("", false);
        message.quote = None;
        message.day = Some(Arc::from("Monday 1 January 2024"));
        let area = area_with(vec![message]);
        assert!(shows(&area, "Monday 1 January 2024"));
        let days = days_of(&area.lines.placed, &area.timeline.rows);
        assert_eq!(days, [(0, Arc::from("Monday 1 January 2024"))]);

        let mut area = folded_area(false);
        let mut vm = area.timeline.clone();
        let mut rows = vm.rows.to_vec();
        if let Some(first) = rows.first_mut() {
            first.day = Some(Arc::from("Tuesday 2 January 2024"));
        }
        vm.rows = rows.into();
        area.show_timeline(&vm);
        assert!(shows(&area, "Tuesday 2 January 2024"), "a fold's day is not named");
        let days = days_of(&area.lines.placed, &area.timeline.rows);
        assert_eq!(days, [(0, Arc::from("Tuesday 2 January 2024"))]);
    }

    fn mention(start: usize, end: usize) -> MentionSpan {
        MentionSpan {
            start,
            end,
            target: photon_api::drafts::MentionTarget::Room,
        }
    }

    /// The runs of `body` with only `mentions`, as text and whether each is a mention.
    fn mention_runs<'a>(body: &'a str, mentions: &[MentionSpan]) -> Vec<(&'a str, bool)> {
        body_runs(body, mentions, &[])
            .into_iter()
            .map(|run| (run.text, run.mention))
            .collect()
    }

    fn link(start: usize, end: usize, href: &str) -> LinkSpan {
        LinkSpan {
            start,
            end,
            href: Arc::from(href),
            name: None,
        }
    }

    #[test]
    fn a_link_with_a_name_shows_it_in_place_of_its_address() {
        let named = LinkSpan {
            name: Some(Arc::from("#General")),
            ..link(4, 9, "matrix:r/a")
        };
        assert_eq!(
            link_runs("see a.org!", &[], &[named]),
            [("see ", false, None), ("#General", false, Some("matrix:r/a")), ("!", false, None)]
        );
    }

    /// The runs of `body`, as text and where each goes.
    fn link_runs<'a>(
        body: &'a str,
        mentions: &[MentionSpan],
        links: &'a [LinkSpan],
    ) -> Vec<(&'a str, bool, Option<&'a str>)> {
        body_runs(body, mentions, links)
            .into_iter()
            .map(|run| (run.text, run.mention, run.link.map(|href| &**href)))
            .collect()
    }

    #[test]
    fn a_body_is_cut_into_plain_text_and_mentions() {
        assert_eq!(
            mention_runs("hi @Ali and @room!", &[mention(3, 7), mention(12, 17)]),
            [
                ("hi ", false),
                ("@Ali", true),
                (" and ", false),
                ("@room", true),
                ("!", false)
            ]
        );
        assert_eq!(mention_runs("@Ali", &[mention(0, 4)]), [("@Ali", true)]);
    }

    #[test]
    fn a_mention_that_does_not_lie_on_the_text_is_left_plain() {
        assert_eq!(mention_runs("héllo", &[mention(1, 2)]), [("héllo", false)]);
        assert_eq!(mention_runs("hi", &[mention(1, 9)]), [("hi", false)]);
        assert_eq!(mention_runs("", &[]), Vec::<(&str, bool)>::new());
    }

    #[test]
    fn an_empty_span_is_dropped_and_does_not_hide_the_next_one() {
        assert_eq!(
            mention_runs("hi @Ali", &[mention(5, 5), mention(3, 7)]),
            [("hi ", false), ("@Ali", true)]
        );
    }

    #[test]
    fn a_link_is_its_own_run_going_to_its_address() {
        let links = [link(4, 17, "https://a.org")];
        assert_eq!(
            link_runs("see https://a.org now", &[], &links),
            [
                ("see ", false, None),
                ("https://a.org", false, Some("https://a.org")),
                (" now", false, None),
            ]
        );
    }

    #[test]
    fn mentions_and_links_side_by_side_keep_their_own_runs() {
        let body = "@Ali www.a.org!";
        let links = [link(5, 14, "https://www.a.org")];
        assert_eq!(
            link_runs(body, &[mention(0, 4)], &links),
            [
                ("@Ali", true, None),
                (" ", false, None),
                ("www.a.org", false, Some("https://www.a.org")),
                ("!", false, None),
            ]
        );
    }

    #[test]
    fn a_link_that_does_not_lie_on_the_text_or_overlaps_the_one_before_is_left_plain() {
        let links = [link(0, 2, "https://x.org"), link(1, 3, "https://y.org")];
        assert_eq!(
            link_runs("héllo", &[], &links[..1]),
            [("héllo", false, None)]
        );
        assert_eq!(
            link_runs("abc", &[], &links),
            [("ab", false, Some("https://x.org")), ("c", false, None)]
        );
    }

    #[test]
    fn a_link_button_shows_the_address_without_its_scheme_cut_short() {
        assert_eq!(link_label("https://a.org/x"), "Open a.org/x");
        assert_eq!(link_label("mailto:me@a.org"), "Open mailto:me@a.org");
        let long = format!("https://{}", "a".repeat(40));
        assert_eq!(link_label(&long), format!("Open {}…", "a".repeat(32)));
        let exact = format!("https://{}", "a".repeat(32));
        assert_eq!(link_label(&exact), format!("Open {}", "a".repeat(32)));
    }

    fn linked(event: &str) -> TimelineRow {
        TimelineRow {
            body: Arc::from("see https://a.org"),
            links: Arc::from([link(4, 17, "https://a.org")]),
            ..reacted(event, &[])
        }
    }

    // expect: the row is drawn on screen by design, and the test says so if not.
    #[test]
    #[allow(clippy::expect_used)]
    fn pressing_a_link_in_a_message_asks_to_open_it() {
        let mut area = area_with(vec![linked("e1")]);
        let open = TimelineMsg::OpenLink(Arc::from("https://a.org"));
        // A link opens on a press over it: move the pointer onto the middle of the text,
        // which is inside the link, then press.
        let pictures = Pictures::default();
        let mut ui = simulator(area.view(&pictures, say));
        let target = ui.find("see https://a.org").expect("the message's text");
        let middle = iced_test::selector::Bounded::visible_bounds(&target)
            .expect("on screen")
            .center();
        ui.point_at(middle);
        let _ = ui.simulate([iced::Event::Mouse(iced::mouse::Event::CursorMoved {
            position: middle,
        })]);
        let _ = ui.simulate(iced_test::simulator::click());
        let pressed: Vec<Message> = ui
            .into_messages()
            .filter(|message| {
                !matches!(
                    message,
                    Message::Timeline(TimelineMsg::Hover(_) | TimelineMsg::Unhover(_))
                )
            })
            .collect();
        assert_eq!(pressed, vec![Message::Timeline(open.clone())]);
        assert_eq!(
            area.update(open),
            Some(TimelineRequest::OpenLink {
                href: Arc::from("https://a.org")
            })
        );
    }

    #[test]
    fn the_menu_opens_a_link_and_copies_a_permalink_from_the_keyboard() {
        let mut area = area_with(vec![linked("e1")]);
        assert!(click(&area, tr(COPY_LINK)).is_empty(), "no bar yet");
        let _ = area.update(TimelineMsg::ToggleMenu(Arc::from("item-e1")));
        assert_eq!(
            click(&area, "Open a.org"),
            vec![Message::Timeline(TimelineMsg::OpenLink(Arc::from(
                "https://a.org"
            )))]
        );
        let copy = TimelineMsg::CopyLink(EventId::new("$e1"));
        assert_eq!(click(&area, tr(COPY_LINK)), vec![Message::Timeline(copy.clone())]);
        assert_eq!(
            area.update(copy),
            Some(TimelineRequest::CopyPermalink {
                room: RoomId::new("!room:example.org"),
                event: EventId::new("$e1"),
            })
        );
        assert!(!area.bar_open("item-e1"), "the bar closes after Copy link");
    }

    #[test]
    fn the_menu_copies_the_words_of_a_message() {
        let mut area = area_with(vec![linked("e1")]);
        let _ = area.update(TimelineMsg::ToggleMenu(Arc::from("item-e1")));
        let pressed = click(&area, tr(COPY_TEXT));
        let asked: Vec<_> = pressed
            .into_iter()
            .filter_map(|message| match message {
                Message::Timeline(copy) => area.update(copy),
                _ => None,
            })
            .collect();
        assert!(
            matches!(
                asked.as_slice(),
                [TimelineRequest::CopyText { text }] if text.contains("https://a.org")
            ),
            "{asked:?}"
        );
        assert!(!area.bar_open("item-e1"), "the menu closes after Copy text");
    }

    #[test]
    fn copying_a_permalink_with_no_room_open_does_nothing() {
        let mut area = TimelineArea::default();
        assert_eq!(area.update(TimelineMsg::CopyLink(EventId::new("$e1"))), None);
    }
}
