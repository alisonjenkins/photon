//! The pieces of a row a GUI draws separately (spec 017, plan section 2).
//!
//! A view that gets a whole [`TimelineRow`] can ignore a field and still compile. A GUI that
//! implements [`RowParts`] cannot: [`TimelineRow::draw`] destructures the row without `..`, so
//! a new field breaks `draw`, whose author adds a method here, which breaks every GUI.
//!
//! [`RoomRowParts`] and [`TileParts`] do the same for a room list row and a call tile.

use std::sync::Arc;

use crate::call_trust::CallTrust;
use crate::calls::LinkQuality;
use crate::calls::PausedVm;
use crate::capabilities::{CanEdit, CanEditRoom, CanModerate, CanRedact};
use crate::drafts::MentionSpan;
use crate::formatted::FormattedBody;
use crate::ids::{EventId, RoomId, UnsentId, UserId};
use crate::links::LinkSpan;
use crate::room_menu::RoomTag;
use crate::readers::ReadersRow;
use crate::planned_calls::PlannedCallRow;
use crate::polls::PollRow;
use crate::rooms::{CallPerson, Membership, RoomKind, RoomRow, UnreadBadge};
use crate::timeline::CallBack;
use crate::timeline::{Attachment, MessageActs, ReactionChip, RowKind, SendStatus, ThreadLink, TimelineRow, TrustIssue};

/// What the user may do to a message.
#[derive(Debug, Clone, Copy)]
pub struct RowActions<'a> {
    /// The server's event id; `None` for a local echo, which nothing can act on yet.
    pub event_id: Option<&'a EventId>,
    /// Present when the text can be changed.
    pub edit: Option<&'a CanEdit>,
    /// Present when the message can be deleted.
    pub redact: Option<&'a CanRedact>,
    /// What else can be done to it.
    pub acts: MessageActs,
}

/// Every piece of a [`TimelineRow`]. No method has a default: a GUI draws each or says why not.
pub trait RowParts {
    /// First call: which row this is, and whether it is a message or a room notice.
    fn row(&mut self, id: &str, kind: RowKind);
    /// The day this row opens, when it follows a date divider.
    fn day(&mut self, day: &str);
    /// The sender's picture, before the header, when their profile has one: a key that
    /// [`crate::media::MediaApi::picture`] takes.
    fn avatar(&mut self, key: &str);
    /// The sender's name, and who they are so their card can be opened from it.
    fn header(&mut self, sender: &str, sender_id: &UserId, time: &str);
    /// Why the message may not be from its sender, or was not private; after the header. Not
    /// called when nothing is known to be wrong.
    fn trust(&mut self, issue: TrustIssue);
    /// Who has read up to this message, drawn beside the header.
    fn readers(&mut self, readers: &ReadersRow);
    /// The message this one answers, and which it is, to go to on a press.
    fn quote(&mut self, quote: &str, quoted: Option<&EventId>);
    /// The text, with the byte ranges of it that `mentions` people or `@room`, to draw as pills,
    /// and the ones that are `links`, to underline and open on a press.
    fn body(&mut self, body: &str, mentions: &[MentionSpan], links: &[LinkSpan], mentions_me: bool);
    /// The message as its sender formatted it, called in place of [`Self::body`] when it has
    /// formatting. `body` is the same message as plain text, with its `links`.
    fn formatted(
        &mut self,
        formatted: &FormattedBody,
        body: &str,
        links: &[LinkSpan],
        mentions_me: bool,
    );
    /// The message's picture or file. A sticker comes in place of [`Self::body`].
    fn attachment(&mut self, attachment: &Attachment);
    /// The poll, called in place of [`Self::body`]. `body` names it on one line.
    fn poll(&mut self, poll: &PollRow, body: &str);
    /// The planned call, called in place of [`Self::body`]. `body` names it on one line.
    fn planned_call(&mut self, call: &PlannedCallRow, body: &str);
    fn reactions(&mut self, chips: &[ReactionChip]);
    fn thread(&mut self, link: &ThreadLink);
    /// Where an own message in flight stands. A GUI shows why one was not sent, with Retry and
    /// Delete, and Cancel for one that has a `cancel` to give to
    /// [`TimelineApi::delete_unsent`](crate::timeline::TimelineApi::delete_unsent).
    fn status(&mut self, status: &SendStatus, cancel: Option<&UnsentId>);
    /// The sender changed the text after sending it.
    fn edited(&mut self);
    /// The call on this line did not take place: offer to call now.
    fn call_back(&mut self, call: CallBack);
    fn actions(&mut self, actions: RowActions<'_>);
}

impl TimelineRow {
    /// Hand each piece of this row that is present to `parts`.
    pub fn draw(&self, parts: &mut impl RowParts) {
        let Self {
            id,
            event_id,
            sender,
            sender_id,
            avatar,
            time,
            body,
            status,
            cancel,
            day,
            thread,
            quote,
            quoted,
            reactions,
            edited,
            edit,
            redact,
            acts,
            attachment,
            poll,
            planned_call,
            kind,
            mentions_me,
            mentions,
            links,
            formatted,
            trust,
            readers,
            // How the row lies among the others, which a GUI that groups them asks for itself.
            continues: _,
        } = self;
        parts.row(id, *kind);
        if let Some(day) = day {
            parts.day(day);
        }
        if let Some(avatar) = avatar {
            parts.avatar(avatar);
        }
        parts.header(sender, sender_id, time);
        if let Some(issue) = trust {
            parts.trust(*issue);
        }
        if let Some(readers) = readers {
            parts.readers(readers);
        }
        if let Some(quote) = quote {
            parts.quote(quote, quoted.as_ref());
        }
        match (attachment, poll, formatted) {
            _ if planned_call.is_some() => {}
            (Some(Attachment::Sticker { .. }), ..) => {}
            (_, Some(poll), _) => parts.poll(poll, body),
            (_, None, Some(formatted)) => {
                parts.formatted(formatted, body, links, *mentions_me);
            }
            (_, None, None) => parts.body(body, mentions, links, *mentions_me),
        }
        if let Some(call) = planned_call {
            parts.planned_call(call, body);
        }
        if let Some(attachment) = attachment {
            parts.attachment(attachment);
        }
        if !reactions.is_empty() {
            parts.reactions(reactions);
        }
        if let Some(thread) = thread {
            parts.thread(thread);
        }
        if let Some(status) = status {
            parts.status(status, cancel.as_ref());
        }
        if *edited {
            parts.edited();
        }
        if let Some(call) = acts.call_back {
            parts.call_back(call);
        }
        parts.actions(RowActions {
            event_id: event_id.as_ref(),
            edit: edit.as_ref(),
            redact: redact.as_ref(),
            acts: *acts,
        });
    }
}

/// Every piece of a [`RoomRow`]. No method has a default: a GUI draws each or says why not.
pub trait RoomRowParts {
    /// First call: which room this is.
    fn room(&mut self, id: &RoomId, kind: &RoomKind, membership: Membership);
    fn name(&mut self, name: &str);
    /// The room's picture, by `mxc://` URI. Not called when the room has none.
    fn avatar(&mut self, uri: &str);
    /// Something is new in the room. Not called when nothing is; `mentions` counts the
    /// messages that mention this user.
    fn unread(&mut self, badge: UnreadBadge, mentions: u32);
    /// The people in the room's call. Not called when no call is going.
    fn call(&mut self, people: &[CallPerson]);
    /// A call rang here and was not taken. Not called when none was missed.
    fn missed_call(&mut self);
    /// The room is a favourite or low priority. Not called when it is neither.
    fn tag(&mut self, tag: RoomTag);
    /// What the user may do to the room.
    fn capabilities(&mut self, moderate: Option<&CanModerate>, edit_room: Option<&CanEditRoom>);
}

impl RoomRow {
    /// Hand each piece of this row that is present to `parts`. `public` is not handed over: it decides
    /// which pictures are covered and is not drawn.
    pub fn draw(&self, parts: &mut impl RoomRowParts) {
        let Self {
            id,
            name,
            membership,
            kind,
            unread,
            mentions,
            // The unread dot says it; the room itself says how many.
            unread_threads: _,
            tag,
            // Only the menu says it; the row looks the same.
            archived: _,
            // The heading over the row says it.
            own_section: _,
            // The list is already in that order.
            place: _,
            // The rail is in that order.
            space_order: _,
            // The line over the open room's chat says it.
            topic: _,
            avatar,
            call,
            // Joining goes by it; the row looks the same.
            call_kind: _,
            missed_call,
            // Lists leave such a room out, so no row is drawn for it.
            replaced: _,
            moderate,
            edit_room,
            public: _,
        } = self;
        parts.room(id, kind, *membership);
        parts.name(name);
        if let Some(avatar) = avatar {
            parts.avatar(avatar);
        }
        if *unread != UnreadBadge::None || *mentions > 0 {
            parts.unread(*unread, *mentions);
        }
        if !call.is_empty() {
            parts.call(call);
        }
        if *missed_call {
            parts.missed_call();
        }
        if *tag != RoomTag::None {
            parts.tag(*tag);
        }
        parts.capabilities(moderate.as_ref(), edit_room.as_ref());
    }
}

/// What a call tile shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileKind {
    /// A person's camera, or the picture a tile with no camera still has.
    Camera,
    /// A shared screen.
    Screen,
    /// A person with no camera on: a card with their picture and name.
    Avatar,
}

/// One call tile, ready to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is an independent part of one tile's look"
)]
pub struct TileVm {
    pub user: UserId,
    /// What the name pill says; the caller has already chosen the person's name.
    pub name: Arc<str>,
    pub kind: TileKind,
    /// The person is speaking now.
    pub speaking: bool,
    pub microphone_muted: bool,
    /// The person hears nobody. Their microphone is off with it.
    pub deafened: bool,
    /// The person sends music (the Music and teaching profile), so others hear it unfiltered.
    pub music: bool,
    /// What is known about the person and their device, once it was looked up.
    pub trust: Option<CallTrust>,
    /// How the person's connection to the call holds up.
    pub connection: LinkQuality,
    /// Why the tile cannot show its media, when it cannot.
    pub unsupported: Option<Arc<str>>,
    /// The person's tracks that are paused, for the tile to say so and offer a retry.
    pub paused: Arc<[PausedVm]>,
    /// The person's hand is up: their place in line, from 1.
    pub hand: Option<usize>,
    /// The emoji they sent, while it shows.
    pub reaction: Option<Arc<str>>,
}

/// Every piece of a [`TileVm`]. No method has a default: a GUI draws each or says why not.
pub trait TileParts {
    /// First call: whose tile this is and what it shows.
    fn tile(&mut self, user: &UserId, kind: TileKind);
    /// The name pill.
    fn name(&mut self, name: &str);
    /// Not called unless the microphone is muted.
    fn mute_badge(&mut self);
    /// Not called unless the person is deafened; then in place of the mute badge.
    fn deafened_badge(&mut self);
    /// Not called unless the person sends music (spec 020 D6).
    fn music_badge(&mut self);
    /// Not called unless the person or their device needs a look: `badge` says why.
    fn trust_badge(&mut self, badge: &str);
    /// Not called unless the person's connection is poor or lost, which `connection` says.
    fn connection_badge(&mut self, connection: LinkQuality);
    /// Not called unless the person is speaking; the look of it is a setting.
    fn speaking(&mut self);
    /// Not called unless the tile is an avatar card.
    fn avatar_card(&mut self);
    /// The words that say why the media cannot be shown.
    fn unsupported(&mut self, notice: &str);
    /// Called for each of the person's tracks that is paused.
    fn paused(&mut self, paused: &PausedVm);
    /// Not called unless the person's hand is up; `place` is theirs in line, from 1.
    fn raised_hand(&mut self, place: usize);
    /// The emoji the person sent, while it shows.
    fn reaction(&mut self, emoji: &str);
}

impl TileVm {
    /// Hand each piece of this tile that is present to `parts`.
    pub fn draw(&self, parts: &mut impl TileParts) {
        let Self {
            user,
            name,
            kind,
            speaking,
            microphone_muted,
            deafened,
            music,
            trust,
            connection,
            unsupported,
            paused,
            hand,
            reaction,
        } = self;
        parts.tile(user, *kind);
        parts.name(name);
        if *deafened {
            parts.deafened_badge();
        } else if *microphone_muted {
            parts.mute_badge();
        }
        if *music {
            parts.music_badge();
        }
        if let Some(badge) = trust.and_then(CallTrust::badge) {
            parts.trust_badge(badge);
        }
        if *connection != LinkQuality::Fine {
            parts.connection_badge(*connection);
        }
        if *speaking {
            parts.speaking();
        }
        if *kind == TileKind::Avatar {
            parts.avatar_card();
        }
        if let Some(notice) = unsupported {
            parts.unsupported(notice);
        }
        for paused in paused.iter() {
            parts.paused(paused);
        }
        if let Some(place) = hand {
            parts.raised_hand(*place);
        }
        if let Some(emoji) = reaction {
            parts.reaction(emoji);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::calls::UnsupportedTrack;
    use crate::drafts::MentionTarget;
    use crate::ringing::CallKind;

    /// Records each call by name.
    #[derive(Default)]
    struct Calls(Vec<String>);

    impl RowParts for Calls {
        fn row(&mut self, id: &str, kind: RowKind) {
            self.0.push(format!("row {id} {kind:?}"));
        }
        fn day(&mut self, day: &str) {
            self.0.push(format!("day {day}"));
        }
        fn avatar(&mut self, key: &str) {
            self.0.push(format!("avatar {key}"));
        }
        fn header(&mut self, sender: &str, sender_id: &UserId, time: &str) {
            self.0.push(format!("header {sender} {sender_id} {time}"));
        }
        fn trust(&mut self, issue: TrustIssue) {
            self.0.push(format!("trust {}", issue.label()));
        }
        fn readers(&mut self, readers: &ReadersRow) {
            self.0.push(format!("readers {}", readers.label));
        }
        fn quote(&mut self, quote: &str, quoted: Option<&EventId>) {
            self.0.push(format!("quote {quote} {quoted:?}"));
        }
        fn body(
            &mut self,
            body: &str,
            mentions: &[MentionSpan],
            links: &[LinkSpan],
            mentions_me: bool,
        ) {
            let spans = |spans: Vec<(usize, usize)>| {
                spans
                    .iter()
                    .map(|(start, end)| format!("{start}..{end}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let pills = spans(mentions.iter().map(|m| (m.start, m.end)).collect());
            let links = spans(links.iter().map(|l| (l.start, l.end)).collect());
            self.0
                .push(format!("body {body} [{pills}] <{links}> {mentions_me}"));
        }
        fn formatted(
            &mut self,
            formatted: &FormattedBody,
            body: &str,
            _: &[LinkSpan],
            _: bool,
        ) {
            self.0
                .push(format!("formatted {} {body}", formatted.blocks.len()));
        }
        fn planned_call(&mut self, call: &PlannedCallRow, body: &str) {
            self.0.push(format!("planned call {body} {} {}", call.title, call.when));
        }

        fn poll(&mut self, poll: &PollRow, body: &str) {
            self.0.push(format!("poll {body} {} {}", poll.question, poll.standing));
        }
        fn attachment(&mut self, attachment: &Attachment) {
            let name = match attachment {
                Attachment::Image { name, .. }
                | Attachment::Sticker { name, .. }
                | Attachment::Audio { name, .. }
                | Attachment::Video { name, .. }
                | Attachment::Voice { name, .. }
                | Attachment::File { name, .. } => name,
            };
            self.0.push(format!("attachment {name}"));
        }
        fn reactions(&mut self, chips: &[ReactionChip]) {
            self.0.push(format!("reactions {}", chips.len()));
        }
        fn thread(&mut self, link: &ThreadLink) {
            self.0.push(format!("thread {}", link.label));
        }
        fn status(&mut self, status: &SendStatus, cancel: Option<&UnsentId>) {
            let cancel = cancel.map(|message| format!(" cancel {message}"));
            self.0
                .push(format!("status {}{}", status.label(), cancel.unwrap_or_default()));
        }
        fn edited(&mut self) {
            self.0.push("edited".to_owned());
        }
        fn call_back(&mut self, call: CallBack) {
            self.0.push(format!("call back {:?}: {}", call.kind, call.label()));
        }
        fn actions(&mut self, actions: RowActions<'_>) {
            self.0.push(format!(
                "actions event={} edit={} redact={} forward={} report={}",
                actions.event_id.is_some(),
                actions.edit.is_some(),
                actions.redact.is_some(),
                actions.acts.forward,
                actions.acts.report
            ));
        }
    }

    fn plain() -> TimelineRow {
        TimelineRow {
            id: Arc::from("a"),
            event_id: None,
            sender: Arc::from("Alice"),
            sender_id: UserId::new("@alice:example.org"),
            avatar: None,
            time: Arc::from("09:30"),
            body: Arc::from("hello"),
            status: None,
            cancel: None,
            day: None,
            thread: None,
            quote: None,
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

    fn calls(row: &TimelineRow) -> Vec<String> {
        let mut calls = Calls::default();
        row.draw(&mut calls);
        calls.0
    }

    #[test]
    fn a_plain_row_draws_only_what_it_has() {
        assert_eq!(
            calls(&plain()),
            [
                "row a Message",
                "header Alice @alice:example.org 09:30",
                "body hello [] <> false",
                "actions event=false edit=false redact=false forward=false report=false",
            ]
        );
    }

    #[test]
    fn a_full_row_draws_every_part() {
        let row = TimelineRow {
            event_id: Some(EventId::new("$e:example.org")),
            avatar: Some(Arc::from("mxc://example.org/alice")),
            status: Some(SendStatus::Sending),
            cancel: Some(UnsentId::new("t1")),
            day: Some(Arc::from("Tuesday")),
            thread: Some(ThreadLink {
                root: EventId::new("$r:example.org"),
                label: Arc::from("2 replies"),
            }),
            quote: Some(Arc::from("Bob: lunch?")),
            quoted: Some(EventId::new("$asked")),
            reactions: Arc::from([ReactionChip {
                key: Arc::from("+"),
                label: Arc::from("plus 1"),
                mine: true,
                who: Arc::from("You reacted with +"),
            }]),
            edited: true,
            edit: Some(CanEdit::granted()),
            redact: Some(CanRedact::granted()),
            acts: MessageActs {
                forward: true,
                call_back: Some(CallBack {
                    kind: CallKind::Voice,
                    again: false,
                }),
                unlock: None,
                uncover: false,
                report: true,
            },
            attachment: Some(Attachment::File {
                name: Arc::from("a.txt"),
                caption: None,
                size: None,
                key: Arc::from("k"),
            }),
            poll: None,
            planned_call: None,
            mentions_me: true,
            mentions: Arc::from([MentionSpan {
                start: 0,
                end: 5,
                target: MentionTarget::Room,
            }]),
            links: Arc::from([LinkSpan {
                start: 6,
                end: 9,
                href: Arc::from("https://a.b"),
                name: None,
            }]),
            trust: Some(TrustIssue::UnsignedDevice),
            ..plain()
        };
        assert_eq!(
            calls(&row),
            [
                "row a Message",
                "day Tuesday",
                "avatar mxc://example.org/alice",
                "header Alice @alice:example.org 09:30",
                "trust Unverified device",
                "quote Bob: lunch? Some(EventId($asked))",
                "body hello [0..5] <6..9> true",
                "attachment a.txt",
                "reactions 1",
                "thread 2 replies",
                "status sending cancel t1",
                "edited",
                "call back Voice: Call back",
                "actions event=true edit=true redact=true forward=true report=true",
            ]
        );
    }

    /// Records each call by name.
    #[derive(Default)]
    struct RoomCalls(Vec<String>);

    impl RoomRowParts for RoomCalls {
        fn room(&mut self, id: &RoomId, kind: &RoomKind, membership: Membership) {
            self.0
                .push(format!("room {} {kind:?} {membership:?}", id.as_str()));
        }
        fn name(&mut self, name: &str) {
            self.0.push(format!("name {name}"));
        }
        fn avatar(&mut self, uri: &str) {
            self.0.push(format!("avatar {uri}"));
        }
        fn unread(&mut self, badge: UnreadBadge, mentions: u32) {
            self.0.push(format!("unread {badge:?} {mentions}"));
        }
        fn call(&mut self, people: &[CallPerson]) {
            self.0.push(format!("call {}", people.len()));
        }
        fn missed_call(&mut self) {
            self.0.push("missed_call".to_owned());
        }
        fn tag(&mut self, tag: RoomTag) {
            self.0.push(format!("tag {tag:?}"));
        }
        fn capabilities(
            &mut self,
            moderate: Option<&CanModerate>,
            edit_room: Option<&CanEditRoom>,
        ) {
            self.0.push(format!(
                "capabilities moderate={} edit_room={}",
                moderate.is_some(),
                edit_room.is_some()
            ));
        }
    }

    fn room_calls(row: &RoomRow) -> Vec<String> {
        let mut calls = RoomCalls::default();
        row.draw(&mut calls);
        calls.0
    }

    #[test]
    fn a_plain_room_draws_only_what_it_has() {
        let row = RoomRow::new(RoomId::new("!a:example.org"), "General");
        assert_eq!(
            room_calls(&row),
            [
                "room !a:example.org Room Joined",
                "name General",
                "capabilities moderate=false edit_room=false",
            ]
        );
    }

    #[test]
    fn a_busy_room_draws_every_part() {
        let row = RoomRow {
            unread: UnreadBadge::Count(3),
            mentions: 1,
            avatar: Some(Arc::from("mxc://example.org/a")),
            call: Arc::from([CallPerson {
                user: UserId::new("@alice:example.org"),
                name: Arc::from("Alice"),
                avatar: None,
            }]),
            missed_call: true,
            tag: RoomTag::Favourite,
            moderate: Some(CanModerate::granted()),
            edit_room: Some(CanEditRoom::granted()),
            ..RoomRow::new(RoomId::new("!a:example.org"), "General")
        };
        assert_eq!(
            room_calls(&row),
            [
                "room !a:example.org Room Joined",
                "name General",
                "avatar mxc://example.org/a",
                "unread Count(3) 1",
                "call 1",
                "missed_call",
                "tag Favourite",
                "capabilities moderate=true edit_room=true",
            ]
        );
    }

    #[test]
    fn a_mention_alone_draws_the_unread_part() {
        let row = RoomRow {
            mentions: 2,
            ..RoomRow::new(RoomId::new("!a:example.org"), "General")
        };
        assert!(room_calls(&row).contains(&"unread None 2".to_owned()));
    }

    #[derive(Default)]
    struct TileCalls(Vec<String>);

    impl TileParts for TileCalls {
        fn tile(&mut self, user: &UserId, kind: TileKind) {
            self.0.push(format!("tile {} {kind:?}", user.as_str()));
        }
        fn name(&mut self, name: &str) {
            self.0.push(format!("name {name}"));
        }
        fn mute_badge(&mut self) {
            self.0.push("mute_badge".to_owned());
        }
        fn deafened_badge(&mut self) {
            self.0.push("deafened_badge".to_owned());
        }
        fn music_badge(&mut self) {
            self.0.push("music_badge".to_owned());
        }
        fn trust_badge(&mut self, badge: &str) {
            self.0.push(format!("trust_badge {badge}"));
        }
        fn connection_badge(&mut self, connection: LinkQuality) {
            self.0.push(format!("connection_badge {connection:?}"));
        }
        fn speaking(&mut self) {
            self.0.push("speaking".to_owned());
        }
        fn avatar_card(&mut self) {
            self.0.push("avatar_card".to_owned());
        }
        fn unsupported(&mut self, notice: &str) {
            self.0.push(format!("unsupported {notice}"));
        }
        fn paused(&mut self, paused: &PausedVm) {
            self.0.push(format!("paused {}", paused.notice));
        }
        fn raised_hand(&mut self, place: usize) {
            self.0.push(format!("raised_hand {place}"));
        }
        fn reaction(&mut self, emoji: &str) {
            self.0.push(format!("reaction {emoji}"));
        }
    }

    fn tile(kind: TileKind) -> TileVm {
        TileVm {
            user: UserId::new("@alice:example.org"),
            name: Arc::from("Alice"),
            kind,
            speaking: false,
            microphone_muted: false,
            deafened: false,
            music: false,
            trust: None,
            connection: LinkQuality::Fine,
            unsupported: None,
            paused: Arc::default(),
            hand: None,
            reaction: None,
        }
    }

    fn tile_calls(tile: &TileVm) -> Vec<String> {
        let mut calls = TileCalls::default();
        tile.draw(&mut calls);
        calls.0
    }

    #[test]
    fn a_quiet_camera_tile_draws_its_name_only() {
        assert_eq!(
            tile_calls(&tile(TileKind::Camera)),
            ["tile @alice:example.org Camera", "name Alice"]
        );
    }

    #[test]
    fn being_deafened_is_said_in_place_of_being_muted() {
        let deafened = TileVm {
            microphone_muted: true,
            deafened: true,
            ..tile(TileKind::Camera)
        };
        let drawn = tile_calls(&deafened);
        assert!(drawn.contains(&"deafened_badge".to_owned()));
        assert!(!drawn.contains(&"mute_badge".to_owned()));
    }

    #[test]
    fn a_full_avatar_tile_draws_every_part() {
        let full = TileVm {
            speaking: true,
            microphone_muted: true,
            music: true,
            trust: Some(CallTrust::UnsignedDevice),
            connection: LinkQuality::Poor,
            unsupported: Some(Arc::from("This video cannot be shown")),
            paused: Arc::from([PausedVm {
                user: UserId::new("@alice:example.org"),
                track: UnsupportedTrack::Camera,
                notice: Arc::from("Paused"),
                can_retry: true,
            }]),
            hand: Some(2),
            reaction: Some(Arc::from("\u{1f389}")),
            ..tile(TileKind::Avatar)
        };
        assert_eq!(
            tile_calls(&full),
            [
                "tile @alice:example.org Avatar",
                "name Alice",
                "mute_badge",
                "music_badge",
                "trust_badge Unverified device",
                "connection_badge Poor",
                "speaking",
                "avatar_card",
                "unsupported This video cannot be shown",
                "paused Paused",
                "raised_hand 2",
                "reaction \u{1f389}",
            ]
        );
    }
}
