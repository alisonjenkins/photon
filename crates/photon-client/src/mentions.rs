//! User mentions: the room's members to pick from, and the message content that mentions them.
//!
//! A mention follows the spec's [user mentions]: the person's name stays in the plain `body`,
//! the `formatted_body` links that name to `https://matrix.to/#/<user id>` (which other clients
//! show as a pill), and `m.mentions.user_ids` lists who is meant, which is what notifies them.
//! Every message carries `m.mentions`, empty when it mentions nobody, so servers know this
//! client marks mentions on purpose and do not guess them from the words of the body.
//!
//! [user mentions]: https://spec.matrix.org/v1.17/client-server-api/#user-and-room-mentions

use std::borrow::Cow;
use std::collections::HashMap;

use matrix_sdk::Client;
use matrix_sdk::RoomMemberships;
use matrix_sdk::ruma::events::Mentions;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation;
use matrix_sdk::ruma::html::{ElementData, Html, NodeRef};
use matrix_sdk::ruma::matrix_uri::MatrixId;
use matrix_sdk::ruma::{MatrixToUri, MatrixUri, OwnedUserId, RoomId, UserId};

use crate::SignedIn;
use crate::markdown;
use crate::markdown::Verbatim;

/// One mention in a message: whom it means, and where it sits in the body, as a byte range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mention {
    pub target: MentionTarget,
    pub start: usize,
    pub end: usize,
}

/// Whom a mention means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MentionTarget {
    /// One person, by user id.
    User(String),
    /// Everyone in the room (`@room`).
    Room,
    /// These people, by user id, under one name. Each is notified; the name links to nobody.
    Group(Vec<String>),
    /// Another room, by its `matrix.to` address. It notifies nobody.
    RoomLink(String),
    /// A picture in the text, not a person. It notifies nobody.
    Emoji(CustomEmoji),
}

/// A custom emoji to send in a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomEmoji {
    /// The `mxc:` address of its picture.
    pub address: String,
    /// Its name in its pack, without colons.
    pub name: String,
    /// What it shows, in words.
    pub says: String,
}

/// A joined member of a room, to offer when the user types `@`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomMember {
    pub user_id: String,
    /// The name they set in this room, if any.
    pub display_name: Option<String>,
    /// Their picture's `mxc://` URI, if they set one. Profile pictures are never encrypted.
    pub avatar: Option<String>,
    /// Their power level in this room; a room creator, who outranks every level, is
    /// [`i64::MAX`].
    pub power_level: i64,
}

impl RoomMember {
    pub(crate) fn from_sdk(member: &matrix_sdk::room::RoomMember) -> Self {
        Self {
            power_level: crate::moderation::number(member.power_level()),
            user_id: member.user_id().to_string(),
            display_name: member.display_name().map(ToOwned::to_owned),
            avatar: member.avatar_url().map(ToString::to_string),
        }
    }
}

/// Why a room's members were not read.
#[derive(Debug, thiserror::Error)]
pub enum MembersError {
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("the room's members could not be loaded")]
    Load(#[source] matrix_sdk::Error),
}

/// The joined members of `room_id`. The first call for a room may fetch them from the server;
/// later ones come from the store, kept current by sync.
///
/// # Errors
/// [`MembersError::UnknownRoom`] for a room this account does not know;
/// [`MembersError::Load`] when the members cannot be fetched.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.members", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn room_members(
    signed_in: &SignedIn,
    room_id: &str,
) -> Result<Vec<RoomMember>, MembersError> {
    let unknown = || MembersError::UnknownRoom {
        room_id: room_id.to_owned(),
    };
    let id = RoomId::parse(room_id).map_err(|_| unknown())?;
    let room = signed_in.client.get_room(&id).ok_or_else(unknown)?;
    let members = room
        .members(RoomMemberships::JOIN)
        .await
        .map_err(MembersError::Load)?;
    tracing::debug!(count = members.len(), "room members read");
    Ok(members
        .iter()
        .map(RoomMember::from_sdk)
        .collect())
}

/// What `@room` reads as in a message body.
const ROOM_TEXT: &str = "@room";

/// How a message's text goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MessageStyle {
    /// Something the sender does (`m.emote`).
    Action,
    /// With its Markdown as formatting.
    #[default]
    Markdown,
    /// As it is written.
    Plain,
    /// With its Markdown as formatting, and without notifying anyone (`m.notice`, which the
    /// default push rules never notify of). It names nobody in `m.mentions`; the names in it are
    /// links still.
    Silent,
}

/// The content of a text message whose `body` mentions `mentions`.
///
/// Markdown in it is sent formatted ([`crate::markdown`]); with neither that nor mentions it is
/// plain text. Mentions whose user id is not valid, whose range does not
/// fit the body, or that overlap an earlier one stay plain text. A room mention sets
/// `m.mentions.room` and stays plain text in the HTML: it has no link to make.
#[must_use]
pub fn mention_content(body: &str, mentions: &[Mention]) -> RoomMessageEventContentWithoutRelation {
    styled_content(body, mentions, MessageStyle::Markdown)
}

/// [`mention_content`], with the text going as `style` says.
pub fn styled_content(
    body: &str,
    mentions: &[Mention],
    style: MessageStyle,
) -> RoomMessageEventContentWithoutRelation {
    use RoomMessageEventContentWithoutRelation as Content;
    let valid = valid_mentions(body, mentions);
    let user_ids: Vec<OwnedUserId> = valid
        .iter()
        .flat_map(|(_, target)| match target {
            Valid::User(user_id) => std::slice::from_ref(user_id),
            Valid::Group(members) => members.as_slice(),
            Valid::Room | Valid::RoomLink(_) | Valid::Emoji(_) => &[],
        })
        .cloned()
        .collect();
    let links = valid.iter().any(|(_, target)| target.html("").is_some());
    let formatted = (style != MessageStyle::Plain)
        .then(|| markdown::html(body, verbatim(body, &valid)))
        .flatten()
        .or_else(|| links.then(|| mention_html(body, &valid)));
    let content = match (style, formatted) {
        (MessageStyle::Action, Some(html)) => Content::emote_html(body, html),
        (MessageStyle::Action, None) => Content::emote_plain(body),
        (MessageStyle::Silent, Some(html)) => Content::notice_html(body, html),
        (MessageStyle::Silent, None) => Content::notice_plain(body),
        (_, Some(html)) => Content::text_html(body, html),
        (_, None) => Content::text_plain(body),
    };
    if style == MessageStyle::Silent {
        return content.add_mentions(Mentions::new());
    }
    let mut marked = Mentions::with_user_ids(user_ids);
    marked.room = valid.iter().any(|(_, target)| *target == Valid::Room);
    content.add_mentions(marked)
}

/// A mention that can go out: a parsed user id, the room, some of its people, or the address of another.
#[derive(Debug, PartialEq, Eq)]
enum Valid<'a> {
    User(OwnedUserId),
    Room,
    Group(Vec<OwnedUserId>),
    RoomLink(MatrixToUri),
    Emoji(&'a CustomEmoji),
}

/// The mentions that can go out, in body order, each with its parsed target.
fn valid_mentions<'a>(body: &str, mentions: &'a [Mention]) -> Vec<(&'a Mention, Valid<'a>)> {
    let mut sorted: Vec<&Mention> = mentions.iter().collect();
    sorted.sort_by_key(|mention| mention.start);
    let mut valid = Vec::new();
    let mut taken = 0;
    for mention in sorted {
        let fits = mention.start >= taken
            && mention.start < mention.end
            && body.get(mention.start..mention.end).is_some();
        let target = match &mention.target {
            MentionTarget::User(user_id) => match UserId::parse(user_id.as_str()) {
                Ok(user_id) => Valid::User(user_id),
                Err(_) => continue,
            },
            MentionTarget::Room => Valid::Room,
            MentionTarget::Group(members) => Valid::Group(
                members
                    .iter()
                    .filter_map(|member| UserId::parse(member.as_str()).ok())
                    .collect(),
            ),
            MentionTarget::RoomLink(href) => match room_of(href) {
                Some(room) => Valid::RoomLink(room),
                None => continue,
            },
            MentionTarget::Emoji(emoji) if emoji.address.starts_with("mxc://") => Valid::Emoji(emoji),
            MentionTarget::Emoji(_) => continue,
        };
        if fits {
            taken = mention.end;
            valid.push((mention, target));
        }
    }
    valid
}

/// The people, rooms and emoji in `mentions` as the HTML they become, kept out of the Markdown around them.
fn verbatim(body: &str, mentions: &[(&Mention, Valid<'_>)]) -> Vec<Verbatim> {
    mentions
        .iter()
        .filter_map(|(mention, target)| {
            let text = body.get(mention.start..mention.end).unwrap_or_default();
            Some(Verbatim {
                start: mention.start,
                end: mention.end,
                html: Some(target.html(text)?),
            })
        })
        .collect()
}

impl Valid<'_> {
    /// What stands for `text` in the HTML, if not the text itself.
    fn html(&self, text: &str) -> Option<String> {
        let mut html = String::new();
        if let Self::Emoji(emoji) = self {
            push_emoji(&mut html, emoji);
        } else {
            push_link(&mut html, &self.uri()?, text);
        }
        Some(html)
    }

    /// The address its name links to, if it does.
    fn uri(&self) -> Option<MatrixToUri> {
        match self {
            Self::User(user_id) => Some(user_id.matrix_to_uri()),
            Self::Room | Self::Group(_) | Self::Emoji(_) => None,
            Self::RoomLink(room) => Some(room.clone()),
        }
    }
}

/// A custom emoji as MSC2545 writes one. The height is for apps that know no such emoji.
fn push_emoji(html: &mut String, emoji: &CustomEmoji) {
    for (before, value) in [
        ("<img data-mx-emoticon src=\"", &emoji.address),
        ("\" alt=\"", &emoji.says),
        ("\" title=\"", &emoji.name),
    ] {
        html.push_str(before);
        push_escaped(html, value);
    }
    html.push_str("\" height=\"32\" />");
}

fn push_link(html: &mut String, uri: &MatrixToUri, text: &str) {
    html.push_str("<a href=\"");
    push_escaped(html, &uri.to_string());
    html.push_str("\">");
    push_escaped(html, text);
    html.push_str("</a>");
}

/// The HTML body: the text escaped, line breaks as `<br>`, each person and room a `matrix.to` link
/// and each custom emoji a picture.
fn mention_html(body: &str, mentions: &[(&Mention, Valid<'_>)]) -> String {
    let mut html = String::with_capacity(body.len().saturating_mul(2));
    let mut at = 0;
    for (mention, target) in mentions {
        push_escaped(&mut html, body.get(at..mention.start).unwrap_or_default());
        let text = body.get(mention.start..mention.end).unwrap_or_default();
        match target.html(text) {
            Some(made) => html.push_str(&made),
            None => push_escaped(&mut html, text),
        }
        at = mention.end;
    }
    push_escaped(&mut html, body.get(at..).unwrap_or_default());
    html
}

fn push_escaped(html: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '"' => html.push_str("&quot;"),
            '\'' => html.push_str("&#39;"),
            '\n' => html.push_str("<br>"),
            other => html.push(other),
        }
    }
}

/// The mentions an edit keeps: each person in `links`, the links of the message's current
/// formatted body ([`user_links`]), and listed in its `mentioned` users, whose link text still stands as a whole word in
/// `new_body`. Each link keeps at most one place, the first one not already kept. When the
/// message mentioned the `room`, the first free `@room` in `new_body` keeps that.
#[must_use]
pub fn kept_mentions(
    new_body: &str,
    links: Vec<(OwnedUserId, String)>,
    mentioned: &[OwnedUserId],
    room: bool,
) -> Vec<Mention> {
    let mentioned_links = links
        .into_iter()
        .filter(|(user_id, _)| mentioned.contains(user_id));
    place_mentions(new_body, mentioned_links, room)
}

/// The mentions to draw in a received message's `body`: each person its `formatted` body
/// links, at the first free place the link's text stands as a whole word, and the first free
/// `@room` when the message notifies the `room`. Sorted by place.
#[must_use]
pub fn incoming_mentions(body: &str, formatted: Option<&str>, room: bool) -> Vec<Mention> {
    let links = formatted.map(user_links).unwrap_or_default();
    place_mentions(body, links, room)
}

/// `body` as it reads on screen: each Markdown link to a person that `formatted` also links,
/// such as `[Bob](https://matrix.to/#/@bob:example.org)`, is just the name.
///
/// Some clients write a mention that way in the plain body. The name put in is the one
/// `formatted` shows, so [`incoming_mentions`] finds it. Links to anything else, and links
/// `formatted` does not have (someone quoting the Markdown itself), stay as written.
#[must_use]
pub fn shown_body<'a>(body: &'a str, formatted: Option<&str>) -> Cow<'a, str> {
    if !body.contains(LINK_MIDDLE) {
        return Cow::Borrowed(body);
    }
    let mut people = formatted.map(user_links).unwrap_or_default();
    let mut shown = String::with_capacity(body.len());
    let mut at = 0;
    for (middle, _) in body.match_indices(LINK_MIDDLE) {
        let Some((user_id, end)) = markdown_target(body, middle) else {
            continue;
        };
        let Some(next) = people.iter().position(|(person, _)| *person == user_id) else {
            continue;
        };
        let before = body.get(at..middle).unwrap_or_default();
        let name = people.get(next).map_or("", |(_, name)| name.as_str());
        // The name may hold a `[` of its own; a label written otherwise starts at the last one.
        let label = before
            .strip_suffix(name)
            .and_then(|rest| rest.strip_suffix('['))
            .or_else(|| before.rsplit_once('[').map(|(rest, _)| rest));
        let Some(plain) = label else {
            continue;
        };
        shown.push_str(plain);
        shown.push_str(name);
        at = end;
        people.remove(next);
    }
    if at == 0 {
        return Cow::Borrowed(body);
    }
    shown.push_str(body.get(at..).unwrap_or_default());
    Cow::Owned(shown)
}

/// What stands between the label and the address of a Markdown link.
const LINK_MIDDLE: &str = "](";

/// The person the Markdown link whose [`LINK_MIDDLE`] is at `middle` names, and where the
/// link ends in `body`. `None` when it links to anything else.
fn markdown_target(body: &str, middle: usize) -> Option<(OwnedUserId, usize)> {
    let start = middle.checked_add(LINK_MIDDLE.len())?;
    let rest = body.get(start..)?;
    // An address does not run into the next link, so each part of the body is read once.
    let own = rest.split_once(LINK_MIDDLE).map_or(rest, |(own, _)| own);
    let (href, _) = own.split_once(')')?;
    let end = start.checked_add(href.len())?.checked_add(1)?;
    let bare = href
        .strip_prefix('<')
        .and_then(|href| href.strip_suffix('>'))
        .unwrap_or(href);
    Some((user_of(bare)?, end))
}

/// Each linked person at the first free place its link text stands as a whole word in `body`,
/// and the first free `@room` when `room`. Sorted by place.
fn place_mentions(
    body: &str,
    links: impl IntoIterator<Item = (OwnedUserId, String)>,
    room: bool,
) -> Vec<Mention> {
    let mut placed: Vec<Mention> = Vec::new();
    // Where the search for each text goes on: the places before it are taken for good.
    let mut searched: HashMap<String, usize> = HashMap::new();
    let free = |placed: &[Mention], (start, end): (usize, usize)| {
        placed.iter().all(|p| end <= p.start || start >= p.end)
    };
    for (user_id, text) in links {
        let from = searched.get(&text).copied().unwrap_or_default();
        let place = whole_word_places(body, &text)
            .skip_while(|&(start, _)| start < from)
            .find(|&range| free(&placed, range));
        searched.insert(text, place.map_or(body.len(), |(_, end)| end));
        if let Some((start, end)) = place {
            placed.push(Mention {
                target: MentionTarget::User(user_id.to_string()),
                start,
                end,
            });
        }
    }
    if room {
        let place = whole_word_places(body, ROOM_TEXT).find(|&range| free(&placed, range));
        if let Some((start, end)) = place {
            placed.push(Mention {
                target: MentionTarget::Room,
                start,
                end,
            });
        }
    }
    placed.sort_by_key(|mention| mention.start);
    placed
}

/// The links to users in an HTML body, in document order: whom each names and its text.
/// Links by `matrix.to` URL and `matrix:` URI both count; links to rooms, events or other sites
/// do not.
pub fn user_links(html: &str) -> Vec<(OwnedUserId, String)> {
    let mut links = Vec::new();
    collect_links(Html::parse(html).children(), user_of, &mut links);
    links
}

/// The links to rooms in an HTML body, in document order: the address of each and its text.
fn room_links(html: &str) -> Vec<(String, String)> {
    let mut links = Vec::new();
    let address = |href: &str| room_of(href).map(|uri| uri.to_string());
    collect_links(Html::parse(html).children(), address, &mut links);
    links
}

/// The links whose address is one `read` takes, and what it makes of each.
fn collect_links<T>(
    nodes: impl Iterator<Item = NodeRef>,
    read: impl Fn(&str) -> Option<T> + Copy,
    links: &mut Vec<(T, String)>,
) {
    for node in nodes {
        let named = node.as_element().and_then(address).and_then(|href| read(&href));
        if let Some(named) = named {
            let mut text = String::new();
            push_text(&node, &mut text);
            if !text.is_empty() {
                links.push((named, text));
            }
        } else {
            collect_links(node.children(), read, links);
        }
    }
}

fn address(element: &ElementData) -> Option<String> {
    if &*element.name.local != "a" {
        return None;
    }
    let attrs = element.attrs.borrow();
    let href = attrs.iter().find(|attr| &*attr.name.local == "href")?;
    Some(href.value.to_string())
}

/// `href`, when it is the `matrix.to` address of a room and not of a message in it.
fn room_of(href: &str) -> Option<MatrixToUri> {
    MatrixToUri::parse(href)
        .ok()
        .filter(|uri| matches!(uri.id(), MatrixId::Room(_) | MatrixId::RoomAlias(_)))
}

/// `mentions` with the address of each room `client` knows made one that reaches it from any
/// server: its alias when it has one, else its id and the servers its members are on.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn routed(client: &Client, mentions: &[Mention]) -> Vec<Mention> {
    let mut routed = mentions.to_vec();
    for mention in &mut routed {
        let MentionTarget::RoomLink(href) = &mut mention.target else {
            continue;
        };
        let Some(room) = room_of(href).and_then(|uri| match uri.id() {
            MatrixId::Room(id) => client.get_room(id),
            _ => None,
        }) else {
            continue;
        };
        match room.matrix_to_permalink().await {
            Ok(uri) => *href = uri.to_string(),
            Err(error) => tracing::warn!(%error, "a room's link goes out without its servers"),
        }
    }
    routed
}

/// `kept`, and each custom emoji of a message's `formatted` body whose name still stands between
/// colons in its `new_body`, wherever it does. Sorted by place.
pub fn with_kept_emoji(new_body: &str, formatted: &str, mut kept: Vec<Mention>) -> Vec<Mention> {
    let mut found = Vec::new();
    collect_emoji(Html::parse(formatted).children(), &mut found);
    for emoji in found {
        let text = format!(":{}:", emoji.name);
        for (start, _) in new_body.match_indices(&text) {
            let end = start.saturating_add(text.len());
            if kept.iter().all(|k| end <= k.start || start >= k.end) {
                kept.push(Mention {
                    target: MentionTarget::Emoji(emoji.clone()),
                    start,
                    end,
                });
            }
        }
    }
    kept.sort_by_key(|mention| mention.start);
    kept
}

/// The custom emoji under `nodes`, those with a name to find them by.
fn collect_emoji(nodes: impl Iterator<Item = NodeRef>, found: &mut Vec<CustomEmoji>) {
    for node in nodes {
        let emoji = node.as_element().and_then(emoji_of);
        if let Some(emoji) = emoji.filter(|emoji| !found.contains(emoji)) {
            found.push(emoji);
        }
        collect_emoji(node.children(), found);
    }
}

fn emoji_of(element: &ElementData) -> Option<CustomEmoji> {
    if &*element.name.local != "img" {
        return None;
    }
    let attrs = element.attrs.borrow();
    let value = |name: &str| {
        let attr = attrs.iter().find(|attr| &*attr.name.local == name)?;
        Some(attr.value.to_string())
    };
    value("data-mx-emoticon")?;
    let name = value("title").filter(|name| !name.is_empty())?;
    let name = name.trim_matches(':').to_owned();
    Some(CustomEmoji {
        address: value("src").filter(|src| src.starts_with("mxc://"))?,
        says: value("alt").unwrap_or_else(|| name.clone()),
        name,
    })
}

/// `kept`, and each room linked in a message's `formatted` body whose link text still stands
/// as a whole word in its `new_body`. Sorted by place.
pub fn with_kept_rooms(new_body: &str, formatted: &str, mut kept: Vec<Mention>) -> Vec<Mention> {
    for (href, text) in room_links(formatted) {
        let place = whole_word_places(new_body, &text)
            .find(|(start, end)| kept.iter().all(|k| *end <= k.start || *start >= k.end));
        if let Some((start, end)) = place {
            kept.push(Mention {
                target: MentionTarget::RoomLink(href),
                start,
                end,
            });
        }
    }
    kept.sort_by_key(|mention| mention.start);
    kept
}

/// The person a `matrix.to` URL or `matrix:` URI names.
fn user_of(href: &str) -> Option<OwnedUserId> {
    let id = MatrixToUri::parse(href)
        .map(|uri| uri.id().clone())
        .or_else(|_| MatrixUri::parse(href).map(|uri| uri.id().clone()))
        .ok()?;
    match id {
        MatrixId::User(user_id) => Some(user_id),
        _ => None,
    }
}

fn push_text(node: &NodeRef, text: &mut String) {
    if let Some(own) = node.as_text() {
        text.push_str(&own.borrow());
    }
    for child in node.children() {
        push_text(&child, text);
    }
}

/// Where `word` stands in `body` with no letter or digit right before or after it, as byte
/// ranges in body order.
fn whole_word_places<'a>(
    body: &'a str,
    word: &'a str,
) -> impl Iterator<Item = (usize, usize)> + 'a {
    body.match_indices(word).filter_map(move |(start, found)| {
        let end = start.checked_add(found.len())?;
        let before = body.get(..start)?.chars().next_back();
        let after = body.get(end..)?.chars().next();
        let bounded = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        (bounded(before) && bounded(after)).then_some((start, end))
    })
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::string_slice
)]
mod tests {
    use matrix_sdk::ruma::{OwnedUserId, owned_user_id};

    use super::{
        CustomEmoji, Mention, MentionTarget, MessageStyle, incoming_mentions, kept_mentions, shown_body,
        styled_content,
    };

    const ALICE_LINK: &str = "<a href=\"https://matrix.to/#/@alice:example.org\">Alice</a>";
    const BOB_LINK: &str = "<a href=\"https://matrix.to/#/@bob:example.org\">Bob</a>";

    fn links(html: &str) -> Vec<(OwnedUserId, String)> {
        super::user_links(html)
    }

    fn alice() -> OwnedUserId {
        owned_user_id!("@alice:example.org")
    }

    fn bob() -> OwnedUserId {
        owned_user_id!("@bob:example.org")
    }

    fn at(user_id: &str, body: &str, from: usize, name: &str) -> Mention {
        let start = body[from..].find(name).unwrap() + from;
        Mention {
            target: MentionTarget::User(user_id.to_owned()),
            start,
            end: start + name.len(),
        }
    }

    #[test]
    fn a_style_says_the_kind_of_message_and_whether_markdown_counts() {
        let sent = |style| {
            let content = styled_content("*waves*", &[], style);
            serde_json::to_value(content).unwrap()
        };
        let action = sent(MessageStyle::Action);
        assert_eq!(action["msgtype"], "m.emote");
        assert!(action["formatted_body"].as_str().unwrap().contains("<em>"));
        assert_eq!(sent(MessageStyle::Markdown)["msgtype"], "m.text");
        let plain = sent(MessageStyle::Plain);
        assert_eq!(plain["body"], "*waves*");
        assert!(plain.get("formatted_body").is_none());
    }

    #[test]
    fn a_silent_message_is_a_notice_that_mentions_nobody() {
        let body = "*psst* Bob";
        let mentions = [at("@bob:example.org", body, 0, "Bob")];
        let content = styled_content(body, &mentions, MessageStyle::Silent);
        let sent = serde_json::to_value(content).unwrap();
        assert_eq!(sent["msgtype"], "m.notice");
        assert_eq!(sent["m.mentions"], serde_json::json!({}));
        let html = sent["formatted_body"].as_str().unwrap();
        assert!(html.contains("<em>psst</em>"), "{html}");
        assert!(html.contains(BOB_LINK), "{html}");
    }

    fn cat(body: &str, address: &str) -> Mention {
        let start = body.find(":cat:").unwrap();
        Mention {
            target: MentionTarget::Emoji(CustomEmoji {
                address: address.to_owned(),
                name: "cat".to_owned(),
                says: "a \"cat\" <3".to_owned(),
            }),
            start,
            end: start + 5,
        }
    }

    #[test]
    fn a_custom_emoji_goes_out_as_a_picture_and_its_name() {
        let body = "**hi** :cat:";
        let content = super::mention_content(body, &[cat(body, "mxc://x.org/cat")]);
        assert_eq!(content.mentions.unwrap().user_ids.len(), 0);
        let sent = serde_json::to_value(content.msgtype).unwrap();
        assert_eq!(sent["body"], body);
        let html = sent["formatted_body"].as_str().unwrap();
        assert!(html.contains("<strong>hi</strong>"), "{html}");
        let picture = "<img data-mx-emoticon src=\"mxc://x.org/cat\" \
                       alt=\"a &quot;cat&quot; &lt;3\" title=\"cat\" height=\"32\" />";
        assert!(html.contains(picture), "{html}");
    }

    #[test]
    fn a_picture_from_the_web_is_not_sent_as_an_emoji() {
        let content = super::mention_content(":cat:", &[cat(":cat:", "https://x.org/cat")]);
        let sent = serde_json::to_value(content.msgtype).unwrap();
        assert!(!sent.to_string().contains("x.org"), "{sent}");
    }

    #[test]
    fn an_edit_keeps_the_custom_emoji_still_named() {
        let html = "<img data-mx-emoticon src=\"mxc://x.org/cat\" alt=\"a &quot;cat&quot; &lt;3\" \
                    title=\":cat:\"><img data-mx-emoticon src=\"mxc://x.org/dog\" title=\"dog\">\
                    <img src=\"mxc://x.org/no\" title=\"no\">";
        let body = "a :cat: no more dog :no:";
        let kept = super::with_kept_emoji(body, html, Vec::new());
        assert_eq!(kept, [cat(body, "mxc://x.org/cat")]);
    }

    #[test]
    fn a_group_mentions_each_of_its_people_and_links_to_nobody() {
        let body = "@Raiders, tonight?";
        let raiders = Mention {
            target: MentionTarget::Group(vec![
                alice().to_string(),
                "nobody".to_owned(),
                bob().to_string(),
            ]),
            start: 0,
            end: 8,
        };
        let content = super::mention_content(body, &[raiders, at(alice().as_str(), body, 10, "tonight")]);
        let mentioned = content.mentions.unwrap().user_ids;
        assert_eq!(mentioned.into_iter().collect::<Vec<_>>(), [alice(), bob()]);
        let sent = serde_json::to_value(content.msgtype).unwrap();
        let html = sent.get("formatted_body").and_then(|html| html.as_str());
        assert!(html.is_some_and(|html| html.starts_with("@Raiders, <a ")), "{sent}");
    }

    #[test]
    fn a_name_still_in_the_new_body_keeps_its_mention() {
        let html = format!("hi {ALICE_LINK} and {BOB_LINK}");
        let body = "hello Alice and Bob!";
        assert_eq!(
            kept_mentions(body, links(&html), &[alice(), bob()], false),
            vec![
                at("@alice:example.org", body, 0, "Alice"),
                at("@bob:example.org", body, 0, "Bob"),
            ]
        );
    }

    #[test]
    fn a_name_taken_out_of_the_body_drops_its_mention() {
        let html = format!("hi {ALICE_LINK} and {BOB_LINK}");
        let body = "hello Bob";
        assert_eq!(
            kept_mentions(body, links(&html), &[alice(), bob()], false),
            vec![at("@bob:example.org", body, 0, "Bob")]
        );
    }

    #[test]
    fn a_name_inside_a_longer_word_is_not_kept() {
        let html = format!("hi {BOB_LINK}");
        assert!(kept_mentions("hi Bobby", links(&html), &[bob()], false).is_empty());
        assert!(kept_mentions("hi aBob", links(&html), &[bob()], false).is_empty());
    }

    #[test]
    fn a_link_to_someone_not_mentioned_is_not_kept() {
        let html = format!("hi {ALICE_LINK} and {BOB_LINK}");
        let body = "hi Alice and Bob";
        assert_eq!(
            kept_mentions(body, links(&html), &[bob()], false),
            vec![at("@bob:example.org", body, 0, "Bob")]
        );
    }

    #[test]
    fn no_formatted_body_keeps_nothing() {
        assert!(kept_mentions("hi Bob", Vec::new(), &[bob()], false).is_empty());
    }

    #[test]
    fn the_same_person_twice_keeps_both_places() {
        let html = format!("{BOB_LINK} and {BOB_LINK}");
        let body = "Bob, Bob";
        assert_eq!(
            kept_mentions(body, links(&html), &[bob()], false),
            vec![
                at("@bob:example.org", body, 0, "Bob"),
                at("@bob:example.org", body, 1, "Bob"),
            ]
        );
    }

    #[test]
    fn non_ascii_names_and_escaped_text_land_on_their_bytes() {
        let html = "à <a href=\"https://matrix.to/#/@zoe:example.org\">Zoë &amp; co</a>";
        let body = "ça va, Zoë & co?";
        assert_eq!(
            kept_mentions(
                body,
                links(html),
                &[owned_user_id!("@zoe:example.org")],
                false
            ),
            vec![at("@zoe:example.org", body, 0, "Zoë & co")]
        );
    }

    #[test]
    fn links_to_rooms_or_other_sites_are_not_mentions() {
        let html = "<a href=\"https://matrix.to/#/#room:example.org\">Bob</a> \
                    <a href=\"https://example.org/@bob:example.org\">Bob</a>";
        assert!(kept_mentions("Bob Bob", links(html), &[bob()], false).is_empty());
    }

    #[test]
    fn a_room_mention_still_in_the_body_is_kept_beside_a_person() {
        let html = format!("@room and {BOB_LINK}");
        let body = "hey @room, Bob";
        assert_eq!(
            kept_mentions(body, links(&html), &[bob()], true),
            vec![
                Mention {
                    target: MentionTarget::Room,
                    start: 4,
                    end: 9,
                },
                at("@bob:example.org", body, 0, "Bob"),
            ]
        );
    }

    #[test]
    fn a_room_mention_needs_the_room_marked_and_a_whole_at_room() {
        assert!(kept_mentions("hey @room", Vec::new(), &[], false).is_empty());
        assert!(kept_mentions("hey @roomy", Vec::new(), &[], true).is_empty());
        assert!(kept_mentions("hey room", Vec::new(), &[], true).is_empty());
        assert_eq!(
            kept_mentions("@room", Vec::new(), &[], true),
            vec![Mention {
                target: MentionTarget::Room,
                start: 0,
                end: 5,
            }]
        );
    }

    #[test]
    fn a_received_message_draws_each_person_it_links() {
        let body = "hi Alice and Bob";
        let html = format!("hi {ALICE_LINK} and {BOB_LINK}");
        assert_eq!(
            incoming_mentions(body, Some(&html), false),
            vec![
                at("@alice:example.org", body, 0, "Alice"),
                at("@bob:example.org", body, 0, "Bob"),
            ]
        );
    }

    #[test]
    fn a_received_link_whose_text_is_not_in_the_body_draws_nothing() {
        let html = format!("hi {ALICE_LINK}");
        assert!(incoming_mentions("hi there", Some(&html), false).is_empty());
        assert!(incoming_mentions("hi Alicea", Some(&html), false).is_empty());
    }

    #[test]
    fn a_received_room_mention_is_drawn_only_when_the_room_is_notified() {
        assert!(incoming_mentions("ping @room", None, false).is_empty());
        assert_eq!(
            incoming_mentions("ping @room", None, true),
            vec![Mention {
                target: MentionTarget::Room,
                start: 5,
                end: 10,
            }]
        );
    }

    #[test]
    fn the_same_name_linked_twice_draws_two_pills() {
        let body = "Alice, Alice!";
        let html = format!("{ALICE_LINK}, {ALICE_LINK}!");
        assert_eq!(
            incoming_mentions(body, Some(&html), false),
            vec![
                at("@alice:example.org", body, 0, "Alice"),
                at("@alice:example.org", body, 5, "Alice"),
            ]
        );
    }

    #[test]
    fn people_with_one_name_take_its_places_in_turn() {
        let link = |id: &str, name: &str| format!("<a href=\"https://matrix.to/#/{id}\">{name}</a>");
        let html = [
            link("@bo:a.org", "Bo"),
            link("@bo-b:a.org", "Bo B"),
            link("@bo:b.org", "Bo"),
            link("@bo:c.org", "Bo"),
        ]
        .join(" ");
        let body = "Bo, Bo B, Bo";
        // The second place of "Bo" is inside "Bo B", and there is none for the last of them.
        assert_eq!(
            incoming_mentions(body, Some(&html), false),
            vec![
                at("@bo:a.org", body, 0, "Bo"),
                at("@bo-b:a.org", body, 0, "Bo B"),
                at("@bo:b.org", body, 5, "Bo"),
            ]
        );
    }

    #[test]
    fn a_markdown_link_to_a_mentioned_person_reads_as_the_name() {
        let html = format!("{ALICE_LINK} {BOB_LINK} new episode");
        let body = "[Alice](https://matrix.to/#/@alice:example.org) \
                    [Bob](https://matrix.to/#/@bob:example.org) new episode";
        let shown = shown_body(body, Some(&html));
        assert_eq!(shown, "Alice Bob new episode");
        assert_eq!(
            incoming_mentions(&shown, Some(&html), false),
            vec![
                at("@alice:example.org", &shown, 0, "Alice"),
                at("@bob:example.org", &shown, 0, "Bob"),
            ]
        );
    }

    #[test]
    fn a_label_that_differs_from_the_formatted_name_still_reads_as_that_name() {
        // Markdown escapes, brackets in the name, and an address in angle brackets.
        let html = "<a href=\"https://matrix.to/#/@bob:example.org\">[x] b_b</a>!";
        for body in [
            "[[x] b_b](https://matrix.to/#/@bob:example.org)!",
            "[b\\_b](<https://matrix.to/#/%40bob%3Aexample.org>)!",
        ] {
            assert_eq!(shown_body(body, Some(html)), "[x] b_b!", "{body}");
        }
    }

    #[test]
    fn a_link_with_no_end_leaves_the_next_one_alone() {
        let body = "[a](b [Bob](https://matrix.to/#/@bob:example.org)";
        assert_eq!(shown_body(body, Some(BOB_LINK)), "[a](b Bob");
    }

    #[test]
    fn markdown_that_is_not_a_mention_stays_as_written() {
        let html = BOB_LINK;
        for body in [
            "[Alice](https://matrix.to/#/@alice:example.org)",
            "[site](https://example.org)",
            "[room](https://matrix.to/#/#room:example.org)",
            "[Bob](https://matrix.to/#/@bob:example.org",
            "Bob](https://matrix.to/#/@bob:example.org)",
            "Bob",
        ] {
            assert_eq!(shown_body(body, Some(html)), body);
        }
        let quoted = "[Bob](https://matrix.to/#/@bob:example.org)";
        assert_eq!(shown_body(quoted, None), quoted);
    }

    #[test]
    fn only_as_many_links_as_the_formatted_body_has_read_as_names() {
        let link = "[Bob](https://matrix.to/#/@bob:example.org)";
        let html = format!("{BOB_LINK} <code>{link}</code>");
        assert_eq!(
            shown_body(&format!("{link} `{link}`"), Some(&html)),
            format!("Bob `{link}`")
        );
    }
}
