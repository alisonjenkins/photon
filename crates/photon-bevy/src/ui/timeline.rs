//! The timeline panel (T080): who said what, when, for the open room, newest at the bottom.
//!
//! [`rows`] and [`view_model`] turn the client's items into plain text rows, with no Bevy in
//! them, so tests read what the user would read. [`TimelineLogicPlugin`] keeps the
//! [`TimelineView`] resource current; [`TimelineViewPlugin`] draws it on a texture-backed
//! panel.

mod arrive;
mod history;
mod view;

use photon_api::strings::MessageId;
use photon_core::strings;
use std::collections::HashSet;
use std::hash::BuildHasher;

use bevy::prelude::*;
use elementium_client::{ItemBody, ItemContent, Media, TimelineItem};
use photon_api::UserId;
use photon_api::drafts::MentionSpan;
use photon_api::parts::{RowActions, RowParts};
use photon_api::rooms::RoomRow;
use photon_api::timeline as core;

use crate::client_bridge::{BridgeSet, RoomOpenState, ThreadState, TimelineState};
use crate::frontend::ShownRooms;

pub use photon_api::timeline::RowKind;
pub use photon_core::present::{format_day, format_time, preview, quote_text, replies_label};
pub use view::{
    LINK_TEXT, MENTION_ROW, MentionTint, MessageLink, MessageRow, OpenFolds, ReplyQuoteText,
    TimelineViewPlugin, UnreadLine, UnreadPill, UnreadPillText,
};

/// One line of the conversation.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts about one row, each read on its own by the view"
)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TimelineRow {
    /// The client's item id; stable while the item goes from local echo to sent.
    pub id: String,
    pub sender: String,
    /// Who sent it, so a click on the name can open their profile; `None` for a notice.
    pub sender_id: Option<UserId>,
    /// The sender's picture in this room, once their profile is known.
    pub avatar: Option<Media>,
    /// `HH:MM`, UTC.
    pub time: String,
    pub body: String,
    /// "sending" or "not sent" for the user's own messages in flight; `None` otherwise.
    pub status: Option<&'static str>,
    /// The day this message opens, such as "Tuesday 14 November 2023" in UTC, when it is the
    /// first message after a date divider; `None` otherwise.
    pub day: Option<String>,
    /// The thread this message starts, when it has replies; `None` otherwise and inside a
    /// thread.
    pub thread: Option<ThreadLink>,
    /// The server's event id, which a reply names; `None` for a local echo.
    pub event_id: Option<String>,
    /// The message this one answers, such as "Alice: lunch?"; `None` when it is not a reply.
    pub quote: Option<String>,
    /// The reactions under the message, such as "👍 2", in the order each was first used.
    pub reactions: Vec<ReactionChip>,
    /// The sender changed the text after sending it.
    pub edited: bool,
    /// This account sent it as text and the server has it, so its text can be changed.
    pub editable: bool,
    /// This account sent it, the server has it and it is not deleted yet, so it can be
    /// deleted.
    pub deletable: bool,
    /// The picture or file the message carries, shown in place of its text.
    pub attachment: Option<Attachment>,
    /// A message, or a one-line notice about the room.
    pub kind: RowKind,
    /// Someone else's message that mentions the user: drawn lit, Slack style.
    pub mentions_me: bool,
    /// The first message the user has not read: the "New messages" line goes above it.
    pub first_unread: bool,
    /// The links in `body`, as the core found them, to underline and open on a press.
    pub links: Vec<photon_api::links::LinkSpan>,
}

/// A picture or file in a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attachment {
    /// A picture to show. The sizes are what the sender said, when they said.
    Image {
        /// Its file name, or the sender's caption when there is one.
        name: String,
        media: Media,
        width: Option<u32>,
        height: Option<u32>,
    },
    /// A file to name. Video and audio show as files until they can play.
    File {
        name: String,
        size: Option<u64>,
        media: Media,
    },
}

/// The largest box a picture is drawn in, in panel pixels.
pub const IMAGE_MAX: Vec2 = Vec2::new(480.0, 360.0);

/// The box a picture of `width` by `height` is drawn in: its own shape, scaled down to fit
/// [`IMAGE_MAX`], never up. A picture of unknown size gets the whole box.
#[must_use]
pub fn image_box(width: Option<u32>, height: Option<u32>) -> Vec2 {
    let (Some(width), Some(height)) = (width, height) else {
        return IMAGE_MAX;
    };
    if width == 0 || height == 0 {
        return IMAGE_MAX;
    }
    let side = |pixels: u32| f32::from(u16::try_from(pixels).unwrap_or(u16::MAX));
    let (width, height) = (side(width), side(height));
    let scale = (IMAGE_MAX.x / width).min(IMAGE_MAX.y / height).min(1.0);
    Vec2::new(width * scale, height * scale)
}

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
        format!("{value:.1} {unit}")
    } else {
        format!("{value:.0} {unit}")
    }
}

/// One reaction key under a message, and how many people used it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionChip {
    pub key: String,
    /// Such as "👍 2".
    pub label: String,
    /// This account is one of them, so pressing the chip takes the reaction back.
    pub mine: bool,
}

/// The way into a thread from its root: the root's event id and how many replies wait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadLink {
    pub root: String,
    /// Such as "2 replies".
    pub label: String,
}

/// The timeline panel as the contract's view of the open room.
///
/// It keeps the snapshot the core last handed over. The panel draws from [`TimelineView`], which the logic plugin builds from
/// the app's mirror of the same snapshot.
#[derive(Debug, Default)]
pub struct TimelinePanel {
    shown: core::TimelineVm,
}

impl TimelinePanel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The snapshot the core last handed over.
    #[must_use]
    pub const fn shown(&self) -> &core::TimelineVm {
        &self.shown
    }
}

impl photon_api::frontend::TimelineView for TimelinePanel {
    fn show_timeline(&mut self, timeline: &core::TimelineVm) {
        self.shown = timeline.clone();
    }
}

/// What the timeline panel shows.
#[derive(Resource, Debug, Default, PartialEq, Eq)]
pub struct TimelineView {
    /// The room's name; empty when no room is open.
    pub title: String,
    /// Oldest first.
    pub rows: Vec<TimelineRow>,
    /// Shown in place of the rows when there is something to say: loading, empty, failed.
    pub notice: Option<String>,
    /// The rows are one thread of the room, not the room's own timeline.
    pub in_thread: bool,
    /// The room is an invite: the panel offers to accept or decline it instead of rows.
    pub invite: bool,
    /// How many messages came in since the user last read the room, from the row marked
    /// [`TimelineRow::first_unread`] on; 0 when there is no "New messages" line.
    pub new_messages: usize,
}

/// The panel's heading: the room's name, or "Thread" while a thread is open.
#[must_use]
pub fn heading(view: &TimelineView) -> &str {
    if view.in_thread {
        strings::text(MessageId::ThreadHeading)
    } else {
        &view.title
    }
}

/// Whether `row` opens a new run of messages, drawn with its sender's avatar and name.
/// Messages in a row from the same sender share one header, unless a new day falls between.
#[must_use]
pub fn starts_group(previous: Option<&TimelineRow>, row: &TimelineRow) -> bool {
    row.day.is_some()
        || previous.is_none_or(|previous| {
            previous.sender != row.sender || previous.kind != RowKind::Message
        })
}

/// The muted line under a message's text, such as "sending" or "(edited)"; `None` when it
/// has neither.
#[must_use]
pub fn note(row: &TimelineRow) -> Option<String> {
    match (row.status, row.edited) {
        (Some(status), true) => Some(format!("{status} (edited)")),
        (Some(status), false) => Some(status.to_owned()),
        (None, true) => Some("(edited)".to_owned()),
        (None, false) => None,
    }
}

/// The rows of `items`, in order, as the core words them. The pictures and files keep the
/// client's media handles, which the core's rows name by key only.
#[must_use]
pub fn rows(items: &[TimelineItem]) -> Vec<TimelineRow> {
    rows_with(items, false)
}

/// [`rows`] for a room where the account may delete other people's messages if
/// `redact_others`.
#[must_use]
pub fn rows_with(items: &[TimelineItem], redact_others: bool) -> Vec<TimelineRow> {
    let by_id: std::collections::HashMap<&str, &TimelineItem> =
        items.iter().map(|item| (item.id.as_str(), item)).collect();
    photon_core::present::rows_for(items, redact_others)
        .iter()
        .map(|row| mirror_row(row, by_id.get(&*row.id).copied()))
        .collect()
}

/// One of the core's rows as the app's own, with the media taken from `item`, the item the
/// row was made from.
fn mirror_row(row: &core::TimelineRow, item: Option<&TimelineItem>) -> TimelineRow {
    let event = item.and_then(|item| match &item.body {
        ItemBody::Event(event) => Some(&**event),
        _ => None,
    });
    let mut mirror = Mirror {
        event,
        row: TimelineRow {
            avatar: event.and_then(|event| event.sender.avatar.clone()),
            ..TimelineRow::default()
        },
    };
    row.draw(&mut mirror);
    mirror.row
}

/// Collects the pieces of a core row into the app's own row.
struct Mirror<'a> {
    /// The item the row was made from, which holds the media the core's rows name by key.
    event: Option<&'a elementium_client::EventItem>,
    row: TimelineRow,
}

impl RowParts for Mirror<'_> {
    fn row(&mut self, id: &str, kind: RowKind) {
        id.clone_into(&mut self.row.id);
        self.row.kind = kind;
    }

    fn day(&mut self, day: &str) {
        self.row.day = Some(day.to_owned());
    }

    fn header(&mut self, sender: &str, sender_id: &UserId, time: &str) {
        sender.clone_into(&mut self.row.sender);
        self.row.sender_id = Some(sender_id.clone());
        time.clone_into(&mut self.row.time);
    }

    fn quote(&mut self, quote: &str) {
        self.row.quote = Some(quote.to_owned());
    }

    fn body(
        &mut self,
        body: &str,
        _mentions: &[MentionSpan],
        links: &[photon_api::links::LinkSpan],
        mentions_me: bool,
    ) {
        body.clone_into(&mut self.row.body);
        self.row.mentions_me = mentions_me;
        links.clone_into(&mut self.row.links);
    }

    fn attachment(&mut self, attachment: &core::Attachment) {
        let media = match self.event.map(|event| &event.content) {
            Some(ItemContent::Image { media, .. } | ItemContent::File { media, .. }) => {
                media.clone()
            }
            _ => return,
        };
        self.row.attachment = Some(match attachment {
            core::Attachment::Image {
                name,
                width,
                height,
                ..
            } => Attachment::Image {
                name: name.to_string(),
                media,
                width: *width,
                height: *height,
            },
            core::Attachment::File { name, size, .. } => Attachment::File {
                name: name.to_string(),
                size: *size,
                media,
            },
        });
    }

    fn reactions(&mut self, chips: &[core::ReactionChip]) {
        self.row.reactions = chips
            .iter()
            .map(|chip| ReactionChip {
                key: chip.key.to_string(),
                label: chip.label.to_string(),
                mine: chip.mine,
            })
            .collect();
    }

    fn thread(&mut self, link: &core::ThreadLink) {
        self.row.thread = Some(ThreadLink {
            root: link.root.to_string(),
            label: link.label.to_string(),
        });
    }

    fn status(&mut self, status: core::SendStatus) {
        self.row.status = Some(status.label());
    }

    fn edited(&mut self) {
        self.row.edited = true;
    }

    fn actions(&mut self, actions: RowActions<'_>) {
        self.row.event_id = actions.event_id.map(ToString::to_string);
        self.row.editable = actions.edit.is_some();
        self.row.deletable = actions.redact.is_some();
    }
}

/// A run of this many membership changes or more folds into one summary line.
pub const FOLD_AT: usize = 3;

/// How many lines of a run its summary names before "and N more".
const SUMMARY_NAMES: usize = 2;

/// One entry of the drawn timeline once runs of membership changes are folded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Folded<'a> {
    Row(&'a TimelineRow),
    /// The summary of a run of [`FOLD_AT`] or more membership changes, such as "Lace joined,
    /// rodji left and 3 more". `key` is the run's first row id. When `open`, the run's rows
    /// follow it.
    Fold {
        key: String,
        summary: String,
        open: bool,
    },
}

/// `rows` with each run of [`FOLD_AT`] or more membership changes folded under a summary,
/// unless its key is in `open`. A new day starts a new run.
#[must_use]
pub fn fold_state_runs<'a, S: BuildHasher>(
    rows: &'a [TimelineRow],
    open: &HashSet<String, S>,
) -> Vec<Folded<'a>> {
    let mut folded = Vec::with_capacity(rows.len());
    let mut rest = rows;
    while let Some(row) = rest.first() {
        let length = rest
            .iter()
            .enumerate()
            .take_while(|(at, next)| next.kind.is_state() && (*at == 0 || next.day.is_none()))
            .count();
        let (run, after) = if length < FOLD_AT {
            rest.split_at_checked(1).unwrap_or((rest, &[]))
        } else {
            rest.split_at_checked(length).unwrap_or((rest, &[]))
        };
        rest = after;
        if length < FOLD_AT {
            folded.push(Folded::Row(row));
            continue;
        }
        let is_open = open.contains(&row.id);
        folded.push(Folded::Fold {
            key: row.id.clone(),
            summary: summary(run),
            open: is_open,
        });
        if is_open {
            folded.extend(run.iter().map(Folded::Row));
        }
    }
    folded
}

/// "Lace joined, rodji left and 3 more", or "Alison created and configured the room" for a
/// run that opens with the room's creation and is all one person's doing. A change made
/// several times in a row is said once, with how many times.
fn summary(run: &[TimelineRow]) -> String {
    if let Some(first) = run.first()
        && first.kind == RowKind::Created
        && run.iter().all(|row| row.sender == first.sender)
    {
        return format!("{} created and configured the room", first.sender);
    }
    let mut said: Vec<(&str, usize)> = Vec::new();
    for row in run {
        match said.last_mut() {
            Some((body, times)) if *body == row.body => *times = times.saturating_add(1),
            _ => said.push((row.body.as_str(), 1)),
        }
    }
    let named: Vec<String> = said
        .iter()
        .take(SUMMARY_NAMES)
        .map(|(body, times)| {
            if *times > 1 {
                format!("{body} ({times} times)")
            } else {
                (*body).to_owned()
            }
        })
        .collect();
    let more: usize = said
        .iter()
        .skip(SUMMARY_NAMES)
        .map(|(_, times)| times)
        .sum();
    if more == 0 {
        named.join(", ")
    } else {
        format!("{} and {more} more", named.join(", "))
    }
}

/// What an invited room says in place of its timeline.
pub const INVITE_NOTICE: &str = strings::text(MessageId::InviteNotice);

/// What to show for the room the user is opening or has open, or for its open thread.
#[must_use]
pub fn view_model(
    open: &RoomOpenState,
    timeline: &TimelineState,
    rooms: &[RoomRow],
    thread: &ThreadState,
) -> TimelineView {
    let room_id = match open {
        RoomOpenState::Idle => {
            return TimelineView {
                notice: Some(strings::text(MessageId::ChooseARoom).to_owned()),
                ..TimelineView::default()
            };
        }
        RoomOpenState::Opening { room_id }
        | RoomOpenState::Open(crate::client_port::OpenedRoom { room_id })
        | RoomOpenState::Failed { room_id, .. }
        | RoomOpenState::Invited { room_id } => room_id,
    };
    let title = rooms
        .iter()
        .find(|room| room.id.as_str() == room_id)
        .map_or_else(|| room_id.clone(), |room| room.name.to_string());
    if let RoomOpenState::Failed { error, .. } = open {
        return TimelineView {
            title,
            notice: Some(error.to_string()),
            ..TimelineView::default()
        };
    }
    if matches!(open, RoomOpenState::Invited { .. }) {
        return TimelineView {
            title,
            notice: Some(INVITE_NOTICE.to_owned()),
            invite: true,
            ..TimelineView::default()
        };
    }
    if thread
        .open
        .as_ref()
        .is_some_and(|open| open.room_id == *room_id)
    {
        return thread_view(title, thread, timeline.redact_others);
    }
    let rows = rows_with(&timeline.items, timeline.redact_others);
    let notice = timeline.error.as_ref().map_or_else(
        || {
            rows.is_empty().then(|| {
                if matches!(open, RoomOpenState::Open(_)) {
                    strings::text(MessageId::NoMessages).to_owned()
                } else {
                    strings::text(MessageId::LoadingMessages).to_owned()
                }
            })
        },
        |error| Some(error.to_string()),
    );
    TimelineView {
        title,
        rows,
        notice,
        in_thread: false,
        invite: false,
        new_messages: 0,
    }
}

fn thread_view(title: String, thread: &ThreadState, redact_others: bool) -> TimelineView {
    let mut rows = rows_with(&thread.items, redact_others);
    for row in &mut rows {
        row.thread = None;
    }
    // The error's detail goes to the log; the panel only says what happened.
    let notice = if thread.error.is_some() {
        Some(strings::text(MessageId::ThreadOpenFailed).to_owned())
    } else {
        rows.is_empty()
            .then(|| strings::text(MessageId::LoadingThread).to_owned())
    };
    TimelineView {
        title,
        rows,
        notice,
        in_thread: true,
        invite: false,
        new_messages: 0,
    }
}

/// Put the core's "New messages" line on the row it goes above, with its count. A thread
/// has no line.
fn mark_new_messages(view: &mut TimelineView, timeline: &TimelineState) {
    if view.in_thread {
        return;
    }
    let Some(line) = &timeline.new_messages_line else {
        return;
    };
    for row in &mut view.rows {
        row.first_unread = row.event_id.as_ref() == Some(line);
    }
    view.new_messages = timeline.new_messages;
}

/// Keeps [`TimelineView`] current. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct TimelineLogicPlugin;

impl Plugin for TimelineLogicPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TimelineView>()
            .add_systems(Update, update_view.after(BridgeSet));
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn update_view(
    open: Res<RoomOpenState>,
    timeline: Res<TimelineState>,
    mut rooms: ShownRooms,
    thread: Res<ThreadState>,
    mut view: ResMut<TimelineView>,
) {
    if !(rooms.changed() || open.is_changed() || timeline.is_changed() || thread.is_changed()) {
        return;
    }
    let mut wanted = view_model(&open, &timeline, rooms.rows(), &thread);
    mark_new_messages(&mut wanted, &timeline);
    if *view != wanted {
        *view = wanted;
    }
}

#[cfg(test)]
mod tests {
    use super::{TimelineRow, TimelineView, mark_new_messages};
    use crate::client_bridge::TimelineState;

    fn view(in_thread: bool) -> TimelineView {
        TimelineView {
            rows: (1..=3)
                .map(|n| TimelineRow {
                    id: format!("item-{n}"),
                    event_id: Some(format!("$e{n}")),
                    ..TimelineRow::default()
                })
                .collect(),
            in_thread,
            ..TimelineView::default()
        }
    }

    fn lined(view: &TimelineView) -> Vec<&str> {
        view.rows
            .iter()
            .filter(|row| row.first_unread)
            .map(|row| row.id.as_str())
            .collect()
    }

    fn timeline(line: Option<&str>, count: usize) -> TimelineState {
        TimelineState {
            new_messages_line: line.map(str::to_owned),
            new_messages: count,
            ..TimelineState::default()
        }
    }

    #[test]
    fn the_line_goes_on_the_row_the_core_named() {
        let mut room = view(false);
        mark_new_messages(&mut room, &timeline(Some("$e2"), 2));
        assert_eq!((lined(&room), room.new_messages), (vec!["item-2"], 2));
    }

    #[test]
    fn no_line_without_one_from_the_core() {
        let mut room = view(false);
        mark_new_messages(&mut room, &timeline(None, 0));
        assert_eq!((lined(&room), room.new_messages), (Vec::<&str>::new(), 0));
    }

    #[test]
    fn a_thread_has_no_line() {
        let mut thread = view(true);
        mark_new_messages(&mut thread, &timeline(Some("$e2"), 2));
        assert_eq!(
            (lined(&thread), thread.new_messages),
            (Vec::<&str>::new(), 0)
        );
    }
}
