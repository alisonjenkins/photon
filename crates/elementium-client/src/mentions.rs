//! User mentions: the room's members to pick from, and the message content that mentions them.
//!
//! A mention follows the spec's [user mentions]: the person's name stays in the plain `body`,
//! the `formatted_body` links that name to `https://matrix.to/#/<user id>` (which other clients
//! show as a pill), and `m.mentions.user_ids` lists who is meant, which is what notifies them.
//! Every message carries `m.mentions`, empty when it mentions nobody, so servers know this
//! client marks mentions on purpose and do not guess them from the words of the body.
//!
//! [user mentions]: https://spec.matrix.org/v1.17/client-server-api/#user-and-room-mentions

use std::fmt::Write as _;

use matrix_sdk::RoomMemberships;
use matrix_sdk::ruma::events::Mentions;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContentWithoutRelation;
use matrix_sdk::ruma::html::{ElementData, Html, NodeRef};
use matrix_sdk::ruma::matrix_uri::MatrixId;
use matrix_sdk::ruma::{MatrixToUri, MatrixUri, OwnedUserId, RoomId, UserId};

use crate::SignedIn;

/// One person mentioned in a message: whom, and where their name sits in the body, as a byte
/// range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mention {
    pub user_id: String,
    pub start: usize,
    pub end: usize,
}

/// A joined member of a room, to offer when the user types `@`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomMember {
    pub user_id: String,
    /// The name they set in this room, if any.
    pub display_name: Option<String>,
    /// Their picture's `mxc://` URI, if they set one. Profile pictures are never encrypted.
    pub avatar: Option<String>,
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
        .map(|member| RoomMember {
            user_id: member.user_id().to_string(),
            display_name: member.display_name().map(ToOwned::to_owned),
            avatar: member.avatar_url().map(ToString::to_string),
        })
        .collect())
}

/// The content of a text message whose `body` mentions `mentions`.
///
/// With no mentions it is plain text. Mentions whose user id is not valid, whose range does not
/// fit the body, or that overlap an earlier one stay plain text.
#[must_use]
pub fn mention_content(body: &str, mentions: &[Mention]) -> RoomMessageEventContentWithoutRelation {
    let valid = valid_mentions(body, mentions);
    let user_ids = valid.iter().map(|(_, user_id)| user_id.clone());
    let content = if valid.is_empty() {
        RoomMessageEventContentWithoutRelation::text_plain(body)
    } else {
        RoomMessageEventContentWithoutRelation::text_html(body, mention_html(body, &valid))
    };
    content.add_mentions(Mentions::with_user_ids(user_ids))
}

/// The mentions that can be linked, in body order, each with its parsed user id.
fn valid_mentions<'a>(body: &str, mentions: &'a [Mention]) -> Vec<(&'a Mention, OwnedUserId)> {
    let mut sorted: Vec<&Mention> = mentions.iter().collect();
    sorted.sort_by_key(|mention| mention.start);
    let mut valid = Vec::new();
    let mut taken = 0;
    for mention in sorted {
        let fits = mention.start >= taken
            && mention.start < mention.end
            && body.get(mention.start..mention.end).is_some();
        let Ok(user_id) = UserId::parse(mention.user_id.as_str()) else {
            continue;
        };
        if fits {
            taken = mention.end;
            valid.push((mention, user_id));
        }
    }
    valid
}

/// The HTML body: the text escaped, line breaks as `<br>`, each mention a `matrix.to` link.
fn mention_html(body: &str, mentions: &[(&Mention, OwnedUserId)]) -> String {
    let mut html = String::with_capacity(body.len().saturating_mul(2));
    let mut at = 0;
    for (mention, user_id) in mentions {
        push_escaped(&mut html, body.get(at..mention.start).unwrap_or_default());
        let _ = write!(html, "<a href=\"{}\">", user_id.matrix_to_uri());
        push_escaped(
            &mut html,
            body.get(mention.start..mention.end).unwrap_or_default(),
        );
        html.push_str("</a>");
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

/// The mentions an edit keeps: each person linked in the message's current `formatted`
/// body, and listed in its `mentioned` users, whose link text still stands as a whole word in
/// `new_body`. Each link keeps at most one place, the first one not already kept.
#[must_use]
pub fn kept_mentions(
    new_body: &str,
    formatted: Option<&str>,
    mentioned: &[OwnedUserId],
) -> Vec<Mention> {
    let Some(formatted) = formatted else {
        return Vec::new();
    };
    let mut kept: Vec<Mention> = Vec::new();
    for (user_id, text) in user_links(formatted) {
        if !mentioned.contains(&user_id) {
            continue;
        }
        let place = whole_word_places(new_body, &text)
            .find(|&(start, end)| kept.iter().all(|k| end <= k.start || start >= k.end));
        if let Some((start, end)) = place {
            kept.push(Mention {
                user_id: user_id.to_string(),
                start,
                end,
            });
        }
    }
    kept.sort_by_key(|mention| mention.start);
    kept
}

/// The links to users in an HTML body, in document order: whom each names and its text.
/// Links by `matrix.to` URL and `matrix:` URI both count; links to rooms, events or other sites
/// do not.
pub fn user_links(html: &str) -> Vec<(OwnedUserId, String)> {
    let mut links = Vec::new();
    collect_user_links(Html::parse(html).children(), &mut links);
    links
}

fn collect_user_links(
    nodes: impl Iterator<Item = NodeRef>,
    links: &mut Vec<(OwnedUserId, String)>,
) {
    for node in nodes {
        if let Some(user_id) = node.as_element().and_then(linked_user) {
            let mut text = String::new();
            push_text(&node, &mut text);
            if !text.is_empty() {
                links.push((user_id, text));
            }
        } else {
            collect_user_links(node.children(), links);
        }
    }
}

fn linked_user(element: &ElementData) -> Option<OwnedUserId> {
    if &*element.name.local != "a" {
        return None;
    }
    let attrs = element.attrs.borrow();
    let href = attrs.iter().find(|attr| &*attr.name.local == "href")?;
    let id = MatrixToUri::parse(&href.value)
        .map(|uri| uri.id().clone())
        .or_else(|_| MatrixUri::parse(&href.value).map(|uri| uri.id().clone()))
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

    use super::{Mention, kept_mentions};

    const ALICE_LINK: &str = "<a href=\"https://matrix.to/#/@alice:example.org\">Alice</a>";
    const BOB_LINK: &str = "<a href=\"https://matrix.to/#/@bob:example.org\">Bob</a>";

    fn alice() -> OwnedUserId {
        owned_user_id!("@alice:example.org")
    }

    fn bob() -> OwnedUserId {
        owned_user_id!("@bob:example.org")
    }

    fn at(user_id: &str, body: &str, from: usize, name: &str) -> Mention {
        let start = body[from..].find(name).unwrap() + from;
        Mention {
            user_id: user_id.to_owned(),
            start,
            end: start + name.len(),
        }
    }

    #[test]
    fn a_name_still_in_the_new_body_keeps_its_mention() {
        let html = format!("hi {ALICE_LINK} and {BOB_LINK}");
        let body = "hello Alice and Bob!";
        assert_eq!(
            kept_mentions(body, Some(&html), &[alice(), bob()]),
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
            kept_mentions(body, Some(&html), &[alice(), bob()]),
            vec![at("@bob:example.org", body, 0, "Bob")]
        );
    }

    #[test]
    fn a_name_inside_a_longer_word_is_not_kept() {
        let html = format!("hi {BOB_LINK}");
        assert!(kept_mentions("hi Bobby", Some(&html), &[bob()]).is_empty());
        assert!(kept_mentions("hi aBob", Some(&html), &[bob()]).is_empty());
    }

    #[test]
    fn a_link_to_someone_not_mentioned_is_not_kept() {
        let html = format!("hi {ALICE_LINK} and {BOB_LINK}");
        let body = "hi Alice and Bob";
        assert_eq!(
            kept_mentions(body, Some(&html), &[bob()]),
            vec![at("@bob:example.org", body, 0, "Bob")]
        );
    }

    #[test]
    fn no_formatted_body_keeps_nothing() {
        assert!(kept_mentions("hi Bob", None, &[bob()]).is_empty());
    }

    #[test]
    fn the_same_person_twice_keeps_both_places() {
        let html = format!("{BOB_LINK} and {BOB_LINK}");
        let body = "Bob, Bob";
        assert_eq!(
            kept_mentions(body, Some(&html), &[bob()]),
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
            kept_mentions(body, Some(html), &[owned_user_id!("@zoe:example.org")]),
            vec![at("@zoe:example.org", body, 0, "Zoë & co")]
        );
    }

    #[test]
    fn links_to_rooms_or_other_sites_are_not_mentions() {
        let html = "<a href=\"https://matrix.to/#/#room:example.org\">Bob</a> \
                    <a href=\"https://example.org/@bob:example.org\">Bob</a>";
        assert!(kept_mentions("Bob Bob", Some(html), &[bob()]).is_empty());
    }
}
