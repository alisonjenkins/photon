//! The live timeline of one room: back-pagination, send, local echo and sent state.
//!
//! Every SDK timeline item becomes one [`TimelineItem`] with a stable `id` that survives the
//! local-echo-to-remote and undecryptable-to-decrypted transitions, so those arrive as a
//! `Set` of the same item and the view re-renders that one item. Virtual items (date
//! dividers, read marker) are kept as items so list indexes match the SDK's.

use std::sync::Arc;

use matrix_sdk::Room;
use matrix_sdk::attachment::AttachmentInfo;
use matrix_sdk::attachment::BaseAudioInfo;
use matrix_sdk::attachment::BaseFileInfo;
use matrix_sdk::attachment::BaseImageInfo;
use matrix_sdk::attachment::BaseVideoInfo;
use matrix_sdk::attachment::Thumbnail;
use matrix_sdk::room::Receipts;
use matrix_sdk::room::edit::EditedContent;
use matrix_sdk::ruma::api::client::receipt::create_receipt::v3::ReceiptType;
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::events::room::ImageInfo;
use matrix_sdk::ruma::events::sticker::StickerEventContent;
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::ruma::events::room::member::Change;
use matrix_sdk::ruma::events::AnySyncTimelineEvent;
use matrix_sdk::ruma::events::room::message::AudioMessageEventContent;
use matrix_sdk::ruma::events::room::message::VideoMessageEventContent;
use matrix_sdk::ruma::events::room::message::{
    FormattedBody, MessageFormat, MessageType, RoomMessageEventContent, TextMessageEventContent,
};
use matrix_sdk::ruma::UInt;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{EventId, OwnedEventId, RoomId, UserId};
use matrix_sdk_base::crypto::types::events::UtdCause;
use matrix_sdk_ui::timeline::{
    AnyOtherStateEventContentChange, AttachmentConfig, AttachmentSource, EncryptedMessage,
    EventSendState, EventTimelineItem, InReplyToDetails, MembershipChange, MsgLikeKind,
    RoomExt as _, Timeline, TimelineDetails, TimelineEventFocusThreadMode, TimelineEventItemId,
    TimelineEventShieldState, TimelineEventShieldStateCode, TimelineFocus, TimelineItemContent,
    TimelineItemKind, TimelineReadReceiptTracking, VirtualTimelineItem,
};
use tokio::sync::mpsc;

use crate::delete::Edits;
use crate::key_backfill::MissedKeys;
use crate::media::Media;
use crate::room_marks::{forget_unread_from, unread_from};
use crate::rooms::{TaskGuard, spawn_guarded};
use crate::unsent::{self, SendFailure, send_failure};
use crate::{CorrelationId, ListDiff, ListUpdates, Mention, SignedIn, TimelineError, key_backfill, mention_names, quotes};

/// One entry of a room's timeline. `id` is stable for the life of the item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimelineItem {
    pub id: String,
    pub body: ItemBody,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemBody {
    Event(Box<EventItem>),
    DateDivider { timestamp_ms: u64 },
    ReadMarker,
    TimelineStart,
}

/// A message or other event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventItem {
    pub event_ref: EventRef,
    pub sender: Sender,
    pub timestamp_ms: u64,
    pub content: ItemContent,
    pub decryption: Decryption,
    /// Only for events this account sent.
    pub send_state: Option<SendState>,
    /// The root event id of the thread this event replies in; `None` outside a thread.
    pub thread_root: Option<String>,
    /// How many replies the thread this event starts has; 0 when it starts none.
    pub thread_replies: u32,
    /// The message this event replies to; `None` when it is not a reply.
    pub in_reply_to: Option<ReplyQuote>,
    /// The reactions on this event, in the order each key was first used.
    pub reactions: Vec<Reaction>,
    /// The sender changed the message after sending it; `content` is the latest version.
    pub edited: bool,
    /// The user's push rules highlight it: it mentions them, by `m.mentions`, their name or a
    /// keyword. Worked out on the decrypted event, so it holds in encrypted rooms too.
    pub highlighted: bool,
    /// The mentions to draw in the body of a text, notice or emote: each person its formatted
    /// body links, and `@room` when it notifies the room. Byte ranges of the body, sorted.
    pub mentions: Vec<Mention>,
    /// The HTML of a text, notice or emote, exactly as its sender wrote it; `None` when it has
    /// only the plain body. Not safe to show: `photon_core::formatted` reads it.
    pub formatted: Option<String>,
    /// Who has read up to this message and no further, latest first, without this account and
    /// without its sender.
    pub readers: Vec<Reader>,
}

/// Someone who has read up to a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reader {
    pub user_id: String,
    /// The name they set in this room, once they are known here.
    pub display_name: Option<String>,
    pub avatar: Option<Media>,
}

/// Everyone who reacted to an event with one key, such as "👍".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reaction {
    pub key: String,
    /// How many people reacted with this key; at least 1.
    pub count: u32,
    /// This account is one of them.
    pub mine: bool,
    /// The others, in the order they reacted.
    pub others: Vec<Reactor>,
}

/// Someone who reacted to an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reactor {
    pub user_id: String,
    /// The name they set in this room, once they are known here.
    pub display_name: Option<String>,
}

/// The message a reply answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyQuote {
    pub event_id: String,
    /// `None` while the SDK has not loaded the replied-to event, or could not.
    pub quoted: Option<QuotedEvent>,
}

/// Who sent the replied-to message and what it said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuotedEvent {
    pub sender: Sender,
    pub content: ItemContent,
    pub decryption: Decryption,
}

/// The server's event id, or the local id of an echo the server has not accepted yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventRef {
    Remote { event_id: String },
    LocalEcho { transaction_id: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sender {
    pub user_id: String,
    pub display_name: Option<String>,
    /// Their picture in this room, once their profile is known.
    pub avatar: Option<Media>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemContent {
    Text {
        body: String,
    },
    Notice {
        body: String,
    },
    Emote {
        body: String,
    },
    /// A picture. `body` is its caption or file name.
    Image {
        body: String,
        media: Media,
        /// The size the sender gave, in pixels, if any.
        width: Option<u32>,
        height: Option<u32>,
        /// It is animated, as far as the sender said.
        moves: bool,
    },
    /// A sticker: a small picture that is the whole message. `body` says what it shows.
    Sticker {
        body: String,
        media: Media,
        /// It may be animated, as far as the sender said.
        moves: bool,
    },
    /// A voice message.
    Voice {
        name: String,
        /// In bytes, if the sender gave it.
        size: Option<u64>,
        media: Media,
        /// How long it plays, if the sender said.
        length: Option<std::time::Duration>,
        /// How loud it is from start to end, each from 0 to 1024. Empty when the sender did
        /// not say.
        loudness: Vec<u16>,
    },
    /// A video.
    Video {
        name: String,
        /// What was written with it, if anything.
        caption: Option<String>,
        /// In bytes, if the sender gave it.
        size: Option<u64>,
        media: Media,
        /// How large its pictures are, if the sender said.
        width: Option<u32>,
        height: Option<u32>,
        /// How long it plays, if the sender said.
        length: Option<std::time::Duration>,
    },
    /// A sound file that is no voice message, such as a song.
    Audio {
        name: String,
        /// What was written with it, if anything.
        caption: Option<String>,
        /// In bytes, if the sender gave it.
        size: Option<u64>,
        media: Media,
        /// How long it plays, if the sender said.
        length: Option<std::time::Duration>,
    },
    /// A file, shown as a card with its name and size.
    File {
        name: String,
        /// In bytes, if the sender gave it.
        size: Option<u64>,
        media: Media,
        /// What was written with it.
        caption: Option<String>,
    },
    /// A call planned for a time.
    PlannedCall(crate::PlannedCall),
    /// A poll and how it stands.
    Poll(crate::Poll),
    /// A `MatrixRTC` call notification (`m.rtc.notification`, MSC4075, or the legacy
    /// `m.call.notify` some clients still send beside it): the sender started a call and
    /// told the room.
    CallNotice {
        intent: CallIntent,
        /// The call it announced goes on.
        live: bool,
        /// Someone declined it.
        declined: bool,
        /// This account declined it, on any device.
        declined_by_me: bool,
    },
    /// Someone's membership or profile changed (`m.room.member`). `user_id` is whose it
    /// is; the event's sender is who made the change, which differs for an invite, a kick
    /// or a ban.
    Member {
        user_id: String,
        /// Their display name in this room, when the event carries one.
        name: Option<String>,
        change: MemberChange,
    },
    /// A change to the room itself: its name, topic, encryption, who can join, and so on.
    Room {
        change: RoomChange,
    },
    /// Shown as a one-line placeholder naming the type.
    Unsupported {
        event_type: String,
    },
}

impl ItemContent {
    /// The notice of a call nobody declined and that is not going on.
    #[must_use]
    pub const fn call_notice(intent: CallIntent) -> Self {
        Self::CallNotice {
            intent,
            live: false,
            declined: false,
            declined_by_me: false,
        }
    }
}

/// Whether a call was started for voice or video, as the sender's `m.call.intent` hints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallIntent {
    Audio,
    Video,
    /// No hint, a legacy notification, or an intent this client does not know.
    Unspecified,
}

/// What a room state event other than `m.room.member` changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoomChange {
    /// `from` is the older room this one replaced, if it came from an upgrade.
    Created {
        from: Option<String>,
    },
    /// `None` when the name was removed.
    Name(Option<String>),
    /// `None` when the topic was removed.
    Topic(Option<String>),
    /// `false` when the picture was removed.
    Avatar {
        set: bool,
    },
    Encryption,
    JoinRule(JoinRule),
    GuestAccess {
        allowed: bool,
    },
    HistoryVisibility(HistoryVisibility),
    PowerLevels,
    PinnedEvents,
    /// The main address; `None` when it was removed.
    Address(Option<String>),
    ServerAcl,
    /// The room was replaced by a newer version: the room `to`, unless the event no longer says.
    Upgraded {
        to: Option<String>,
    },
    SpaceChild,
    SpaceParent,
    ThirdPartyInvite,
    PolicyRule,
    /// A state event with nothing more specific to say, or one whose content was redacted.
    Other {
        event_type: String,
    },
}

/// Who can join the room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinRule {
    Public,
    Invite,
    Knock,
    /// Members of given rooms or spaces, with or without knocking.
    Restricted,
    Other,
}

/// Who can read the room's history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryVisibility {
    Shared,
    Invited,
    Joined,
    WorldReadable,
    Other,
}

/// Map a room state change the SDK keeps as "other state".
#[must_use]
pub fn map_room_change(change: &AnyOtherStateEventContentChange) -> RoomChange {
    use AnyOtherStateEventContentChange as Any;
    use matrix_sdk::ruma::events::StateEventContentChange::{Original, Redacted};
    use matrix_sdk::ruma::events::room::guest_access::GuestAccess;
    use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility as Sdk;
    use matrix_sdk::ruma::events::room::join_rules::JoinRule as SdkRule;
    let other = || RoomChange::Other {
        event_type: change.event_type().to_string(),
    };
    match change {
        Any::RoomCreate(content) => RoomChange::Created {
            from: match content {
                Original { content, .. } => content
                    .predecessor
                    .as_ref()
                    .map(|old| old.room_id.to_string()),
                Redacted(_) => None,
            },
        },
        Any::RoomName(Original { content, .. }) => {
            RoomChange::Name(Some(content.name.clone()).filter(|name| !name.is_empty()))
        }
        Any::RoomTopic(Original { content, .. }) => {
            RoomChange::Topic(Some(content.topic.clone()).filter(|topic| !topic.is_empty()))
        }
        Any::RoomAvatar(Original { content, .. }) => RoomChange::Avatar {
            set: content.url.is_some(),
        },
        Any::RoomEncryption(_) => RoomChange::Encryption,
        Any::RoomJoinRules(Original { content, .. }) => {
            RoomChange::JoinRule(match content.join_rule {
                SdkRule::Public => JoinRule::Public,
                SdkRule::Invite => JoinRule::Invite,
                SdkRule::Knock => JoinRule::Knock,
                SdkRule::Restricted(_) | SdkRule::KnockRestricted(_) => JoinRule::Restricted,
                _ => JoinRule::Other,
            })
        }
        Any::RoomGuestAccess(Original { content, .. }) => RoomChange::GuestAccess {
            allowed: content.guest_access == GuestAccess::CanJoin,
        },
        Any::RoomHistoryVisibility(Original { content, .. }) => {
            RoomChange::HistoryVisibility(match content.history_visibility {
                Sdk::Shared => HistoryVisibility::Shared,
                Sdk::Invited => HistoryVisibility::Invited,
                Sdk::Joined => HistoryVisibility::Joined,
                Sdk::WorldReadable => HistoryVisibility::WorldReadable,
                _ => HistoryVisibility::Other,
            })
        }
        Any::RoomPowerLevels(_) => RoomChange::PowerLevels,
        Any::RoomPinnedEvents(_) => RoomChange::PinnedEvents,
        Any::RoomCanonicalAlias(Original { content, .. }) => {
            RoomChange::Address(content.alias.as_ref().map(ToString::to_string))
        }
        Any::RoomServerAcl(_) => RoomChange::ServerAcl,
        Any::RoomTombstone(content) => RoomChange::Upgraded {
            to: match content {
                Original { content, .. } => Some(content.replacement_room.to_string()),
                Redacted(_) => None,
            },
        },
        Any::SpaceChild(_) => RoomChange::SpaceChild,
        Any::SpaceParent(_) => RoomChange::SpaceParent,
        Any::RoomThirdPartyInvite(_) => RoomChange::ThirdPartyInvite,
        Any::PolicyRuleRoom(_) | Any::PolicyRuleServer(_) | Any::PolicyRuleUser(_) => {
            RoomChange::PolicyRule
        }
        _ => other(),
    }
}

/// What an `m.room.member` event changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MemberChange {
    Joined,
    Left,
    Invited,
    Kicked,
    Banned,
    Unbanned,
    InviteAccepted,
    InviteRejected,
    InviteRevoked,
    Knocked,
    KnockAccepted,
    KnockRetracted,
    KnockDenied,
    /// The member's name or picture changed, or both.
    Profile {
        /// `None` when the name stayed the same.
        name: Option<NameChange>,
        avatar: bool,
    },
    /// Nothing a reader needs: a repeated join, or a change the SDK could not work out.
    Other,
}

/// A display name before and after; `None` is no name set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameChange {
    pub old: Option<String>,
    pub new: Option<String>,
}

/// Map the SDK's reading of a membership transition.
#[must_use]
pub const fn map_membership_change(change: MembershipChange) -> MemberChange {
    match change {
        MembershipChange::Joined => MemberChange::Joined,
        MembershipChange::Left => MemberChange::Left,
        MembershipChange::Invited => MemberChange::Invited,
        MembershipChange::Kicked => MemberChange::Kicked,
        MembershipChange::Banned | MembershipChange::KickedAndBanned => MemberChange::Banned,
        MembershipChange::Unbanned => MemberChange::Unbanned,
        MembershipChange::InvitationAccepted => MemberChange::InviteAccepted,
        MembershipChange::InvitationRejected => MemberChange::InviteRejected,
        MembershipChange::InvitationRevoked => MemberChange::InviteRevoked,
        MembershipChange::Knocked => MemberChange::Knocked,
        MembershipChange::KnockAccepted => MemberChange::KnockAccepted,
        MembershipChange::KnockRetracted => MemberChange::KnockRetracted,
        MembershipChange::KnockDenied => MemberChange::KnockDenied,
        MembershipChange::None | MembershipChange::Error | MembershipChange::NotImplemented => {
            MemberChange::Other
        }
    }
}

/// Map a profile change: the name's before and after when it changed, and whether the
/// picture changed. Neither changing is [`MemberChange::Other`].
#[must_use]
pub fn map_profile_change(name: Option<&Change<Option<String>>>, avatar: bool) -> MemberChange {
    let name = name
        .filter(|change| change.old != change.new)
        .map(|change| NameChange {
            old: change.old.clone(),
            new: change.new.clone(),
        });
    if name.is_none() && !avatar {
        return MemberChange::Other;
    }
    MemberChange::Profile { name, avatar }
}

/// The legacy call notification types, which the SDK passes on as other events.
const LEGACY_CALL_NOTIFY: [&str; 2] = ["m.call.notify", "org.matrix.msc4075.call.notify"];

pub const fn map_call_intent(
    intent: Option<&matrix_sdk::ruma::events::rtc::notification::CallIntent>,
) -> CallIntent {
    use matrix_sdk::ruma::events::rtc::notification::CallIntent as Sdk;
    match intent {
        Some(Sdk::Audio) => CallIntent::Audio,
        Some(Sdk::Video) => CallIntent::Video,
        _ => CallIntent::Unspecified,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decryption {
    Plain,
    /// Sent without encryption in a room that is encrypted.
    SentInClear,
    Decrypted { trust: Trust },
    UnableToDecrypt { reason: UtdReason },
}

/// What the SDK's shield says about a decrypted event's origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trust {
    Trusted,
    Doubted(TrustDoubt),
}

/// Why a decrypted event may not be from who it says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrustDoubt {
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
}

/// Why an event could not be decrypted, as far as the SDK can tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UtdReason {
    MissingKey,
    SentBeforeJoined,
    VerificationViolation,
    UnsignedDevice,
    UnknownDevice,
    HistoricalNoBackup,
    WithheldUnverifiedDevice,
    WithheldBySender,
    HistoricalUnverifiedDevice,
    /// The event itself is broken: a malformed payload, mismatched identity keys, a failed
    /// Megolm decryption or a sender that does not match its device. No key will fix it.
    Malformed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendState {
    Sending,
    /// A file on its way to the homeserver, with how much of it has gone, from 0 to 99.
    Uploading { percent: u8 },
    Sent,
    Failed { reason: SendFailure },
}

/// Map the SDK's send state of a local echo.
#[must_use]
pub fn map_send_state(state: &EventSendState) -> SendState {
    match state {
        EventSendState::NotSentYet { progress } => progress
            .as_ref()
            .and_then(|media| uploaded(media.progress.current, media.progress.total))
            .map_or(SendState::Sending, |percent| SendState::Uploading { percent }),
        EventSendState::SendingFailed {
            error,
            is_recoverable,
        } => SendState::Failed {
            reason: send_failure(error, *is_recoverable),
        },
        EventSendState::Sent { .. } => SendState::Sent,
    }
}

/// How much of a file has gone, in percent. `None` when nothing is known yet and once all of it
/// has gone: the message itself is still to be sent then.
fn uploaded(current: usize, total: usize) -> Option<u8> {
    let percent = current.saturating_mul(100).checked_div(total)?;
    u8::try_from(percent).ok().filter(|percent| *percent < 100)
}

/// Leaves out the updates of a file on its way that change nothing the user can see. The SDK
/// sends one for every 8 KB.
#[derive(Default)]
struct UploadSteps {
    last: Option<TimelineItem>,
}

impl UploadSteps {
    fn is_news(&mut self, diff: &ListDiff<TimelineItem>) -> bool {
        let step = match diff {
            ListDiff::Set { value, .. } if is_uploading(value) => Some(value),
            _ => None,
        };
        let news = step.is_none() || self.last.as_ref() != step;
        if news {
            self.last = step.cloned();
        }
        news
    }
}

fn is_uploading(item: &TimelineItem) -> bool {
    matches!(&item.body, ItemBody::Event(event)
        if matches!(event.send_state, Some(SendState::Uploading { .. })))
}

/// Map the SDK's shield state to a trust level.
#[must_use]
pub const fn map_trust(shield: TimelineEventShieldState) -> Trust {
    use TimelineEventShieldStateCode as Code;
    let (TimelineEventShieldState::Grey { code } | TimelineEventShieldState::Red { code }) = shield
    else {
        return Trust::Trusted;
    };
    Trust::Doubted(match code {
        Code::AuthenticityNotGuaranteed => TrustDoubt::KeySource,
        Code::UnknownDevice => TrustDoubt::UnknownDevice,
        Code::UnsignedDevice => TrustDoubt::UnsignedDevice,
        Code::UnverifiedIdentity => TrustDoubt::UnverifiedSender,
        Code::VerificationViolation => TrustDoubt::IdentityChanged,
        Code::MismatchedSender => TrustDoubt::WrongSender,
        // Said of an event that was not decrypted, which is `Decryption::SentInClear`.
        Code::SentInClear => return Trust::Trusted,
    })
}

/// `decryption`, or [`Decryption::SentInClear`] when the SDK's shield says a plain event was
/// sent in an encrypted room.
#[must_use]
pub const fn map_sent_in_clear(
    decryption: Decryption,
    shield: TimelineEventShieldState,
) -> Decryption {
    match (&decryption, shield) {
        (
            Decryption::Plain,
            TimelineEventShieldState::Red {
                code: TimelineEventShieldStateCode::SentInClear,
            },
        ) => Decryption::SentInClear,
        _ => decryption,
    }
}

/// Map the SDK's best guess at why an event is undecryptable.
#[must_use]
pub const fn map_utd_reason(cause: UtdCause) -> UtdReason {
    match cause {
        UtdCause::Unknown => UtdReason::MissingKey,
        UtdCause::SentBeforeWeJoined => UtdReason::SentBeforeJoined,
        UtdCause::VerificationViolation => UtdReason::VerificationViolation,
        UtdCause::UnsignedDevice => UtdReason::UnsignedDevice,
        UtdCause::UnknownDevice => UtdReason::UnknownDevice,
        UtdCause::HistoricalMessageAndBackupIsDisabled => UtdReason::HistoricalNoBackup,
        UtdCause::WithheldForUnverifiedOrInsecureDevice => UtdReason::WithheldUnverifiedDevice,
        UtdCause::WithheldBySender => UtdReason::WithheldBySender,
        UtdCause::HistoricalMessageAndDeviceIsUnverified => UtdReason::HistoricalUnverifiedDevice,
        UtdCause::Malformed => UtdReason::Malformed,
    }
}

/// Whether a picture is animated. Few clients say so yet, and a GIF nearly always is.
fn moves(info: &ImageInfo) -> bool {
    info.is_animated
        .unwrap_or_else(|| info.mimetype.as_deref() == Some("image/gif"))
}

/// Whether a sticker may be animated. Many are animated WebP whose sender does not say so; one
/// that turns out to be still shows as it is.
fn sticker_may_move(info: &ImageInfo) -> bool {
    let kind = info.mimetype.as_deref();
    let can = matches!(kind, Some("image/gif" | "image/webp" | "image/apng"));
    info.is_animated.unwrap_or(can)
}

fn pixels(value: matrix_sdk::ruma::UInt) -> Option<u32> {
    u32::try_from(u64::from(value)).ok()
}

fn unsupported(event_type: impl Into<String>) -> ItemContent {
    ItemContent::Unsupported {
        event_type: event_type.into(),
    }
}

/// A text body as it reads on screen: see [`crate::mentions::shown_body`].
fn shown_text(body: &str, formatted: Option<&FormattedBody>) -> String {
    let formatted = formatted.map(|formatted| formatted.body.as_str());
    crate::mentions::shown_body(body, formatted).into_owned()
}

/// The most steps of loudness kept of a voice message; other clients send about a hundred.
const MOST_LOUDNESS: usize = 256;

/// A still picture sent along with a video.
#[derive(Clone, PartialEq, Eq)]
pub struct Poster {
    pub jpeg: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

// The picture stays out of logs.
impl std::fmt::Debug for Poster {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Poster")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

/// What a file says about itself, sent along so that others know it before they load it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MediaDetails {
    /// How wide and high its pictures are.
    pub size: Option<(u32, u32)>,
    /// How long it plays.
    pub length: Option<std::time::Duration>,
    /// What to show of it until it plays.
    pub poster: Option<Poster>,
}

impl MediaDetails {
    /// The still, taken out of these, as the SDK uploads it.
    fn thumbnail(&mut self) -> Option<Thumbnail> {
        let poster = self.poster.take()?;
        Some(Thumbnail {
            size: UInt::try_from(poster.jpeg.len()).ok()?,
            data: poster.jpeg,
            content_type: mime::IMAGE_JPEG,
            height: poster.height.into(),
            width: poster.width.into(),
        })
    }

    /// These, for a file of `bytes` bytes of the kind `mime`.
    fn info(&self, mime: &mime::Mime, bytes: usize) -> AttachmentInfo {
        let size = UInt::try_from(bytes).ok();
        let (width, height) = self.size.unzip();
        let (width, height) = (width.map(UInt::from), height.map(UInt::from));
        match mime.type_() {
            mime::IMAGE => AttachmentInfo::Image(BaseImageInfo {
                height,
                width,
                size,
                ..BaseImageInfo::default()
            }),
            mime::VIDEO => AttachmentInfo::Video(BaseVideoInfo {
                duration: self.length,
                height,
                width,
                size,
                ..BaseVideoInfo::default()
            }),
            mime::AUDIO => AttachmentInfo::Audio(BaseAudioInfo {
                duration: self.length,
                size,
                waveform: None,
            }),
            _ => AttachmentInfo::File(BaseFileInfo { size }),
        }
    }
}

/// What goes with the sound of a voice message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceNote {
    pub length: std::time::Duration,
    /// How loud it is from start to end, each step from 0 to 1024.
    pub loudness: Vec<u16>,
}

fn mime_type(filename: &str) -> mime::Mime {
    crate::content_type(filename)
        .parse()
        .unwrap_or(mime::APPLICATION_OCTET_STREAM)
}

fn map_voice(audio: &AudioMessageEventContent) -> ItemContent {
    let info = audio.info.as_deref();
    let details = audio.audio.as_ref();
    ItemContent::Voice {
        name: audio.filename().to_owned(),
        size: info.and_then(|info| info.size).map(u64::from),
        media: Media::new(audio.source.clone(), None),
        length: details
            .map(|details| details.duration)
            .or_else(|| info.and_then(|info| info.duration)),
        loudness: details.map_or_default(|details| {
            let steps = details.waveform.iter().take(MOST_LOUDNESS);
            steps
                .map(|step| u16::try_from(u64::from(step.get())).unwrap_or(u16::MAX))
                .collect()
        }),
    }
}

fn map_video(video: &VideoMessageEventContent) -> ItemContent {
    let info = video.info.as_deref();
    ItemContent::Video {
        name: video.filename().to_owned(),
        caption: video
            .caption()
            .map(|caption| shown_text(caption, video.formatted_caption())),
        size: info.and_then(|info| info.size).map(u64::from),
        media: Media::new(
            video.source.clone(),
            info.and_then(|info| info.thumbnail_source.clone()),
        ),
        width: info.and_then(|info| info.width).and_then(pixels),
        height: info.and_then(|info| info.height).and_then(pixels),
        length: info.and_then(|info| info.duration),
    }
}

pub fn map_message(msgtype: &MessageType) -> ItemContent {
    match msgtype {
        MessageType::Text(text) => ItemContent::Text {
            body: shown_text(&text.body, text.formatted.as_ref()),
        },
        MessageType::Notice(notice) => ItemContent::Notice {
            body: shown_text(&notice.body, notice.formatted.as_ref()),
        },
        MessageType::Emote(emote) => ItemContent::Emote {
            body: shown_text(&emote.body, emote.formatted.as_ref()),
        },
        MessageType::Image(image) => {
            let info = image.info.as_deref();
            ItemContent::Image {
                body: image.caption().map_or_else(
                    || image.filename().to_owned(),
                    |caption| shown_text(caption, image.formatted_caption()),
                ),
                media: Media::new(
                    image.source.clone(),
                    info.and_then(|info| info.thumbnail_source.clone()),
                ),
                width: info.and_then(|info| info.width).and_then(pixels),
                height: info.and_then(|info| info.height).and_then(pixels),
                moves: info.is_some_and(moves),
            }
        }
        MessageType::File(file) => {
            let info = file.info.as_deref();
            ItemContent::File {
                name: file.filename().to_owned(),
                caption: file
                    .caption()
                    .map(|caption| shown_text(caption, file.formatted_caption())),
                size: info.and_then(|info| info.size).map(u64::from),
                media: Media::new(
                    file.source.clone(),
                    info.and_then(|info| info.thumbnail_source.clone()),
                ),
            }
        }
        MessageType::Video(video) => map_video(video),
        MessageType::Audio(audio) if audio.voice.is_some() => map_voice(audio),
        MessageType::Audio(audio) => ItemContent::Audio {
            name: audio.filename().to_owned(),
            caption: audio
                .caption()
                .map(|caption| shown_text(caption, audio.formatted_caption())),
            size: audio
                .info
                .as_deref()
                .and_then(|info| info.size)
                .map(u64::from),
            media: Media::new(audio.source.clone(), None),
            length: audio.info.as_deref().and_then(|info| info.duration),
        },
        other => unsupported(other.msgtype()),
    }
}

/// The thumbnail is left out: a sticker is small, and its thumbnail may lack its transparency.
pub fn map_sticker(sticker: &StickerEventContent) -> ItemContent {
    ItemContent::Sticker {
        body: sticker.body.clone(),
        media: Media::new(sticker.source.clone().into(), None),
        moves: sticker_may_move(&sticker.info),
    }
}

/// Map an item's content. `trust` is `Some` when the SDK holds encryption info for the event,
/// i.e. the event was decrypted.
#[must_use]
pub fn map_content(
    content: &TimelineItemContent,
    trust: Option<Trust>,
) -> (ItemContent, Decryption) {
    let decryption = trust.map_or(Decryption::Plain, |trust| Decryption::Decrypted { trust });
    match content {
        TimelineItemContent::MsgLike(msg) => match &msg.kind {
            MsgLikeKind::Message(message) => (map_message(message.msgtype()), decryption),
            MsgLikeKind::UnableToDecrypt(encrypted) => {
                let reason = match encrypted {
                    EncryptedMessage::MegolmV1AesSha2 { cause, .. } => map_utd_reason(*cause),
                    EncryptedMessage::OlmV1Curve25519AesSha2 { .. } | EncryptedMessage::Unknown => {
                        UtdReason::MissingKey
                    }
                };
                (
                    unsupported("m.room.encrypted"),
                    Decryption::UnableToDecrypt { reason },
                )
            }
            MsgLikeKind::Sticker(sticker) => (map_sticker(sticker.content()), decryption),
            MsgLikeKind::Poll(state) => (ItemContent::Poll(crate::map_poll(state, None)), decryption),
            MsgLikeKind::Redacted => (unsupported("redacted"), decryption),
            MsgLikeKind::Other(other) => {
                let event_type = other.event_type().to_string();
                if LEGACY_CALL_NOTIFY.contains(&event_type.as_str()) {
                    (
                        ItemContent::call_notice(CallIntent::Unspecified),
                        decryption,
                    )
                } else {
                    (unsupported(event_type), decryption)
                }
            }
            MsgLikeKind::LiveLocation(_) => (unsupported("m.beacon_info"), decryption),
        },
        TimelineItemContent::MembershipChange(member) => (
            ItemContent::Member {
                user_id: member.user_id().to_string(),
                name: member.display_name(),
                change: member
                    .change()
                    .map_or(MemberChange::Other, map_membership_change),
            },
            decryption,
        ),
        TimelineItemContent::ProfileChange(profile) => {
            let avatar = profile
                .avatar_url_change()
                .is_some_and(|change| change.old != change.new);
            let name = profile.displayname_change();
            (
                ItemContent::Member {
                    user_id: profile.user_id().to_string(),
                    name: name.and_then(|change| change.new.clone().or_else(|| change.old.clone())),
                    change: map_profile_change(name, avatar),
                },
                decryption,
            )
        }
        TimelineItemContent::OtherState(state) => (
            ItemContent::Room {
                change: map_room_change(state.content()),
            },
            decryption,
        ),
        TimelineItemContent::FailedToParseMessageLike { event_type, .. } => {
            (unsupported(event_type.to_string()), decryption)
        }
        TimelineItemContent::FailedToParseState { event_type, .. } => {
            (unsupported(event_type.to_string()), decryption)
        }
        TimelineItemContent::CallInvite => (unsupported("m.call.invite"), decryption),
        TimelineItemContent::RtcNotification {
            call_intent,
            declined_by,
            active_call_info,
        } => (
            ItemContent::CallNotice {
                intent: map_call_intent(call_intent.as_ref()),
                live: active_call_info.is_some(),
                declined: !declined_by.is_empty(),
                // The caller of this fills it in: only they know whose timeline it is.
                declined_by_me: false,
            },
            decryption,
        ),
    }
}

/// Map one SDK timeline item. The id is the SDK's unique id, which stays the same when a local
/// echo becomes the remote event and when an undecryptable event is decrypted.
#[must_use]
pub fn map_timeline_item(
    item: &matrix_sdk_ui::timeline::TimelineItem,
    own_user_id: &UserId,
) -> TimelineItem {
    let body = match item.kind() {
        TimelineItemKind::Event(event) => {
            ItemBody::Event(Box::new(map_event_item(event, own_user_id)))
        }
        TimelineItemKind::Virtual(VirtualTimelineItem::DateDivider(timestamp)) => {
            ItemBody::DateDivider {
                timestamp_ms: u64::from(timestamp.0),
            }
        }
        TimelineItemKind::Virtual(VirtualTimelineItem::ReadMarker) => ItemBody::ReadMarker,
        TimelineItemKind::Virtual(VirtualTimelineItem::TimelineStart) => ItemBody::TimelineStart,
    };
    TimelineItem {
        id: item.unique_id().0.clone(),
        body,
    }
}

/// What `item` says, and how it was sent.
pub fn content_of(item: &EventTimelineItem) -> (ItemContent, Decryption) {
    let shield = item.get_shield(false);
    let trust = item.encryption_info().map(|_| map_trust(shield));
    let (content, decryption) = map_content(item.content(), trust);
    (content, map_sent_in_clear(decryption, shield))
}

fn map_event_item(item: &EventTimelineItem, own_user_id: &UserId) -> EventItem {
    let event_ref = match item.identifier() {
        TimelineEventItemId::EventId(event_id) => EventRef::Remote {
            event_id: event_id.to_string(),
        },
        TimelineEventItemId::TransactionId(transaction_id) => EventRef::LocalEcho {
            transaction_id: transaction_id.to_string(),
        },
    };
    let (display_name, avatar) = match item.sender_profile() {
        TimelineDetails::Ready(profile) => (
            profile.display_name.clone(),
            profile
                .avatar_url
                .clone()
                .map(|url| Media::new(MediaSource::Plain(url), None)),
        ),
        _ => (None, None),
    };
    let (mut content, decryption) = content_of(item);
    if let (
        ItemContent::CallNotice { declined_by_me, .. },
        TimelineItemContent::RtcNotification { declined_by, .. },
    ) = (&mut content, item.content())
    {
        *declined_by_me = declined_by.iter().any(|user| user == own_user_id);
    }
    // Whose vote is whose takes the account, which the content alone does not know.
    if let Some(state) = item.content().as_poll() {
        content = ItemContent::Poll(crate::map_poll(state, Some(own_user_id)));
    }
    // The SDK's message drops the fields it does not know. An edit cannot change a plan.
    if matches!(content, ItemContent::Text { .. })
        && let Some(plan) = item.original_json().and_then(crate::planned_call_in)
    {
        content = ItemContent::PlannedCall(plan);
    }
    // Our own remote events carry no SDK send state; they were accepted by definition.
    let send_state = item
        .is_own()
        .then(|| item.send_state().map_or(SendState::Sent, map_send_state));
    let (thread_root, thread_replies) = match item.content() {
        TimelineItemContent::MsgLike(msg) => (
            msg.thread_root.as_ref().map(ToString::to_string),
            msg.thread_summary
                .as_ref()
                .map_or(0, |summary| summary.num_replies),
        ),
        _ => (None, 0),
    };
    let (in_reply_to, reactions) = match item.content() {
        TimelineItemContent::MsgLike(msg) => (
            msg.in_reply_to.as_ref().map(map_reply),
            item.reactions()
                .iter()
                .map(|(key, senders)| Reaction {
                    key: key.clone(),
                    count: u32::try_from(senders.len()).unwrap_or(u32::MAX),
                    mine: senders.contains_key(own_user_id),
                    others: senders
                        .keys()
                        .filter(|sender| *sender != own_user_id)
                        .map(|sender| Reactor {
                            user_id: sender.to_string(),
                            display_name: None,
                        })
                        .collect(),
                })
                .collect(),
        ),
        _ => (None, Vec::new()),
    };
    let edited = match item.content() {
        TimelineItemContent::MsgLike(msg) => match &msg.kind {
            MsgLikeKind::Message(message) => message.is_edited(),
            _ => false,
        },
        _ => false,
    };
    EventItem {
        event_ref,
        sender: Sender {
            user_id: item.sender().to_string(),
            display_name,
            avatar,
        },
        timestamp_ms: u64::from(item.timestamp().0),
        content,
        decryption,
        send_state,
        thread_root,
        thread_replies,
        in_reply_to,
        reactions,
        edited,
        highlighted: item.is_highlighted(),
        mentions: message_mentions(item.content()),
        formatted: message_html(item.content()),
        readers: readers(item, own_user_id),
    }
}

/// Who has read up to `item`: see [`EventItem::readers`].
fn readers(item: &EventTimelineItem, own_user_id: &UserId) -> Vec<Reader> {
    let mut read: Vec<_> = item
        .read_receipts()
        .iter()
        .filter(|(user, _)| *user != own_user_id && *user != item.sender())
        .collect();
    read.sort_by_key(|(_, receipt)| std::cmp::Reverse(receipt.ts));
    read.into_iter()
        .map(|(user, _)| Reader {
            user_id: user.to_string(),
            display_name: None,
            avatar: None,
        })
        .collect()
}

/// The HTML of a text, notice or emote: see [`EventItem::formatted`].
fn message_html(content: &TimelineItemContent) -> Option<String> {
    html_of(content.as_message()?.msgtype())
}

/// The HTML of `msgtype`, when it is a text, notice or emote.
pub fn html_of(msgtype: &MessageType) -> Option<String> {
    let formatted = match msgtype {
        MessageType::Text(text) => text.formatted.as_ref(),
        MessageType::Notice(notice) => notice.formatted.as_ref(),
        MessageType::Emote(emote) => emote.formatted.as_ref(),
        _ => None,
    }?;
    (formatted.format == MessageFormat::Html).then(|| formatted.body.clone())
}

/// The mentions to draw in a text, notice or emote: see [`EventItem::mentions`].
fn message_mentions(content: &TimelineItemContent) -> Vec<Mention> {
    let Some(message) = content.as_message() else {
        return Vec::new();
    };
    let (body, formatted) = match message.msgtype() {
        MessageType::Text(text) => (&text.body, &text.formatted),
        MessageType::Notice(notice) => (&notice.body, &notice.formatted),
        MessageType::Emote(emote) => (&emote.body, &emote.formatted),
        _ => return Vec::new(),
    };
    let formatted = formatted.as_ref().map(|formatted| formatted.body.as_str());
    let room = message.mentions().is_some_and(|mentions| mentions.room);
    let body = crate::mentions::shown_body(body, formatted);
    crate::mentions::incoming_mentions(&body, formatted, room)
}

fn map_reply(details: &InReplyToDetails) -> ReplyQuote {
    let quoted = match &details.event {
        TimelineDetails::Ready(event) => Some(QuotedEvent {
            sender: Sender {
                avatar: None,
                user_id: event.sender.to_string(),
                display_name: match &event.sender_profile {
                    TimelineDetails::Ready(profile) => profile.display_name.clone(),
                    _ => None,
                },
            },
            content: map_content(&event.content, None).0,
            // The SDK keeps no word of it, so `quotes::Origins` finds out.
            decryption: Decryption::Plain,
        }),
        _ => None,
    };
    ReplyQuote {
        event_id: details.event_id.to_string(),
        quoted,
    }
}

/// Thread events loaded when a thread opens: enough to fill the panel.
const THREAD_FIRST_PAGE: u16 = 50;

/// Events asked for around the one a timeline opens at, half on either side: enough to fill the
/// view above and below it.
const CONTEXT_EVENTS: u16 = 40;

/// The root of the thread `event` replies in, from its relation, which is never encrypted.
fn thread_root_of(event: &Raw<AnySyncTimelineEvent>) -> Option<OwnedEventId> {
    #[derive(serde::Deserialize)]
    struct Content {
        #[serde(rename = "m.relates_to")]
        relates_to: Option<RelatesTo>,
    }
    #[derive(serde::Deserialize)]
    struct RelatesTo {
        rel_type: Option<String>,
        event_id: Option<OwnedEventId>,
    }
    let content = event.get_field::<Content>("content").ok().flatten()?;
    content
        .relates_to
        .filter(|relation| relation.rel_type.as_deref() == Some("m.thread"))?
        .event_id
}

/// Where a room's live timeline has the replies in its threads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Replies {
    /// Only in the thread, which its first message counts.
    #[default]
    InTheirThreads,
    /// Among the room's other messages too.
    InTheRoomToo,
}

impl From<bool> for Replies {
    /// Whether the replies in threads show among the messages.
    fn from(shown: bool) -> Self {
        if shown {
            Self::InTheRoomToo
        } else {
            Self::InTheirThreads
        }
    }
}

/// A room's live timeline, or one thread of it. Dropping it stops the background task.
pub struct TimelineHandle {
    timeline: Arc<Timeline>,
    room_id: String,
    session_id: CorrelationId,
    /// The first batch is a `Reset` with the current items.
    pub updates: ListUpdates<TimelineItem>,
    /// The event the account marked the room unread from, when it was opened with that mark.
    pub unread_from: Option<String>,
    /// How a live timeline shows replies in threads; `None` for a thread or an older part.
    replies: Option<Replies>,
    _task: TaskGuard,
    /// Fetches the keys of undecryptable messages from the key backup.
    _key_backfill: TaskGuard,
    /// Fetches the messages that replies answer, where they are not loaded.
    _quotes: TaskGuard,
}

impl std::fmt::Debug for TimelineHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TimelineHandle")
            .field("room_id", &self.room_id)
            .field("session_id", &self.session_id)
            .finish_non_exhaustive()
    }
}

impl TimelineHandle {
    /// Open the live timeline of `room`. Thread replies are left out; their roots count them,
    /// and [`Self::open_thread`] shows them.
    ///
    /// # Errors
    /// Returns [`TimelineError::Open`] when the SDK cannot build the timeline.
    pub async fn open(room: &Room, session_id: &CorrelationId) -> Result<Self, TimelineError> {
        Self::open_with(room, session_id, Replies::InTheirThreads, &MissedKeys::default()).await
    }

    /// [`Self::open`], with the replies in threads where `replies` says, and without asking the
    /// key backup for what `missed_keys` says it lacks.
    ///
    /// # Errors
    /// As [`Self::open`].
    #[tracing::instrument(name = "timeline.open", skip_all, fields(room_id = %room.room_id(), session_id = %session_id))]
    async fn open_with(
        room: &Room,
        session_id: &CorrelationId,
        replies: Replies,
        missed_keys: &MissedKeys,
    ) -> Result<Self, TimelineError> {
        let room_id = room.room_id().to_string();
        let timeline = room
            .timeline_builder()
            .with_focus(TimelineFocus::Live {
                hide_threaded_events: replies == Replies::InTheirThreads,
            })
            .track_read_marker_and_receipts(TimelineReadReceiptTracking::MessageLikeEvents)
            .build()
            .await
            .map_err(|source| TimelineError::Open {
                room_id: room_id.clone(),
                source,
            })?;
        let mut handle = Self::subscribe(timeline, room_id, session_id, missed_keys).await;
        handle.unread_from = unread_from(room).await;
        handle.replies = Some(replies);
        Ok(handle)
    }

    /// Start this live timeline again: the handle returned begins with a `Reset`, as a newly
    /// opened one does. Building a second timeline while this one is held would replay every
    /// event the room has in memory, which takes many seconds after its history was read.
    ///
    /// `None` when this is not a live timeline that shows `replies` this way.
    #[must_use]
    pub fn reopen(
        &self,
        replies: Replies,
        missed_keys: &MissedKeys,
    ) -> Option<impl Future<Output = Self> + use<>> {
        if self.replies != Some(replies) {
            return None;
        }
        let timeline = Arc::clone(&self.timeline);
        let room_id = self.room_id.clone();
        let session_id = self.session_id.clone();
        let missed_keys = missed_keys.clone();
        Some(async move {
            let room = timeline.room().clone();
            let mut handle = Self::follow(timeline, room_id, &session_id, &missed_keys).await;
            handle.unread_from = unread_from(&room).await;
            handle.replies = Some(replies);
            handle
        })
    }

    /// Open the thread of `room` that starts at `root_event_id`: the root, then its replies.
    /// The first page of the thread is loaded before this returns, since a thread timeline
    /// starts with only what the event cache holds. A failed load is logged and the thread
    /// shows what the cache has; sending replies into the thread still works.
    ///
    /// # Errors
    /// [`TimelineError::InvalidEventId`], or [`TimelineError::Open`] when the SDK cannot build
    /// the timeline.
    pub async fn open_thread(
        room: &Room,
        root_event_id: &str,
        session_id: &CorrelationId,
    ) -> Result<Self, TimelineError> {
        Self::open_thread_with(room, root_event_id, session_id, &MissedKeys::default()).await
    }

    #[tracing::instrument(name = "timeline.open_thread", skip_all, fields(room_id = %room.room_id(), root = root_event_id, session_id = %session_id))]
    async fn open_thread_with(
        room: &Room,
        root_event_id: &str,
        session_id: &CorrelationId,
        missed_keys: &MissedKeys,
    ) -> Result<Self, TimelineError> {
        let thread_root =
            EventId::parse(root_event_id).map_err(|source| TimelineError::InvalidEventId {
                event_id: root_event_id.to_owned(),
                source,
            })?;
        let room_id = room.room_id().to_string();
        let timeline = room
            .timeline_builder()
            .with_focus(TimelineFocus::Thread {
                thread_id: thread_root,
            })
            .build()
            .await
            .map_err(|source| TimelineError::Open {
                room_id: room_id.clone(),
                source,
            })?;
        let handle = Self::subscribe(timeline, room_id, session_id, missed_keys).await;
        if let Err(error) = handle.paginate_back(THREAD_FIRST_PAGE).await {
            tracing::warn!(error = %error, "loading the thread's first page failed");
        }
        Ok(handle)
    }

    /// [`Self::open_thread`] in the room `room_id` of `signed_in`'s account.
    ///
    /// # Errors
    /// [`TimelineError::InvalidRoomId`], [`TimelineError::UnknownRoom`], or as
    /// [`Self::open_thread`].
    pub async fn open_thread_by_id(
        signed_in: &SignedIn,
        room_id: &str,
        root_event_id: &str,
        session_id: &CorrelationId,
    ) -> Result<Self, TimelineError> {
        let id = RoomId::parse(room_id).map_err(|source| TimelineError::InvalidRoomId {
            room_id: room_id.to_owned(),
            source,
        })?;
        let room = signed_in
            .client
            .get_room(&id)
            .ok_or_else(|| TimelineError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        Self::open_thread_with(&room, root_event_id, session_id, &signed_in.missed_keys).await
    }

    /// Open the timeline of the room `room_id` around `event_id`: that event with about
    /// [`CONTEXT_EVENTS`] others. It gets no new events; [`TimelinePager::paginate_back`] and
    /// [`TimelinePager::paginate_forward`] load the ones on either side.
    ///
    /// Thread replies are left out of a room's timeline, so for one of those it opens around the
    /// thread's root, whose id is returned beside the handle.
    ///
    /// # Errors
    /// [`TimelineError::InvalidRoomId`], [`TimelineError::UnknownRoom`],
    /// [`TimelineError::InvalidEventId`], [`TimelineError::FindEvent`] when the homeserver does
    /// not give the event, or [`TimelineError::Open`].
    #[tracing::instrument(name = "timeline.open_at", skip_all, fields(room_id, event_id, session_id = %session_id))]
    pub async fn open_at(
        signed_in: &SignedIn,
        room_id: &str,
        event_id: &str,
        session_id: &CorrelationId,
    ) -> Result<(Self, Option<String>), TimelineError> {
        let id = RoomId::parse(room_id).map_err(|source| TimelineError::InvalidRoomId {
            room_id: room_id.to_owned(),
            source,
        })?;
        let target = EventId::parse(event_id).map_err(|source| TimelineError::InvalidEventId {
            event_id: event_id.to_owned(),
            source,
        })?;
        let room = signed_in
            .client
            .get_room(&id)
            .ok_or_else(|| TimelineError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        let event = room
            .load_or_fetch_event(&target, None)
            .await
            .map_err(|source| TimelineError::FindEvent {
                room_id: room_id.to_owned(),
                event_id: event_id.to_owned(),
                source: Box::new(source),
            })?;
        let thread_root = thread_root_of(event.raw());
        let timeline = room
            .timeline_builder()
            .with_focus(TimelineFocus::Event {
                target: thread_root.clone().unwrap_or(target),
                num_context_events: CONTEXT_EVENTS,
                thread_mode: TimelineEventFocusThreadMode::Automatic {
                    hide_threaded_events: true,
                },
            })
            .build()
            .await
            .map_err(|source| TimelineError::Open {
                room_id: room_id.to_owned(),
                source,
            })?;
        let handle = Self::subscribe(timeline, room_id.to_owned(), session_id, &signed_in.missed_keys).await;
        Ok((handle, thread_root.map(|root| root.to_string())))
    }

    /// Watch who else is typing in this room.
    #[must_use]
    pub fn typing(&self) -> crate::TypingWatch {
        crate::TypingWatch::watch(self.timeline.room())
    }

    /// Watch whose identity changed in this room.
    #[must_use]
    pub fn identity_changes(&self) -> crate::IdentityWatch {
        crate::IdentityWatch::watch(self.timeline.room())
    }

    async fn subscribe(
        timeline: Timeline,
        room_id: String,
        session_id: &CorrelationId,
        missed_keys: &MissedKeys,
    ) -> Self {
        #[cfg_attr(
            target_arch = "wasm32",
            allow(
                clippy::arc_with_non_send_sync,
                reason = "the SDK type is !Send on wasm32, where the pump runs on the one browser thread"
            )
        )]
        let timeline = Arc::new(timeline);
        Self::follow(timeline, room_id, session_id, missed_keys).await
    }

    /// Report the items of `timeline`, then each change to them.
    async fn follow(
        timeline: Arc<Timeline>,
        room_id: String,
        session_id: &CorrelationId,
        missed_keys: &MissedKeys,
    ) -> Self {
        let (items, stream) = timeline.subscribe().await;
        let (tx, rx) = mpsc::unbounded_channel();
        let (key_tx, key_rx) = mpsc::unbounded_channel();
        let (quote_tx, quote_rx) = mpsc::unbounded_channel();
        let room = timeline.room().clone();
        let origins = quotes::Origins::new(Arc::clone(&timeline));
        let task = spawn_guarded(forward_timeline(items, stream, origins.clone(), tx, key_tx, quote_tx));
        let quotes = spawn_guarded(quotes::fetch(quote_rx, origins));
        let key_backfill = spawn_guarded(key_backfill::fetch_sessions(key_rx, missed_keys.clone(), move |id| {
            let room = room.clone();
            async move { fetch_room_key(&room, &id).await }
        }));
        Self {
            timeline,
            room_id,
            session_id: session_id.clone(),
            updates: ListUpdates::new(rx),
            unread_from: None,
            replies: None,
            _task: task,
            _key_backfill: key_backfill,
            _quotes: quotes,
        }
    }

    /// Open the live timeline of the room `room_id` of `signed_in`'s account.
    ///
    /// # Errors
    /// [`TimelineError::InvalidRoomId`], [`TimelineError::UnknownRoom`] when the account has no
    /// such room, or [`TimelineError::Open`].
    pub async fn open_by_id(
        signed_in: &SignedIn,
        room_id: &str,
        session_id: &CorrelationId,
        replies: Replies,
    ) -> Result<Self, TimelineError> {
        let id = RoomId::parse(room_id).map_err(|source| TimelineError::InvalidRoomId {
            room_id: room_id.to_owned(),
            source,
        })?;
        let room = signed_in
            .client
            .get_room(&id)
            .ok_or_else(|| TimelineError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        Self::open_with(&room, session_id, replies, &signed_in.missed_keys).await
    }

    /// [`Self::open_by_id`], but a room the account has not synced yet is waited for, up to
    /// `wait`, instead of being reported missing at once.
    ///
    /// Right after sign-in the first sync has not delivered any room, so a request to open one
    /// (a link, a command) would otherwise fail for a room the account is in.
    ///
    /// # Errors
    /// As [`Self::open_by_id`]; [`TimelineError::UnknownRoom`] once `wait` has passed.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open_by_id_within(
        signed_in: &SignedIn,
        room_id: &str,
        session_id: &CorrelationId,
        replies: Replies,
        wait: std::time::Duration,
    ) -> Result<Self, TimelineError> {
        use tokio::sync::broadcast::error::RecvError;

        let id = RoomId::parse(room_id).map_err(|source| TimelineError::InvalidRoomId {
            room_id: room_id.to_owned(),
            source,
        })?;
        // Subscribe before looking, so a room that arrives in between wakes the wait.
        let mut updates = signed_in.client.subscribe_to_all_room_updates();
        let wait_for_room = async {
            loop {
                if let Some(room) = signed_in.client.get_room(&id) {
                    return Some(room);
                }
                // A lagged receiver missed updates, not the room: look again.
                if matches!(updates.recv().await, Err(RecvError::Closed)) {
                    return None;
                }
            }
        };
        let room = tokio::time::timeout(wait, wait_for_room)
            .await
            .ok()
            .flatten()
            .ok_or_else(|| TimelineError::UnknownRoom {
                room_id: room_id.to_owned(),
            })?;
        Self::open_with(&room, session_id, replies, &signed_in.missed_keys).await
    }

    /// Load up to `events` older events. Returns `true` when the start of the room is reached.
    ///
    /// # Errors
    /// Returns [`TimelineError::Paginate`] when the request fails.
    pub async fn paginate_back(&self, events: u16) -> Result<bool, TimelineError> {
        self.pager().paginate_back(events).await
    }

    /// A cheap, clonable way to load older events that does not borrow the handle, for
    /// callers that keep the handle behind a lock.
    #[must_use]
    pub fn pager(&self) -> TimelinePager {
        TimelinePager {
            timeline: Arc::clone(&self.timeline),
            room_id: self.room_id.clone(),
            session_id: self.session_id.clone(),
        }
    }

    /// A cheap, clonable way to send to this room that does not borrow the handle, for
    /// callers that keep the handle behind a lock.
    #[must_use]
    pub fn sender(&self) -> TimelineSender {
        TimelineSender {
            timeline: Arc::clone(&self.timeline),
            room_id: self.room_id.clone(),
            session_id: self.session_id.clone(),
        }
    }

    /// Send a plain-text message. It shows up at once as a local echo whose `send_state`
    /// goes `Sending` then `Sent`, or `Failed`.
    ///
    /// # Errors
    /// Returns [`TimelineError::Send`] when the message cannot even be queued.
    pub async fn send_text(&self, body: &str) -> Result<(), TimelineError> {
        self.sender().send_text(body).await
    }
}

/// Sends to one room's timeline. Independent of the [`TimelineHandle`] it came from, which can
/// be dropped first.
#[derive(Clone)]
pub struct TimelineSender {
    timeline: Arc<Timeline>,
    room_id: String,
    session_id: CorrelationId,
}

impl std::fmt::Debug for TimelineSender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TimelineSender")
            .field("room_id", &self.room_id)
            .finish_non_exhaustive()
    }
}

impl TimelineSender {
    /// Whether the message `event_id` is in this timeline, which is what the calls that change
    /// a message need.
    pub async fn has(&self, event_id: &str) -> bool {
        let Ok(event_id) = EventId::parse(event_id) else {
            return false;
        };
        self.timeline.item_by_event_id(&event_id).await.is_some()
    }

    /// Send a plain-text message; see [`TimelineHandle::send_text`].
    ///
    /// # Errors
    /// Returns [`TimelineError::Send`] when the message cannot even be queued.
    #[tracing::instrument(name = "timeline.send", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn send_text(&self, body: &str) -> Result<(), TimelineError> {
        self.send_mentioning(body, &[]).await
    }

    /// Send a text message that mentions `mentions` (see [`crate::mention_content`]); like
    /// [`Self::send_text`] otherwise. In a thread's timeline it goes to the thread.
    ///
    /// # Errors
    /// Returns [`TimelineError::Send`] when the message cannot even be queued.
    #[tracing::instrument(name = "timeline.send_mentioning", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id, mentions = mentions.len()))]
    pub async fn send_mentioning(
        &self,
        body: &str,
        mentions: &[crate::Mention],
    ) -> Result<(), TimelineError> {
        self.send_styled(body, mentions, crate::MessageStyle::Markdown, None)
            .await
    }

    /// Send a message that mentions `mentions` and goes as `style` says, answering
    /// `in_reply_to` if given; like [`Self::send_text`] otherwise.
    ///
    /// # Errors
    /// As [`Self::send_reply`].
    #[tracing::instrument(name = "timeline.send_styled", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id, mentions = mentions.len(), ?style))]
    pub async fn send_styled(
        &self,
        body: &str,
        mentions: &[crate::Mention],
        style: crate::MessageStyle,
        in_reply_to: Option<&str>,
    ) -> Result<(), TimelineError> {
        let mentions = crate::mentions::routed(&self.timeline.room().client(), mentions).await;
        let content = crate::mentions::styled_content(body, &mentions, style);
        let sent = if let Some(event_id) = in_reply_to {
            let event_id =
                EventId::parse(event_id).map_err(|source| TimelineError::InvalidEventId {
                    event_id: event_id.to_owned(),
                    source,
                })?;
            self.timeline
                .send_reply(content, event_id)
                .await
                .map(|_handle| ())
        } else {
            let content: RoomMessageEventContent = content.into();
            self.timeline.send(content.into()).await.map(|_handle| ())
        };
        sent.map_err(|source| TimelineError::Send {
            room_id: self.room_id.clone(),
            source,
        })
    }

    /// Send `sticker`; it shows up as a local echo like [`Self::send_text`].
    ///
    /// # Errors
    /// [`TimelineError::InvalidEventId`] when what it answers is not an event id;
    /// [`TimelineError::Send`] when it cannot even be queued.
    #[tracing::instrument(name = "timeline.send_sticker", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn send_sticker(&self, sticker: &crate::OutgoingSticker) -> Result<(), TimelineError> {
        let content = crate::stickers::sticker_content(sticker)?;
        let sent = self.timeline.send(content.into()).await;
        sent.map(|_handle| ()).map_err(|source| TimelineError::Send {
            room_id: self.room_id.clone(),
            source,
        })
    }

    /// Send a plain-text reply to the event `in_reply_to`. It shows up as a local echo like
    /// [`Self::send_text`], with [`EventItem::in_reply_to`] naming that event.
    ///
    /// # Errors
    /// [`TimelineError::InvalidEventId`] when `in_reply_to` is not an event id;
    /// [`TimelineError::Send`] when the reply cannot even be queued.
    #[tracing::instrument(name = "timeline.send_reply", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn send_reply(&self, body: &str, in_reply_to: &str) -> Result<(), TimelineError> {
        self.send_reply_mentioning(body, &[], in_reply_to).await
    }

    /// Send a reply that mentions `mentions`, as well as the replied-to sender as the SDK adds;
    /// like [`Self::send_reply`] otherwise.
    ///
    /// # Errors
    /// As [`Self::send_reply`].
    #[tracing::instrument(name = "timeline.send_reply_mentioning", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id, mentions = mentions.len()))]
    pub async fn send_reply_mentioning(
        &self,
        body: &str,
        mentions: &[crate::Mention],
        in_reply_to: &str,
    ) -> Result<(), TimelineError> {
        self.send_styled(
            body,
            mentions,
            crate::MessageStyle::Markdown,
            Some(in_reply_to),
        )
        .await
    }

    /// Upload `bytes` and send them as the file `filename`: a picture when the name says it
    /// is one, a file card otherwise, with `caption` under it and `details` along with it, as
    /// an answer to the event `in_reply_to` if one is given. It shows up at once as a local echo like
    /// [`Self::send_text`] while the upload runs.
    ///
    /// # Errors
    /// Returns [`TimelineError::SendFile`] when the file cannot even be queued, and
    /// [`TimelineError::InvalidEventId`] when `in_reply_to` is not an event id.
    #[tracing::instrument(name = "timeline.send_file", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id, bytes = bytes.len()))]
    pub async fn send_file(
        &self,
        filename: &str,
        bytes: Vec<u8>,
        mut details: MediaDetails,
        caption: Option<&str>,
        in_reply_to: Option<&str>,
    ) -> Result<(), TimelineError> {
        let config = AttachmentConfig {
            thumbnail: details.thumbnail(),
            info: Some(details.info(&mime_type(filename), bytes.len())),
            caption: caption.map(TextMessageEventContent::plain),
            ..AttachmentConfig::default()
        };
        self.send_attachment(filename, bytes, config, in_reply_to)
            .await
    }

    /// Send the Ogg file `bytes` as a voice message, as [`Self::send_file`] sends a file.
    ///
    /// # Errors
    /// As [`Self::send_file`].
    pub async fn send_voice(
        &self,
        filename: &str,
        bytes: Vec<u8>,
        note: VoiceNote,
        in_reply_to: Option<&str>,
    ) -> Result<(), TimelineError> {
        let steps = note.loudness.iter().copied();
        let info = BaseAudioInfo {
            duration: Some(note.length),
            size: UInt::try_from(bytes.len()).ok(),
            // The SDK counts from 0 to 1, and writes 0 to 1024.
            waveform: Some(steps.map(|step| f32::from(step) / 1024.0).collect()),
        };
        let config = AttachmentConfig {
            info: Some(AttachmentInfo::Voice(info)),
            ..AttachmentConfig::default()
        };
        self.send_attachment(filename, bytes, config, in_reply_to)
            .await
    }

    async fn send_attachment(
        &self,
        filename: &str,
        bytes: Vec<u8>,
        config: AttachmentConfig,
        in_reply_to: Option<&str>,
    ) -> Result<(), TimelineError> {
        let in_reply_to = in_reply_to
            .map(EventId::parse)
            .transpose()
            .map_err(|source| TimelineError::InvalidEventId {
                event_id: in_reply_to.unwrap_or_default().to_owned(),
                source,
            })?;
        let source = AttachmentSource::Data {
            bytes,
            filename: filename.to_owned(),
        };
        let config = AttachmentConfig {
            in_reply_to,
            ..config
        };
        self.timeline
            .send_attachment(source, mime_type(filename), config)
            .use_send_queue()
            .await
            .map_err(|source| TimelineError::SendFile {
                room_id: self.room_id.clone(),
                name: filename.to_owned(),
                source,
            })
    }

    /// Send the message queued as `transaction_id` again, after its send failed. It keeps its
    /// place before the messages written after it, which wait for it.
    ///
    /// # Errors
    /// [`TimelineError::NotQueued`] when no such message waits to be sent;
    /// [`TimelineError::Retry`] when the queue cannot be changed.
    #[tracing::instrument(name = "timeline.retry_send", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn retry_send(&self, transaction_id: &str) -> Result<(), TimelineError> {
        unsent::retry(self.timeline.room(), transaction_id).await
    }

    /// Drop the message queued as `transaction_id`, after its send failed, so it is never sent.
    ///
    /// # Errors
    /// [`TimelineError::NotQueued`] when no such message waits to be sent, as when it went out
    /// in the meantime; [`TimelineError::Discard`] when the queue cannot be changed.
    #[tracing::instrument(name = "timeline.delete_unsent", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn delete_unsent(&self, transaction_id: &str) -> Result<(), TimelineError> {
        unsent::delete(self.timeline.room(), transaction_id).await
    }

    /// Every version of the message `event_id`, newest first, asked of the homeserver.
    ///
    /// # Errors
    /// [`TimelineError::InvalidEventId`] for a malformed id; [`TimelineError::Edits`] when they
    /// cannot be fetched.
    #[tracing::instrument(name = "timeline.edits", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn edits(
        &self,
        event_id: &str,
    ) -> Result<Vec<crate::MessageVersion>, TimelineError> {
        crate::edits::message_edits(self.timeline.room(), event_id).await
    }

    /// The JSON of the message `event_id`, as it came: see [`crate::MessageSource`].
    ///
    /// # Errors
    /// [`TimelineError::InvalidEventId`] for a malformed id; [`TimelineError::NoSource`] when
    /// the message is not in the timeline or has not reached the server.
    #[tracing::instrument(name = "timeline.source", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn source(&self, event_id: &str) -> Result<crate::MessageSource, TimelineError> {
        crate::source::message_source(&self.timeline, event_id).await
    }

    /// Add this account's `key` reaction, such as "👍", to the event `event_id`, or take it
    /// back when it is already there. The change shows at once in
    /// [`EventItem::reactions`].
    ///
    /// # Errors
    /// [`TimelineError::InvalidEventId`] when `event_id` is not an event id;
    /// [`TimelineError::React`] when the event is not in the timeline or the reaction cannot
    /// be queued.
    #[tracing::instrument(name = "timeline.toggle_reaction", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn toggle_reaction(&self, event_id: &str, key: &str) -> Result<(), TimelineError> {
        let parsed = EventId::parse(event_id).map_err(|source| TimelineError::InvalidEventId {
            event_id: event_id.to_owned(),
            source,
        })?;
        let added = self
            .timeline
            .toggle_reaction(&TimelineEventItemId::EventId(parsed), key)
            .await
            .map_err(|source| TimelineError::React {
                room_id: self.room_id.clone(),
                event_id: event_id.to_owned(),
                key: key.to_owned(),
                source: Box::new(source),
            })?;
        tracing::debug!(added, "reaction toggled");
        Ok(())
    }

    /// Vote for `answers`, by id, in the poll `event_id`; they replace this account's earlier
    /// vote, and none at all takes it back. The change shows in the item's [`crate::Poll`].
    ///
    /// # Errors
    /// [`TimelineError::InvalidEventId`] when `event_id` is not an event id;
    /// [`TimelineError::Send`] when the vote cannot be queued.
    #[tracing::instrument(name = "timeline.vote", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn vote(&self, event_id: &str, answers: Vec<String>) -> Result<(), TimelineError> {
        crate::polls::vote(&self.timeline, event_id, answers).await
    }

    /// End the poll `event_id`: later votes do not count.
    ///
    /// # Errors
    /// As for [`Self::vote`].
    #[tracing::instrument(name = "timeline.end_poll", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn end_poll(&self, event_id: &str) -> Result<(), TimelineError> {
        crate::polls::end(&self.timeline, event_id).await
    }

    /// Start a poll. It shows at once as a local echo.
    ///
    /// # Errors
    /// [`TimelineError::PollAnswers`] without answers or with more than 20;
    /// [`TimelineError::Send`] when it cannot be queued.
    #[tracing::instrument(name = "timeline.create_poll", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn create_poll(&self, poll: &crate::NewPoll) -> Result<(), TimelineError> {
        crate::polls::create(&self.timeline, poll).await
    }

    /// Plan a call: a message with `plan`, which other clients show as `words`.
    ///
    /// # Errors
    /// [`TimelineError::PlanCall`] when it cannot be queued.
    #[tracing::instrument(name = "timeline.plan_call", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn plan_call(
        &self,
        plan: &crate::PlannedCall,
        words: &str,
    ) -> Result<(), TimelineError> {
        crate::planned_calls::plan(self.timeline.room(), plan, words).await
    }

    /// Tell the room whether this account is typing. Safe to call on every keystroke: the SDK
    /// sends at most one "typing" notice every few seconds, and the server ends it on its own
    /// when no new one follows.
    ///
    /// # Errors
    /// [`TimelineError::Typing`] when the notice cannot be sent.
    #[tracing::instrument(name = "timeline.set_typing", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn set_typing(&self, typing: bool) -> Result<(), TimelineError> {
        self.timeline
            .room()
            .typing_notice(typing)
            .await
            .map_err(|source| TimelineError::Typing {
                room_id: self.room_id.clone(),
                source,
            })
    }

    /// Replaces the text of a message this account sent. The timeline shows the new text, marked
    /// edited, once the edit is sent.
    ///
    /// People the message mentions, and rooms it links to, stay mentioned while their name still stands in the new text;
    /// the others are dropped. The edit notifies nobody the message already mentioned.
    ///
    /// # Errors
    /// [`TimelineError::InvalidEventId`] for a malformed id; [`TimelineError::Edit`] when the
    /// event is not in the timeline, cannot be edited (not this account's, not text), or the edit
    /// fails to send.
    #[tracing::instrument(name = "timeline.edit", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn edit(&self, event_id: &str, body: &str) -> Result<(), TimelineError> {
        let parsed = EventId::parse(event_id).map_err(|source| TimelineError::InvalidEventId {
            event_id: event_id.to_owned(),
            source,
        })?;
        let kept = self.kept_mentions(&parsed, body).await;
        self.timeline
            .edit(
                &TimelineEventItemId::EventId(parsed),
                EditedContent::RoomMessage(crate::mention_content(body, &kept)),
            )
            .await
            .map_err(|source| TimelineError::Edit {
                room_id: self.room_id.clone(),
                event_id: event_id.to_owned(),
                source,
            })?;
        tracing::debug!("message edited");
        Ok(())
    }

    /// The mentions of the message `event_id` that still stand in its new `body`. Nothing when
    /// the message is not in the timeline or is not text, and the edit then goes out with none.
    async fn kept_mentions(&self, event_id: &EventId, body: &str) -> Vec<crate::Mention> {
        let Some(item) = self.timeline.item_by_event_id(event_id).await else {
            return Vec::new();
        };
        let Some(message) = item.content().as_message() else {
            return Vec::new();
        };
        let MessageType::Text(text) = message.msgtype() else {
            return Vec::new();
        };
        let mentioned: Vec<_> = message
            .mentions()
            .map_or_default(|mentions| mentions.user_ids.iter().cloned().collect());
        let room = message.mentions().is_some_and(|mentions| mentions.room);
        let formatted = text
            .formatted
            .as_ref()
            .map_or("", |formatted| formatted.body.as_str());
        let links = crate::mentions::user_links(formatted);
        let links = mention_names::shown_links(self.timeline.room(), body, links).await;
        let kept = crate::mentions::kept_mentions(body, links, &mentioned, room);
        let kept = crate::mentions::with_kept_rooms(body, formatted, kept);
        crate::mentions::with_kept_emoji(body, formatted, kept)
    }

    /// Send the message `event_id` on to the room `to`, as it reads now: see
    /// [`crate::forwarded_content`]. Resolves once it is queued there.
    ///
    /// # Errors
    /// [`TimelineError::InvalidEventId`] or [`TimelineError::InvalidRoomId`] for a malformed id;
    /// [`TimelineError::UnknownRoom`] when this account is not in `to`;
    /// [`TimelineError::NotAMessage`] when the event is not a message in the timeline;
    /// [`TimelineError::Forward`] when it cannot even be queued.
    #[tracing::instrument(name = "timeline.forward", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id, to))]
    pub async fn forward(&self, event_id: &str, to: &str) -> Result<(), TimelineError> {
        crate::forward::forward(&self.timeline, event_id, to).await
    }

    /// Report the message `event_id` to the homeserver, for `reason`.
    ///
    /// # Errors
    /// [`TimelineError::InvalidEventId`] for a malformed id; [`TimelineError::Report`] when the
    /// server refuses or cannot be reached.
    #[tracing::instrument(name = "timeline.report", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn report(&self, event_id: &str, reason: Option<String>) -> Result<(), TimelineError> {
        let parsed = EventId::parse(event_id).map_err(|source| TimelineError::InvalidEventId {
            event_id: event_id.to_owned(),
            source,
        })?;
        self.timeline
            .room()
            .report_content(parsed, reason)
            .await
            .map(|_| ())
            .map_err(|source| TimelineError::Report {
                room_id: self.room_id.clone(),
                event_id: event_id.to_owned(),
                source,
            })
    }

    /// Deletes (redacts) a message, for `reason` if there is one, which everyone in the room
    /// can read, and with it the edits its sender made to it. The timeline shows it as deleted
    /// once the server has it.
    ///
    /// # Errors
    /// [`TimelineError::InvalidEventId`] for a malformed id; [`TimelineError::Redact`] when the
    /// event is not in the timeline or the server refuses, such as for someone else's message
    /// without the power to delete it; [`TimelineError::EditsLeft`] when the message is
    /// deleted and what it was edited to may still be on the server.
    #[tracing::instrument(name = "timeline.redact", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn redact(
        &self,
        event_id: &str,
        reason: Option<&str>,
    ) -> Result<(), TimelineError> {
        let parsed = EventId::parse(event_id).map_err(|source| TimelineError::InvalidEventId {
            event_id: event_id.to_owned(),
            source,
        })?;
        let room = self.timeline.room();
        let message = self.timeline.item_by_event_id(&parsed).await;
        // Asked for first: a homeserver may not say what belongs to a deleted event.
        let edits = match &message {
            Some(message) => Some(Edits::of(room, &parsed, message.sender()).await),
            None => None,
        };
        self.timeline
            .redact(&TimelineEventItemId::EventId(parsed), reason)
            .await
            .map_err(|source| TimelineError::Redact {
                room_id: self.room_id.clone(),
                event_id: event_id.to_owned(),
                source,
            })?;
        tracing::debug!("message deleted");
        let Some(edits) = edits else {
            return Ok(());
        };
        let edited = message.is_some_and(|message| {
            let message = message.content().as_message();
            message.is_some_and(matrix_sdk_ui::timeline::Message::is_edited)
        });
        // Not every homeserver can list them, and most messages have none.
        let known = edits.all || (edits.is_empty() && !edited);
        if edits.delete(room, reason).await && known {
            Ok(())
        } else {
            Err(TimelineError::EditsLeft {
                room_id: self.room_id.clone(),
                event_id: event_id.to_owned(),
            })
        }
    }

    /// Marks the thread this timeline shows read up to its newest reply, with a receipt for the
    /// thread alone. Resolves `false` when it was read already. With `private`, the receipt goes
    /// to the homeserver only, and nobody else is told.
    ///
    /// # Errors
    /// [`TimelineError::MarkRead`] when the request fails.
    #[tracing::instrument(name = "timeline.mark_thread_read", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn mark_thread_read(&self, private: bool) -> Result<bool, TimelineError> {
        self.timeline
            .mark_as_read(if private {
                ReceiptType::ReadPrivate
            } else {
                ReceiptType::Read
            })
            .await
            .map_err(|source| TimelineError::MarkRead {
                room_id: self.room_id.clone(),
                source,
            })
    }

    /// Marks the latest event in the room read: a public read receipt, which clears its
    /// unread counts once the homeserver has it, and the `m.fully_read` marker, which is where
    /// the "new messages" line goes next time the room is opened, here and in other clients.
    /// Both go in one request. Resolves `false` when there was no event to mark.
    ///
    /// With `private`, the receipt goes to the homeserver only: it clears the counts on this
    /// account's devices, and nobody else is told.
    ///
    /// # Errors
    /// [`TimelineError::MarkRead`] when the request fails.
    #[tracing::instrument(name = "timeline.mark_read", skip_all, fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn mark_read(&self, private: bool) -> Result<bool, TimelineError> {
        let had_events =
            read_to_end(&self.timeline, private)
                .await
                .map_err(|source| TimelineError::MarkRead {
                    room_id: self.room_id.clone(),
                    source,
                })?;
        tracing::debug!(had_events, "room marked read and fully read");
        Ok(had_events)
    }
}

/// Marks everything in `timeline`'s room read: the receipt and the `m.fully_read` marker, and
/// the user's own unread mark. A `private` receipt goes to the homeserver only. `false` when
/// there was no event to mark.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn read_to_end(timeline: &Timeline, private: bool) -> matrix_sdk::Result<bool> {
    let latest = timeline.latest_event_id().await;
    if let Some(latest) = latest.clone() {
        let marker = Receipts::new().fully_read_marker(latest.clone());
        let receipts = if private {
            marker.private_read_receipt(latest)
        } else {
            marker.public_read_receipt(latest)
        };
        // The timeline drops either part that would not move its marker forward.
        timeline.send_multiple_receipts(receipts).await?;
    }
    // The SDK clears the unread mark only along with a receipt it sends, and a room marked
    // unread by hand has often been read to its end already.
    timeline.room().set_unread_flag(false).await?;
    forget_unread_from(timeline.room()).await?;
    Ok(latest.is_some())
}

/// Loads older events into one room's timeline. Independent of the [`TimelineHandle`] it came
/// from, which can be dropped first.
#[derive(Clone)]
pub struct TimelinePager {
    timeline: Arc<Timeline>,
    room_id: String,
    session_id: CorrelationId,
}

impl std::fmt::Debug for TimelinePager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TimelinePager")
            .field("room_id", &self.room_id)
            .finish_non_exhaustive()
    }
}

impl TimelinePager {
    /// Load older events; see [`TimelineHandle::paginate_back`].
    ///
    /// # Errors
    /// Returns [`TimelineError::Paginate`] when the request fails.
    #[tracing::instrument(name = "timeline.paginate_back", skip(self), fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn paginate_back(&self, events: u16) -> Result<bool, TimelineError> {
        self.timeline
            .paginate_backwards(events)
            .await
            .map_err(|source| TimelineError::Paginate {
                room_id: self.room_id.clone(),
                source,
            })
    }

    /// Load up to `events` newer events into a timeline opened with
    /// [`TimelineHandle::open_at`]. Returns `true` when the newest of the room is reached, which
    /// a live timeline always has.
    ///
    /// # Errors
    /// Returns [`TimelineError::Paginate`] when the request fails.
    #[tracing::instrument(name = "timeline.paginate_forward", skip(self), fields(room_id = %self.room_id, session_id = %self.session_id))]
    pub async fn paginate_forward(&self, events: u16) -> Result<bool, TimelineError> {
        self.timeline
            .paginate_forwards(events)
            .await
            .map_err(|source| TimelineError::Paginate {
                room_id: self.room_id.clone(),
                source,
            })
    }
}

/// Fetch the key of Megolm session `session_id` in `room` from the key backup.
pub async fn fetch_room_key(room: &Room, session_id: &str) -> key_backfill::Fetched {
    match room
        .client()
        .encryption()
        .backups()
        .download_room_key(room.room_id(), session_id)
        .await
    {
        Ok(true) => key_backfill::Fetched::Imported,
        Ok(false) => key_backfill::Fetched::NoBackupKey,
        Err(error) if matches!(error.client_api_error_kind(), Some(ErrorKind::NotFound)) => {
            key_backfill::Fetched::NotInBackup
        }
        Err(_) => key_backfill::Fetched::Failed,
    }
}

/// The items a diff puts in the list.
fn inserted_items<T>(diff: &matrix_sdk_ui::eyeball_im::VectorDiff<T>) -> Vec<&T> {
    use matrix_sdk_ui::eyeball_im::VectorDiff;
    match diff {
        VectorDiff::Append { values } | VectorDiff::Reset { values } => values.iter().collect(),
        VectorDiff::PushFront { value }
        | VectorDiff::PushBack { value }
        | VectorDiff::Insert { value, .. }
        | VectorDiff::Set { value, .. } => vec![value],
        VectorDiff::Clear
        | VectorDiff::PopFront
        | VectorDiff::PopBack
        | VectorDiff::Remove { .. }
        | VectorDiff::Truncate { .. } => Vec::new(),
    }
}

/// Ask for the key of each undecryptable message among `items` not asked for before.
fn request_missing_keys<'a>(
    items: impl IntoIterator<Item = &'a Arc<matrix_sdk_ui::timeline::TimelineItem>>,
    asked: &mut key_backfill::AskedSessions,
    keys: &mpsc::UnboundedSender<String>,
) {
    let ids = items
        .into_iter()
        .filter_map(|item| item.as_event())
        .filter_map(|event| key_backfill::missing_session_id(event.content()));
    for id in asked.take_new(ids) {
        // The fetch task only stops with the handle, which stops this pump too.
        if keys.send(id).is_err() {
            break;
        }
    }
}

async fn forward_timeline(
    items: matrix_sdk_ui::eyeball_im::Vector<Arc<matrix_sdk_ui::timeline::TimelineItem>>,
    stream: impl futures_util::Stream<
        Item = Vec<
            matrix_sdk_ui::eyeball_im::VectorDiff<Arc<matrix_sdk_ui::timeline::TimelineItem>>,
        >,
    >,
    origins: quotes::Origins,
    tx: mpsc::UnboundedSender<Vec<ListDiff<TimelineItem>>>,
    keys: mpsc::UnboundedSender<String>,
    quotes: mpsc::UnboundedSender<quotes::Unfetched>,
) {
    use futures_util::future::{Fuse, FutureExt as _};
    use futures_util::stream::StreamExt as _;
    let room = origins.room().clone();
    let own_user_id = room.own_user_id().to_owned();
    let mut namer = mention_names::MentionNamer::new(room.clone());
    let members = Fuse::terminated();
    let stream = stream.fuse();
    futures_util::pin_mut!(members, stream);
    let mut asked = key_backfill::AskedSessions::default();
    let mut uploads = UploadSteps::default();
    request_missing_keys(&items, &mut asked, &keys);
    quotes::request(&items, &quotes);
    let mut diffs = vec![ListDiff::Reset {
        values: items
            .iter()
            .map(|item| map_timeline_item(item, &own_user_id))
            .collect(),
    }];
    loop {
        origins.tell(&mut diffs).await;
        if namer.name(&mut diffs).await {
            // In the background: messages show ids until the names are here.
            members.set(mention_names::fetch_members(room.clone()).fuse());
        }
        if tx.send(diffs).is_err() {
            return;
        }
        diffs = loop {
            futures_util::select! {
                batch = stream.next() => {
                    let Some(batch) = batch else {
                        return;
                    };
                    request_missing_keys(batch.iter().flat_map(inserted_items), &mut asked, &keys);
                    quotes::request(batch.iter().flat_map(inserted_items), &quotes);
                    let news: Vec<_> = batch
                        .into_iter()
                        .map(|diff| {
                            ListDiff::from(diff.map(|item| map_timeline_item(&item, &own_user_id)))
                        })
                        .filter(|diff| uploads.is_news(diff))
                        .collect();
                    if !news.is_empty() {
                        break news;
                    }
                }
                () = members => {
                    let updates = namer.members_fetched().await;
                    if !updates.is_empty() && tx.send(updates).is_err() {
                        return;
                    }
                }
            }
        };
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod voice_message_tests {
    use super::*;

    fn read(json: serde_json::Value) -> ItemContent {
        map_message(&serde_json::from_value(json).expect("a message"))
    }

    #[test]
    fn a_voice_message_keeps_its_length_and_shape() {
        let content = read(serde_json::json!({
            "msgtype": "m.audio",
            "body": "Voice message.ogg",
            "url": "mxc://example.org/voice",
            "info": { "duration": 1000, "mimetype": "audio/ogg", "size": 20 },
            "org.matrix.msc1767.audio": { "duration": 2500, "waveform": [0, 512, 9000] },
            "org.matrix.msc3245.voice": {},
        }));
        let ItemContent::Voice { size, length, loudness, .. } = content else {
            panic!("not a voice message: {content:?}");
        };
        assert_eq!(size, Some(20));
        assert_eq!(length, Some(std::time::Duration::from_millis(2500)));
        assert_eq!(loudness, [0, 512, 1024]);
    }

    #[test]
    fn a_video_keeps_its_picture_and_what_was_written_with_it() {
        let content = read(serde_json::json!({
            "msgtype": "m.video",
            "body": "Look at this",
            "filename": "clip.mp4",
            "url": "mxc://example.org/clip",
            "info": {
                "duration": 2500, "w": 64, "h": 48, "size": 20,
                "thumbnail_url": "mxc://example.org/poster",
            },
        }));
        let ItemContent::Video { name, caption, media, width, height, length, .. } = content else {
            panic!("not a video: {content:?}");
        };
        assert_eq!((name.as_str(), caption.as_deref()), ("clip.mp4", Some("Look at this")));
        assert!(media.has_thumbnail());
        assert_eq!((width, height), (Some(64), Some(48)));
        assert_eq!(length, Some(std::time::Duration::from_millis(2500)));

        let bare = read(serde_json::json!({
            "msgtype": "m.video",
            "body": "clip.mp4",
            "url": "mxc://example.org/clip",
        }));
        assert!(
            matches!(&bare, ItemContent::Video { caption: None, media, .. } if !media.has_thumbnail()),
            "{bare:?}"
        );
    }

    #[test]
    fn a_song_someone_shared_is_no_voice_message() {
        let content = read(serde_json::json!({
            "msgtype": "m.audio",
            "body": "song.mp3",
            "url": "mxc://example.org/song",
            "info": { "duration": 90_000 },
        }));
        let ItemContent::Audio { name, length, .. } = content else {
            panic!("not a song: {content:?}");
        };
        assert_eq!(name, "song.mp3");
        assert_eq!(length, Some(std::time::Duration::from_secs(90)));
    }
}
