//! The open room's timeline as plain, ready-to-draw rows: formatted times and days, display
//! names, one sentence per room change. No GUI toolkit in here, so every GUI shows the same
//! words.

use std::collections::HashMap;
use std::sync::Arc;

use photon_client::{
    CallIntent, Decryption, EventItem, EventRef, HistoryVisibility, ItemBody, ItemContent,
    JoinRule, MemberChange, Mention, MentionTarget, NameChange, Reaction, ReplyQuote, RoomChange,
    SendFailure, SendState, Sender, ThreadMessage, TimelineItem, Trust, TrustDoubt,
    ListDiff, ListDiffError, apply_diffs,
};
use photon_api::capabilities::{CanEdit, CanRedact};
use photon_api::{EventId, UnsentId, UserId};
use photon_api::drafts::{self, MentionSpan};
use photon_api::formatted::FormattedBody;
use photon_api::links::LinkSpan;
use photon_api::planned_calls::PlannedCallRow;
use photon_api::polls::PollRow;
use photon_api::timeline::{
    Attachment, MessageActs, NotSentReason, NoticeFold, ReactionChip, RowKind, SendStatus,
    ThreadLink, TimelineRow, TrustIssue, Unsent,
};
use photon_api::voice_messages::Loudness;
use photon_text::tr;
use photon_text::trn;
use crate::hidden_words::Covers;
use crate::hidden_words::Words;
use crate::link_names::LinkNames;
use crate::local_time::Clock;

/// How many replies a thread has, in words.
#[must_use]
pub fn replies_label(count: u32) -> String {
    trn!(count, "1 reply", "{n} replies")
}

fn sender_name(event: &EventItem) -> String {
    display_name(&event.sender)
}

fn display_name(sender: &Sender) -> String {
    sender
        .display_name
        .clone()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| sender.user_id.clone())
}

/// The real timeline sets a send state only on this account's own events.
fn is_editable(event: &EventItem) -> bool {
    event.send_state.is_some()
        && remote_id(event).is_some()
        && matches!(event.content, ItemContent::Text { .. })
        && !matches!(event.decryption, Decryption::UnableToDecrypt { .. })
}

/// Own events, as for [`is_editable`], and other people's too when `redact_others`; pictures
/// and files count, deleted ones do not.
fn is_deletable(event: &EventItem, redact_others: bool) -> bool {
    (event.send_state.is_some() || redact_others)
        && remote_id(event).is_some()
        && !is_redacted(event)
}

fn is_redacted(event: &EventItem) -> bool {
    is_deleted(&event.content)
}

/// Whether `content` is what is left of a deleted message.
#[must_use]
pub fn is_deleted(content: &ItemContent) -> bool {
    matches!(content, ItemContent::Unsupported { event_type } if event_type == "redacted")
}

/// Who wrote `message`, and what it says.
#[must_use]
pub fn said(message: &ThreadMessage) -> (String, String) {
    let sender = display_name(&message.sender);
    let text = if let Decryption::UnableToDecrypt { reason } = message.decryption {
        crate::unreadable::words(reason).to_owned()
    } else {
        content_text(&message.content, &sender)
    };
    (sender, text)
}

/// A message the server has, that this account can read and that is not deleted. A poll stays
/// where its votes are, and a planned call where its answers are.
fn is_forwardable(event: &EventItem) -> bool {
    remote_id(event).is_some()
        && !matches!(event.decryption, Decryption::UnableToDecrypt { .. })
        && !matches!(
            event.content,
            ItemContent::PlannedCall(_) | ItemContent::Poll(_) | ItemContent::Unsupported { .. }
        )
}

/// Someone else's message that is still there. One that cannot be read may be reported too.
fn is_reportable(event: &EventItem) -> bool {
    event.send_state.is_none() && remote_id(event).is_some() && !is_redacted(event)
}

fn body_text(event: &EventItem, sender: &str) -> String {
    if let Decryption::UnableToDecrypt { reason } = event.decryption {
        return crate::unreadable::words(reason).to_owned();
    }
    content_text(&event.content, sender)
}

/// What `content`, which `sender` sent, says in words.
#[must_use]
pub fn content_text(content: &ItemContent, sender: &str) -> String {
    match content {
        ItemContent::Text { body } | ItemContent::Notice { body } => body.clone(),
        ItemContent::Emote { body } => format!("* {sender} {body}"),
        ItemContent::Image { body, .. } => tr!("Image: {body}", body = body),
        ItemContent::File {
            name,
            caption: Some(caption),
            ..
        }
        | ItemContent::Audio {
            name,
            caption: Some(caption),
            ..
        }
        | ItemContent::Video {
            name,
            caption: Some(caption),
            ..
        } => format!("{name}: {caption}"),
        ItemContent::Sticker { body, .. } => tr!("Sticker: {body}", body = body),
        ItemContent::Voice { .. } => tr!("Voice message").to_owned(),
        ItemContent::Audio { name, .. } => tr!("Audio: {name}", name = name),
        ItemContent::Video { name, .. } => tr!("Video: {name}", name = name),
        ItemContent::File { name, .. } => tr!("File: {name}", name = name),
        ItemContent::Poll(poll) => crate::polls::poll_text(poll),
        ItemContent::PlannedCall(plan) => {
            tr!(
                "Planned call: {title}",
                title = crate::planned_calls::title(&plan.title)
            )
        }
        ItemContent::Unsupported { event_type } if event_type == "redacted" => {
            tr!("Message deleted.").to_owned()
        }
        ItemContent::CallNotice { intent, .. } => call_text(*intent, sender),
        ItemContent::Member {
            user_id,
            name,
            change,
        } => {
            let whose = name
                .as_deref()
                .filter(|name| !name.is_empty())
                .unwrap_or(user_id);
            member_text(change, sender, whose, user_id).unwrap_or_default()
        }
        ItemContent::Room { change } => room_text(change, sender),
        ItemContent::Unsupported { event_type } => unsupported_text(event_type, sender),
    }
}

/// What is said of an event this client cannot show: what it is when known, otherwise a
/// quiet line. The event type goes nowhere near the reader.
fn unsupported_text(event_type: &str, sender: &str) -> String {
    known_text(event_type, sender)
        .unwrap_or_else(|| tr!("{sender} sent something Photon can't show yet", sender = sender))
}

/// What an event this client cannot show is, when it knows that much.
fn known_text(event_type: &str, sender: &str) -> Option<String> {
    match event_type {
        "m.beacon_info" => Some(tr!("{sender} shared their live location", sender = sender)),
        "m.call.invite" => Some(tr!("{sender} called", sender = sender)),
        _ => None,
    }
}

/// The end of an upgraded room's notice, which links to the room that took its place.
const OPEN_NEW_ROOM: &str = "Open the new room";
/// The end of the first notice in a room that replaced another, which links to that one.
const OPEN_OLD_ROOM: &str = "See older messages";

/// The largest video or song that plays, in bytes: all of it is in memory while it does.
const LARGEST_CLIP: u64 = 200 * 1024 * 1024;

/// How much of a new topic its notice quotes, in characters.
const TOPIC_CHARS: usize = 80;

/// A room change as a sentence, said of `actor`.
fn room_text(change: &RoomChange, actor: &str) -> String {
    match change {
        RoomChange::Created { from: None } => tr!("{actor} created the room", actor = actor),
        RoomChange::Created { from: Some(_) } => {
            format!(
                "{} {}",
                tr!("{actor} created the room.", actor = actor),
                tr(OPEN_OLD_ROOM)
            )
        }
        RoomChange::Name(Some(name)) => tr!("{actor} changed the room name to {name}", actor = actor, name = name),
        RoomChange::Name(None) => tr!("{actor} removed the room name", actor = actor),
        RoomChange::Topic(Some(topic)) => tr!(
            "{actor} changed the topic to \"{topic}\"",
            actor = actor,
            topic = preview(topic, TOPIC_CHARS)
        ),
        RoomChange::Topic(None) => tr!("{actor} removed the topic", actor = actor),
        RoomChange::Avatar { set: true } => tr!("{actor} changed the room picture", actor = actor),
        RoomChange::Avatar { set: false } => tr!("{actor} removed the room picture", actor = actor),
        RoomChange::Encryption => tr!("{actor} turned on end-to-end encryption", actor = actor),
        RoomChange::JoinRule(rule) => match rule {
            JoinRule::Public => tr!("{actor} made the room public", actor = actor),
            JoinRule::Invite => tr!("{actor} made the room invite only", actor = actor),
            JoinRule::Knock => tr!("{actor} let people ask to join", actor = actor),
            JoinRule::Restricted => tr!("{actor} let members of a space join", actor = actor),
            JoinRule::Other => tr!("{actor} changed who can join", actor = actor),
        },
        RoomChange::GuestAccess { allowed: true } => tr!("{actor} let guests join", actor = actor),
        RoomChange::GuestAccess { allowed: false } => tr!("{actor} stopped guests joining", actor = actor),
        RoomChange::HistoryVisibility(visibility) => {
            let who = match visibility {
                HistoryVisibility::Shared => tr!("all members"),
                HistoryVisibility::Invited => tr!("members from when they were invited"),
                HistoryVisibility::Joined => tr!("members from when they joined"),
                HistoryVisibility::WorldReadable => tr!("anyone"),
                HistoryVisibility::Other => return tr!("{actor} changed who can read history", actor = actor),
            };
            tr!("{actor} made history visible to {who}", actor = actor, who = who)
        }
        RoomChange::PowerLevels => tr!("{actor} changed the permissions", actor = actor),
        RoomChange::PinnedEvents => tr!("{actor} changed the pinned messages", actor = actor),
        RoomChange::Address(Some(address)) => {
            tr!("{actor} set the room address to {address}", actor = actor, address = address)
        }
        RoomChange::Address(None) => tr!("{actor} removed the room address", actor = actor),
        RoomChange::ServerAcl => tr!("{actor} changed which servers can take part", actor = actor),
        RoomChange::Upgraded { to: None } => tr!("{actor} upgraded this room", actor = actor),
        RoomChange::Upgraded { to: Some(_) } => {
            format!(
                "{} {}",
                tr!("{actor} upgraded this room.", actor = actor),
                tr(OPEN_NEW_ROOM)
            )
        }
        RoomChange::SpaceChild => tr!("{actor} changed the rooms in this space", actor = actor),
        RoomChange::SpaceParent => tr!("{actor} changed the space this room is in", actor = actor),
        RoomChange::ThirdPartyInvite => tr!("{actor} sent an invite", actor = actor),
        RoomChange::PolicyRule => tr!("{actor} changed a moderation rule", actor = actor),
        RoomChange::Other { .. } => tr!("{actor} changed the room settings", actor = actor),
    }
}

/// "Alison started a video call".
fn call_text(intent: CallIntent, sender: &str) -> String {
    match intent {
        CallIntent::Video => tr!("{sender} started a video call", sender = sender),
        CallIntent::Audio => tr!("{sender} started a voice call", sender = sender),
        CallIntent::Unspecified => tr!("{sender} started a call", sender = sender),
    }
}

/// A membership change as a sentence: `actor` is who sent the event, `whose` the name of the
/// member it is about. `None` when there is nothing to say.
fn member_text(change: &MemberChange, actor: &str, whose: &str, user_id: &str) -> Option<String> {
    Some(match change {
        MemberChange::Joined | MemberChange::InviteAccepted => tr!("{whose} joined", whose = whose),
        MemberChange::Left => tr!("{whose} left", whose = whose),
        MemberChange::Invited => tr!("{actor} invited {whose}", actor = actor, whose = whose),
        MemberChange::InviteRejected => tr!("{whose} declined the invite", whose = whose),
        MemberChange::InviteRevoked => tr!("{actor} withdrew {whose}'s invite", actor = actor, whose = whose),
        MemberChange::Kicked => tr!("{actor} removed {whose}", actor = actor, whose = whose),
        MemberChange::Banned => tr!("{actor} banned {whose}", actor = actor, whose = whose),
        MemberChange::Unbanned => tr!("{actor} unbanned {whose}", actor = actor, whose = whose),
        MemberChange::Knocked => tr!("{whose} asked to join", whose = whose),
        MemberChange::KnockAccepted => tr!("{actor} let {whose} in", actor = actor, whose = whose),
        MemberChange::KnockRetracted => tr!("{whose} no longer asks to join", whose = whose),
        MemberChange::KnockDenied => tr!("{actor} turned down {whose}'s request to join", actor = actor, whose = whose),
        MemberChange::Profile { name, avatar } => {
            profile_text(name.as_ref(), *avatar, whose, user_id)?
        }
        MemberChange::Other => return None,
    })
}

/// "Ali changed their name to Alison", named as they were before the change.
fn profile_text(
    name: Option<&NameChange>,
    avatar: bool,
    whose: &str,
    user_id: &str,
) -> Option<String> {
    let picture = if avatar { tr!(" and their picture") } else { "" };
    let named = |name: &Option<String>| name.clone().filter(|name| !name.is_empty());
    match name.map(|name| (named(&name.old), named(&name.new))) {
        Some((Some(old), Some(new))) => Some(tr!("{old} changed their name to {new}{picture}", old = old, new = new, picture = picture)),
        Some((None, Some(new))) => Some(tr!("{user_id} set their name to {new}{picture}", user_id = user_id, new = new, picture = picture)),
        Some((Some(old), None)) => Some(tr!("{old} removed their name{picture}", old = old, picture = picture)),
        Some((None, None)) | None => avatar.then(|| tr!("{whose} changed their picture", whose = whose)),
    }
}

fn row_kind(event: &EventItem) -> RowKind {
    if matches!(event.decryption, Decryption::UnableToDecrypt { .. }) {
        return RowKind::Message;
    }
    match &event.content {
        _ if is_redacted(event) => RowKind::Deleted,
        ItemContent::Room {
            change: RoomChange::Created { .. },
        } => RowKind::Created,
        ItemContent::Member { .. } | ItemContent::Room { .. } | ItemContent::Unsupported { .. } => {
            RowKind::State
        }
        ItemContent::CallNotice { .. } => RowKind::Call,
        _ => RowKind::Message,
    }
}

/// Changes nobody needs to read: a repeated join, a profile event that changed nothing.
const fn says_nothing(event: &EventItem) -> bool {
    matches!(
        &event.content,
        ItemContent::Member {
            change: MemberChange::Other,
            ..
        } | ItemContent::Member {
            change: MemberChange::Profile {
                name: None,
                avatar: false
            },
            ..
        }
    )
}

/// The lines in a room that the user chose not to see.
#[allow(clippy::struct_excessive_bools, reason = "each is its own switch on the page")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HiddenNotices {
    /// Deleted messages, but for one whose thread is still there to open.
    pub deleted: bool,
    /// People joining and leaving by themselves. Invites, removals and bans still show: they
    /// are someone's doing.
    pub joins: bool,
    /// People changing their name or picture.
    pub profiles: bool,
    /// Events of a kind Photon does not know.
    pub unknown: bool,
}

impl HiddenNotices {
    fn hides(self, event: &EventItem) -> bool {
        match &event.content {
            ItemContent::Member { change, .. } => match change {
                MemberChange::Joined | MemberChange::InviteAccepted | MemberChange::Left => {
                    self.joins
                }
                MemberChange::Profile { .. } => self.profiles,
                _ => false,
            },
            ItemContent::Unsupported { .. } if is_redacted(event) => {
                self.deleted && event.thread_replies == 0
            }
            ItemContent::Unsupported { event_type } => {
                self.unknown
                    && !matches!(event.decryption, Decryption::UnableToDecrypt { .. })
                    && known_text(event_type, "").is_none()
            }
            _ => false,
        }
    }
}

/// How much of a quoted message a reply shows, in characters.
const QUOTE_CHARS: usize = 80;

/// One line of `text` at most `max` characters long, ending in "..." when cut.
#[must_use]
pub fn preview(text: &str, max: usize) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    let cut = text.lines().nth(1).is_some() || line.chars().count() > max;
    if cut {
        let kept: String = line.chars().take(max).collect();
        format!("{}...", kept.trim_end())
    } else {
        line.to_owned()
    }
}

/// What a reply shows of the message it answers: "Alice: lunch?", or that it is not loaded.
#[must_use]
pub fn quote_text(quote: &ReplyQuote) -> String {
    quote.quoted.as_ref().map_or_else(
        || tr!("A message that is not loaded").to_owned(),
        |quoted| {
            let name = display_name(&quoted.sender);
            let said = content_text(&quoted.content, &name);
            let said = preview(&said, QUOTE_CHARS);
            // The message has its own mark, but may be far above.
            match doubt_about(&quoted.decryption).filter(|_| !is_deleted(&quoted.content)) {
                Some(TrustIssue::NotEncrypted) => tr!("(not encrypted) {name}: {said}", name = name, said = said),
                Some(TrustIssue::WrongSender) => tr!("(perhaps not from) {name}: {said}", name = name, said = said),
                _ => format!("{name}: {said}"),
            }
        },
    )
}

fn remote_id(event: &EventItem) -> Option<&str> {
    match &event.event_ref {
        EventRef::Remote { event_id } => Some(event_id),
        EventRef::LocalEcho { .. } => None,
    }
}

fn thread_link(event: &EventItem) -> Option<ThreadLink> {
    let EventRef::Remote { event_id } = &event.event_ref else {
        return None;
    };
    // A room can show the replies in its threads too: each leads to its thread.
    if let Some(root) = &event.thread_root {
        return Some(ThreadLink {
            root: EventId::new(root.as_str()),
            label: tr!("In a thread").into(),
        });
    }
    (event.thread_replies > 0).then(|| ThreadLink {
        root: EventId::new(event_id.as_str()),
        label: replies_label(event.thread_replies).into(),
    })
}

/// What calls `event` off while it is on its way.
fn cancel(event: &EventItem) -> Option<UnsentId> {
    match (event.send_state.as_ref()?, &event.event_ref) {
        (SendState::Sending, EventRef::LocalEcho { transaction_id }) => {
            Some(UnsentId::new(transaction_id.as_str()))
        }
        _ => None,
    }
}

fn status(event: &EventItem) -> Option<SendStatus> {
    match (event.send_state.as_ref()?, &event.event_ref) {
        (SendState::Sending, _) => Some(SendStatus::Sending),
        (SendState::Uploading { percent }, _) => Some(SendStatus::Uploading(*percent)),
        (SendState::Failed { reason }, EventRef::LocalEcho { transaction_id }) => {
            Some(SendStatus::NotSent(Unsent {
                message: UnsentId::new(transaction_id.as_str()),
                reason: not_sent_reason(*reason),
            }))
        }
        // The server has an event with an id, so it was sent whatever its last state said.
        (SendState::Failed { .. }, EventRef::Remote { .. }) | (SendState::Sent, _) => None,
    }
}

const fn not_sent_reason(failure: SendFailure) -> NotSentReason {
    match failure {
        SendFailure::Unreachable => NotSentReason::Unreachable,
        SendFailure::SignInExpired => NotSentReason::SignInExpired,
        SendFailure::Refused => NotSentReason::Refused,
        SendFailure::TooLarge => NotSentReason::TooLarge,
        SendFailure::UnverifiedDevices => NotSentReason::UnverifiedDevices,
        SendFailure::IdentityChanged => NotSentReason::IdentityChanged,
        SendFailure::VerifyThisDevice => NotSentReason::VerifyThisDevice,
        SendFailure::FileMissing => NotSentReason::FileMissing,
        SendFailure::Other => NotSentReason::Other,
    }
}

fn attachment(event: &EventItem) -> Option<Attachment> {
    if matches!(event.decryption, Decryption::UnableToDecrypt { .. }) {
        return None;
    }
    attachment_of(&event.content)
}

/// The picture or file `content` is, if it is one.
#[must_use]
pub fn attachment_of(content: &ItemContent) -> Option<Attachment> {
    match content {
        ItemContent::Image {
            body,
            media,
            width,
            height,
            moves,
        } => Some(Attachment::Image {
            name: body.as_str().into(),
            key: media.key().into(),
            width: *width,
            height: *height,
            moves: *moves,
        }),
        ItemContent::Sticker { body, media, moves } => Some(Attachment::Sticker {
            name: body.as_str().into(),
            key: media.key().into(),
            moves: *moves,
        }),
        ItemContent::Voice {
            name,
            size,
            media,
            length,
            loudness,
        } => Some(Attachment::Voice {
            name: name.as_str().into(),
            size: *size,
            key: media.key().into(),
            length: *length,
            loudness: loudness.iter().copied().map(Loudness::new).collect(),
        }),
        ItemContent::Video {
            name,
            caption,
            size,
            media,
            width,
            height,
            length,
        } if size.is_none_or(|size| size <= LARGEST_CLIP) => Some(Attachment::Video {
            name: name.as_str().into(),
            size: *size,
            key: media.key().into(),
            caption: caption.as_deref().map(Into::into),
            width: *width,
            height: *height,
            length: *length,
            pictured: media.has_thumbnail(),
        }),
        ItemContent::Audio {
            name,
            caption,
            size,
            media,
            length,
        } if size.is_none_or(|size| size <= LARGEST_CLIP) => Some(Attachment::Audio {
            name: name.as_str().into(),
            size: *size,
            key: media.key().into(),
            caption: caption.as_deref().map(Into::into),
            length: *length,
        }),
        ItemContent::Video {
            name,
            caption,
            size,
            media,
            ..
        }
        | ItemContent::File {
            name,
            size,
            media,
            caption,
        } => Some(Attachment::File {
            name: name.as_str().into(),
            size: *size,
            key: media.key().into(),
            caption: caption.as_deref().map(Arc::from),
        }),
        _ => None,
    }
}

fn poll(event: &EventItem) -> Option<PollRow> {
    let ItemContent::Poll(poll) = &event.content else {
        return None;
    };
    let own = event.send_state.is_some();
    Some(crate::polls::poll_row(poll, remote_id(event).is_some(), own))
}

fn planned_call(event: &EventItem, clock: &Clock) -> Option<PlannedCallRow> {
    let ItemContent::PlannedCall(plan) = &event.content else {
        return None;
    };
    Some(crate::planned_calls::planned_call_row(
        plan,
        &event.reactions,
        clock,
        crate::runtime::unix_now_ms(),
    ))
}

/// The chips of `event`. The card of a planned call shows the answers itself.
fn chips(event: &EventItem) -> Arc<[ReactionChip]> {
    let plan = matches!(event.content, ItemContent::PlannedCall(_));
    event
        .reactions
        .iter()
        .filter(|reaction| !(plan && crate::planned_calls::is_answer(&reaction.key)))
        .map(chip)
        .collect()
}

fn chip(reaction: &Reaction) -> ReactionChip {
    ReactionChip {
        key: reaction.key.as_str().into(),
        // Anyone may react with a text of any length, over any number of lines.
        label: format!(
            "{} {}",
            preview(&reaction.key, crate::emoji::TEXT_REACTION_CHARS),
            reaction.count
        )
        .into(),
        mine: reaction.mine,
        who: crate::reactors::who_reacted(reaction).into(),
    }
}

/// Call membership state: one event per device joining or leaving a call. The call bar shows
/// who is in a call; as messages they bury the conversation.
const CALL_MEMBER_TYPES: [&str; 4] = [
    "org.matrix.msc3401.call.member",
    "m.call.member",
    "org.matrix.msc4143.rtc.member",
    "m.rtc.member",
];

fn is_call_membership(event: &EventItem) -> bool {
    matches!(&event.content, ItemContent::Unsupported { event_type }
        if CALL_MEMBER_TYPES.contains(&event_type.as_str()))
}

/// Room state this client has no sentence for, such as call membership or another client's
/// own settings. Like other clients, it is not shown: a line saying only "changed the room
/// settings" tells the reader nothing.
const fn is_unknown_room_state(event: &EventItem) -> bool {
    matches!(
        &event.content,
        ItemContent::Room {
            change: RoomChange::Other { .. }
        }
    )
}

/// Call notices this close together from one sender are one call to the reader: Element Call
/// sends the current and the legacy notification together, and a rejoin sends another.
const SAME_CALL_MS: u64 = 2 * 60 * 1_000;

/// Messages one person sends no further apart than this go on from one another.
const GOES_ON_MS: u64 = 5 * 60 * 1_000;

/// The rows of `items`, in order, with times in UTC.
///
/// A date divider names the day on the row after it. The read marker, the start-of-room
/// marker and call membership changes are not shown. A call
/// notification straight after another from the same sender is the same call to the reader
/// (Element Call sends the current and the legacy event together) and is left out.
#[must_use]
pub fn rows(items: &[TimelineItem]) -> Vec<TimelineRow> {
    rows_for(items, false)
}

/// [`rows`] for a room where the account may delete other people's messages if
/// `redact_others`.
#[must_use]
pub fn rows_for(items: &[TimelineItem], redact_others: bool) -> Vec<TimelineRow> {
    let mut cache = RowCache::default();
    cache.set_redact_others(redact_others);
    rows_reusing(items, &mut cache)
}

/// A run of this many room notices or deleted messages, or more, folds into one summary line.
pub const FOLD_AT: usize = 3;

/// How many lines of a run its summary names before "and N more".
const SUMMARY_NAMES: usize = 2;

/// The runs of [`FOLD_AT`] or more room notices, or deleted messages, in `rows`, each with its
/// summary.
///
/// Room notices are membership, profile and room setup changes. A new day starts a new run. A call
/// notice ends one, and so does a notice with a link, or a deleted message with a thread, which
/// have something to press.
#[must_use]
pub fn folds(rows: &[TimelineRow]) -> Vec<NoticeFold> {
    let mut folds = Vec::new();
    let mut at = 0;
    while let Some(rest) = rows.get(at..).filter(|rest| !rest.is_empty()) {
        let deleted = rest.first().is_some_and(|row| row.kind == RowKind::Deleted);
        let folds_away = |row: &TimelineRow| {
            if deleted {
                row.kind == RowKind::Deleted && row.thread.is_none()
            } else {
                row.kind.is_state() && row.links.is_empty()
            }
        };
        let length = rest
            .iter()
            .enumerate()
            .take_while(|(index, row)| folds_away(row) && (*index == 0 || row.day.is_none()))
            .count();
        if length < FOLD_AT {
            at = at.saturating_add(1);
            continue;
        }
        let run = rest.get(..length).unwrap_or_default();
        if let Some(first) = run.first() {
            folds.push(NoticeFold {
                first: Arc::clone(&first.id),
                len: length,
                summary: summary(run).into(),
            });
        }
        at = at.saturating_add(length);
    }
    folds
}

/// "Lace joined, rodji left and 3 more", or "Alison created and configured the room" for a
/// run that opens with the room's creation and is all one person's doing. A change made
/// several times in a row is said once, with how many times. Deleted messages are counted, and
/// whose they were is said when they were all one person's.
fn summary(run: &[TimelineRow]) -> String {
    if let Some(first) = run.first()
        && first.kind == RowKind::Deleted
    {
        let count = run.len();
        return if run.iter().all(|row| row.sender_id == first.sender_id) {
            trn!(
                count,
                "A message from {sender} was deleted",
                "{n} messages from {sender} were deleted",
                sender = first.sender
            )
        } else {
            trn!(count, "One message was deleted", "{n} messages were deleted")
        };
    }
    if let Some(first) = run.first()
        && first.kind == RowKind::Created
        && run.iter().all(|row| row.sender == first.sender)
    {
        return tr!("{sender} created and configured the room", sender = first.sender);
    }
    let mut said: Vec<(&str, usize)> = Vec::new();
    for row in run {
        match said.last_mut() {
            Some((body, times)) if *body == &*row.body => *times = times.saturating_add(1),
            _ => said.push((&row.body, 1)),
        }
    }
    let named: Vec<String> = said
        .iter()
        .take(SUMMARY_NAMES)
        .map(|(body, times)| {
            if *times > 1 {
                tr!("{body} ({times} times)", body = body, times = times)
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
        tr!("{names} and {more} more", names = named.join(", "), more = more)
    }
}

/// A row as it was built, its links named.
#[derive(Debug)]
struct Built {
    row: TimelineRow,
    /// Where it has one of the hidden words.
    words: Words,
}

/// The rows built so far, by item id.
///
/// An event that has not changed since gets its row back, strings and all, so an update to
/// one message neither copies nor reads the text of every other message in the room. The items
/// must change through [`Self::apply`] alone, which drops the rows of the events that changed.
#[derive(Debug, Default)]
pub struct RowCache {
    rows: HashMap<String, Built>,
    redact_others: bool,
    /// UTC, until [`Self::set_clock`].
    clock: Clock,
    /// None, until [`Self::hide`].
    hidden: HiddenNotices,
}

impl RowCache {
    /// Apply `diffs` to `items`, which the rows are of.
    ///
    /// # Errors
    /// As [`apply_diffs`]: the diffs before the one that does not fit stay applied.
    pub fn apply(
        &mut self,
        items: &mut Vec<TimelineItem>,
        diffs: Vec<ListDiff<TimelineItem>>,
    ) -> Result<(), ListDiffError> {
        for diff in diffs {
            self.drop_changed(items, &diff);
            apply_diffs(items, [diff])?;
        }
        Ok(())
    }

    /// Drop the rows of the events of `items` that `diff` takes away or changes.
    fn drop_changed(&mut self, items: &[TimelineItem], diff: &ListDiff<TimelineItem>) {
        let gone = match diff {
            // An event may come in again as it was, as when a timeline is opened once more.
            ListDiff::Reset { values } => {
                let values: HashMap<&str, &TimelineItem> =
                    values.iter().map(|item| (item.id.as_str(), item)).collect();
                for item in items {
                    if values.get(item.id.as_str()) != Some(&item) {
                        self.rows.remove(&item.id);
                    }
                }
                return;
            }
            ListDiff::Set { index, value } => items.get(*index).filter(|item| *item != value),
            ListDiff::Remove { index } => items.get(*index),
            ListDiff::PopFront => items.first(),
            ListDiff::PopBack => items.last(),
            ListDiff::Clear => {
                self.clear();
                return;
            }
            ListDiff::Truncate { length } => {
                for item in items.iter().skip(*length) {
                    self.rows.remove(&item.id);
                }
                return;
            }
            ListDiff::Append { .. }
            | ListDiff::PushFront { .. }
            | ListDiff::PushBack { .. }
            | ListDiff::Insert { .. } => return,
        };
        if let Some(item) = gone {
            self.rows.remove(&item.id);
        }
    }

    /// Build every row again next time: what the links or the hidden words are has changed.
    pub fn clear(&mut self) {
        self.rows.clear();
    }

    /// Whether the account may delete other people's messages in the room the rows are for.
    /// A change drops every kept row, since each was built with the old answer.
    pub fn set_redact_others(&mut self, redact_others: bool) {
        if self.redact_others != redact_others {
            self.redact_others = redact_others;
            self.rows.clear();
        }
    }

    /// How the rows tell their times and days. A change drops every kept row, since
    /// each was built with the old one.
    pub fn set_clock(&mut self, clock: Clock) {
        if self.clock != clock {
            self.clock = clock;
            self.rows.clear();
        }
    }

    /// Leave these changes out of the rows from now on.
    pub const fn hide(&mut self, hidden: HiddenNotices) {
        self.hidden = hidden;
    }

    #[must_use]
    pub const fn redact_others(&self) -> bool {
        self.redact_others
    }
}

/// [`rows`], taking back from `cache` the row of each event that has not changed, and leaving
/// in it the rows built now.
pub fn rows_reusing(items: &[TimelineItem], cache: &mut RowCache) -> Vec<TimelineRow> {
    placed_rows(items, cache, &LinkNames::default(), &Covers::default()).0
}

/// [`rows_reusing`], with the links as `names` has them, and what `covers` hides covered.
pub(crate) fn told_rows(
    items: &[TimelineItem],
    cache: &mut RowCache,
    names: &LinkNames,
    covers: &Covers,
) -> Vec<TimelineRow> {
    let (mut rows, words) = placed_rows(items, cache, names, covers);
    covers.cover(&mut rows, &words, items);
    rows
}

/// The rows of `items`, and which of them, by index, have hidden words.
fn placed_rows(
    items: &[TimelineItem],
    cache: &mut RowCache,
    names: &LinkNames,
    covers: &Covers,
) -> (Vec<TimelineRow>, Vec<(usize, Words)>) {
    let mut day: Option<String> = None;
    let mut rows: Vec<TimelineRow> = Vec::with_capacity(items.len());
    let mut worded = Vec::new();
    // The sender and time of the last call notice shown, until a message comes between.
    let mut last_call: Option<(Arc<str>, u64)> = None;
    // Who wrote the message just above, and when.
    let mut above: Option<(&str, u64)> = None;
    for item in items {
        match &item.body {
            ItemBody::Event(event)
                if is_call_membership(event)
                    || is_unknown_room_state(event)
                    || says_nothing(event)
                    || cache.hidden.hides(event) => {}
            ItemBody::Event(event) => {
                let Built { row, words } = if let Some(built) = cache.rows.get_mut(&item.id) {
                    built
                } else {
                    let mut row = build_row(&item.id, event, cache.redact_others, &cache.clock);
                    names.tell(&mut row);
                    let words = covers.words_in(&row);
                    cache.rows.entry(item.id.clone()).or_insert(Built { row, words })
                };
                let timestamp_ms = event.timestamp_ms;
                if row.kind == RowKind::Call {
                    let repeat = day.is_none()
                        && last_call.as_ref().is_some_and(|(who, when)| {
                            *who == row.sender && timestamp_ms.saturating_sub(*when) <= SAME_CALL_MS
                        });
                    if repeat {
                        continue;
                    }
                    last_call = Some((Arc::clone(&row.sender), timestamp_ms));
                } else if matches!(row.kind, RowKind::Message | RowKind::Deleted) || day.is_some() {
                    last_call = None;
                }
                let opens = day.take();
                if row.day.as_deref() != opens.as_deref() {
                    row.day = opens.map(Into::into);
                }
                let writer = (row.kind == RowKind::Message)
                    .then_some((event.sender.user_id.as_str(), timestamp_ms));
                // An answer and a doubted message say who wrote them, so as not to be misread.
                row.continues = row.day.is_none()
                    && row.quote.is_none()
                    && row.trust.is_none()
                    && above.zip(writer).is_some_and(|((before, sent), (now, at))| {
                        before == now && at.abs_diff(sent) <= GOES_ON_MS
                    });
                above = writer;
                if words.any() {
                    worded.push((rows.len(), *words));
                }
                rows.push(row.clone());
            }
            ItemBody::DateDivider { timestamp_ms } => {
                day = Some(cache.clock.day(*timestamp_ms));
            }
            ItemBody::ReadMarker | ItemBody::TimelineStart => {}
        }
    }
    (rows, worded)
}

/// The row of `event`, whose item is `id`, before it is placed after a date divider.
fn build_row(id: &str, event: &EventItem, redact_others: bool, clock: &Clock) -> TimelineRow {
    let sender = sender_name(event);
    let kind = row_kind(event);
    let body = if kind == RowKind::Deleted {
        // Said without a header, so the line names whose it was.
        trn!(
            1_u32,
            "A message from {sender} was deleted",
            "{n} messages from {sender} were deleted",
            sender = sender
        )
    } else {
        body_text(event, &sender)
    };
    // Notices are the core's own sentences; only what people wrote can hold links, and the one
    // the core adds itself.
    let links = if kind == RowKind::Message {
        let links = crate::links::link_spans(&body);
        if matches!(event.content, ItemContent::Notice { .. }) {
            crate::bot_commands::add_links(&body, links).into()
        } else {
            links.into()
        }
    } else {
        other_room_link(event, &body).into_iter().collect()
    };
    TimelineRow {
        id: id.into(),
        body: body.into(),
        links,
        time: clock.time(event.timestamp_ms).into(),
        status: status(event),
        cancel: cancel(event),
        thread: thread_link(event),
        event_id: remote_id(event).map(EventId::new),
        quote: event
            .in_reply_to
            .as_ref()
            .map(|quote| quote_text(quote).into()),
        quoted: event
            .in_reply_to
            .as_ref()
            .map(|quote| EventId::new(quote.event_id.as_str())),
        reactions: chips(event),
        edited: event.edited,
        edit: is_editable(event).then(CanEdit::granted),
        redact: (is_deletable(event, redact_others) && kind == RowKind::Message)
            .then(CanRedact::granted),
        acts: MessageActs {
            forward: is_forwardable(event) && kind == RowKind::Message,
            // The call story knows, which reads the rows together.
            call_back: None,
            unlock: match event.decryption {
                Decryption::UnableToDecrypt { reason } => crate::unreadable::unlock(reason),
                _ => None,
            },
            // The covers know, which are put on last.
            uncover: false,
            report: is_reportable(event) && kind == RowKind::Message,
        },
        attachment: attachment(event),
        poll: poll(event),
        planned_call: planned_call(event, clock),
        sender_id: UserId::new(event.sender.user_id.as_str()),
        avatar: event.sender.avatar.as_ref().map(|media| media.key().into()),
        day: None,
        kind,
        mentions_me: event.highlighted && event.send_state.is_none(),
        mentions: row_mentions(event, &sender),
        formatted: formatted_body(event, &sender),
        trust: trust_issue(event).filter(|_| kind == RowKind::Message),
        readers: crate::readers::readers_row(&event.readers),
        // The rows know, which are placed one after another.
        continues: false,
        sender: sender.into(),
    }
}

/// The link at the end of a notice, whose text is `body`, that this room replaced another or
/// was replaced.
fn other_room_link(event: &EventItem, body: &str) -> Option<LinkSpan> {
    let ItemContent::Room { change } = &event.content else {
        return None;
    };
    let (room, words) = match change {
        RoomChange::Upgraded { to: Some(room) } => (room, tr(OPEN_NEW_ROOM)),
        RoomChange::Created { from: Some(room) } => (room, tr(OPEN_OLD_ROOM)),
        _ => return None,
    };
    // Whoever upgraded the room was in both, so their server has the other one.
    let via: Vec<String> = crate::links::server_of(&event.sender.user_id)
        .map(ToOwned::to_owned)
        .into_iter()
        .collect();
    Some(LinkSpan {
        start: body.len().checked_sub(words.len())?,
        end: body.len(),
        href: crate::links::room_link(room, &via).into(),
        name: None,
    })
}

/// What to say of where `event` came from. A deleted message has nothing left to doubt.
fn trust_issue(event: &EventItem) -> Option<TrustIssue> {
    if is_redacted(event) {
        return None;
    }
    doubt_about(&event.decryption)
}

/// What to say of where a message sent like `decryption` came from.
#[must_use]
pub const fn doubt_about(decryption: &Decryption) -> Option<TrustIssue> {
    let doubt = match decryption {
        Decryption::SentInClear => return Some(TrustIssue::NotEncrypted),
        Decryption::Decrypted {
            trust: Trust::Doubted(doubt),
        } => doubt,
        Decryption::Decrypted {
            trust: Trust::Trusted,
        }
        | Decryption::Plain
        | Decryption::UnableToDecrypt { .. } => return None,
    };
    Some(match doubt {
        TrustDoubt::KeySource => TrustIssue::KeySource,
        TrustDoubt::UnknownDevice => TrustIssue::UnknownDevice,
        TrustDoubt::UnsignedDevice => TrustIssue::UnsignedDevice,
        TrustDoubt::UnverifiedSender => TrustIssue::UnverifiedSender,
        TrustDoubt::IdentityChanged => TrustIssue::IdentityChanged,
        TrustDoubt::WrongSender => TrustIssue::WrongSender,
    })
}

/// The formatting of a message whose sender gave it some.
fn formatted_body(event: &EventItem, sender: &str) -> Option<FormattedBody> {
    if matches!(event.decryption, Decryption::UnableToDecrypt { .. }) {
        return None;
    }
    let prefix = match event.content {
        ItemContent::Text { .. } | ItemContent::Notice { .. } => String::new(),
        ItemContent::Emote { .. } => format!("* {sender} "),
        _ => return None,
    };
    let room = event
        .mentions
        .iter()
        .any(|mention| mention.target == MentionTarget::Room);
    let mut body = crate::formatted::parse(event.formatted.as_deref()?, room, &prefix)?;
    if matches!(event.content, ItemContent::Notice { .. }) {
        crate::bot_commands::mark(&mut body);
    }
    Some(body)
}

/// The mentions of `event` as spans of its row's body: an emote's body starts with its sender.
fn row_mentions(event: &EventItem, sender: &str) -> Arc<[MentionSpan]> {
    if matches!(event.decryption, Decryption::UnableToDecrypt { .. }) {
        return Arc::from([]);
    }
    let shift = match event.content {
        ItemContent::Text { .. } | ItemContent::Notice { .. } => 0,
        ItemContent::Emote { .. } => format!("* {sender} ").len(),
        _ => return Arc::from([]),
    };
    event
        .mentions
        .iter()
        .filter_map(|mention| span(mention, shift))
        .collect()
}

fn span(mention: &Mention, shift: usize) -> Option<MentionSpan> {
    let target = match &mention.target {
        MentionTarget::User(user_id) => drafts::MentionTarget::User(UserId::new(user_id.as_str())),
        MentionTarget::Room => drafts::MentionTarget::Room,
        // A received message's links to rooms are links in its formatted body.
        // A mention of a group comes in as its people, whom the text does not name.
        // Its emoji are pictures there likewise.
        MentionTarget::RoomLink(_) | MentionTarget::Group(_) | MentionTarget::Emoji(_) => return None,
    };
    Some(MentionSpan {
        start: mention.start.checked_add(shift)?,
        end: mention.end.checked_add(shift)?,
        target,
    })
}
