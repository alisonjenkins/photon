//! Display names for mentions that arrive as a bare user id, for who reacted or voted, and for
//! who has read a message.
//!
//! Some clients write `@lace:example.org` as the text of a mention. The timeline shows the
//! name that person set in the room instead, as it does for a sender. The room's members are
//! loaded lazily, so a mentioned person may not be known yet: the message then shows the id,
//! the member list is fetched once in the background, and the message is sent again with the
//! name.

use std::collections::HashMap;

use matrix_sdk::Room;
use matrix_sdk::ruma::{OwnedUserId, UserId};

use crate::known_members::KnownMember;
use crate::known_members::KnownMembers;
use crate::media::Media;
use crate::timeline::{ItemBody, ItemContent, TimelineItem};
use crate::{ListDiff, Mention, MentionTarget, apply_diffs};

/// The names to show, by user id.
pub type Names = HashMap<String, String>;

/// The user ids that stand in `body` as the text of a mention of that same user.
fn bare_ids<'a>(body: &'a str, mentions: &'a [Mention]) -> impl Iterator<Item = &'a str> {
    mentions
        .iter()
        .filter_map(move |mention| match &mention.target {
            MentionTarget::User(id) if body.get(mention.start..mention.end) == Some(id) => {
                Some(id.as_str())
            }
            _ => None,
        })
}

/// Puts each mentioned person's name from `names` where `body` has their bare user id, and
/// moves `mentions` (sorted by place) to match.
fn put_names(body: &mut String, mentions: &mut [Mention], names: &Names) {
    let mut out = String::with_capacity(body.len());
    let mut spans = Vec::with_capacity(mentions.len());
    let mut at = 0;
    for mention in &*mentions {
        let (start, end) = (mention.start, mention.end);
        let (Some(before), Some(text)) = (body.get(at..start), body.get(start..end)) else {
            return;
        };
        let name = match &mention.target {
            MentionTarget::User(id) if id == text => names.get(id).map(String::as_str),
            _ => None,
        };
        out.push_str(before);
        let from = out.len();
        out.push_str(name.unwrap_or(text));
        spans.push((from, out.len()));
        at = end;
    }
    out.push_str(body.get(at..).unwrap_or_default());
    *body = out;
    for (mention, (start, end)) in mentions.iter_mut().zip(spans) {
        mention.start = start;
        mention.end = end;
    }
}

/// The text and mentions of a text, notice or emote.
fn text_of(item: &mut TimelineItem) -> Option<(&mut String, &mut Vec<Mention>)> {
    let ItemBody::Event(event) = &mut item.body else {
        return None;
    };
    match &mut event.content {
        ItemContent::Text { body } | ItemContent::Notice { body } | ItemContent::Emote { body } => {
            Some((body, &mut event.mentions))
        }
        _ => None,
    }
}

/// The name `member` set in the room. `None` when they are not known or set none, or when
/// someone else in the room has the same name: the id tells them apart.
fn own_name(member: Option<&KnownMember>) -> Option<String> {
    let member = member?;
    if member.ambiguous {
        return None;
    }
    let name = member.display_name.as_deref()?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The [`own_name`] of `user_id`, from what the store knows.
async fn name_in(members: &mut KnownMembers, user_id: &UserId) -> Option<String> {
    match members.get(user_id).await {
        Ok(member) => own_name(member),
        Err(error) => {
            tracing::debug!(%error, "a mentioned member could not be read");
            None
        }
    }
}

/// The most people a room can have for its members to be fetched only to name who reacted or
/// The most people a room can have for its members to be fetched only to name who reacted,
/// voted or read a message.
const SMALL_ROOM: u64 = 500;

/// Puts names to who reacted to `item`, or voted in it. Whether the members should be fetched to name the rest.
async fn name_reactors(members: &mut KnownMembers, item: &mut TimelineItem) -> bool {
    let ItemBody::Event(event) = &mut item.body else {
        return false;
    };
    let voters = match &mut event.content {
        ItemContent::Poll(poll) => poll.answers.as_mut_slice(),
        _ => &mut [],
    }
    .iter_mut()
    .flat_map(|answer| &mut answer.others);
    let reactors = event.reactions.iter_mut().flat_map(|key| &mut key.others);
    let mut unnamed = false;
    for reactor in reactors.chain(voters) {
        if let Ok(user_id) = UserId::parse(reactor.user_id.as_str()) {
            reactor.display_name = name_in(members, &user_id).await;
            unnamed |= reactor.display_name.is_none();
        }
    }
    unnamed && members.room().joined_members_count() <= SMALL_ROOM
}

/// Fills in the names and pictures of who has read up to `item`. Whether someone is unknown.
async fn name_readers(members: &mut KnownMembers, item: &mut TimelineItem) -> bool {
    let ItemBody::Event(event) = &mut item.body else {
        return false;
    };
    let mut unknown = false;
    for reader in &mut event.readers {
        let Ok(user_id) = UserId::parse(reader.user_id.as_str()) else {
            continue;
        };
        match members.get(&user_id).await {
            Ok(Some(member)) => {
                reader.display_name.clone_from(&member.display_name);
                reader.avatar = member.avatar.as_deref().map(Media::plain);
            }
            Ok(None) => unknown = true,
            Err(error) => tracing::debug!(%error, "a reader could not be read from the store"),
        }
    }
    unknown && members.room().joined_members_count() <= SMALL_ROOM
}

/// Shows names for the bare ids `item` mentions, for who reacted to it and for its readers.
/// Whether some are still missing.
async fn name_item(members: &mut KnownMembers, item: &mut TimelineItem) -> bool {
    let reactors = name_reactors(members, item).await;
    let readers = name_readers(members, item).await;
    name_mentions(members, item).await || reactors || readers
}

/// Shows names for the bare ids `item` mentions. Whether it still shows a bare id.
async fn name_mentions(members: &mut KnownMembers, item: &mut TimelineItem) -> bool {
    let Some((body, mentions)) = text_of(item) else {
        return false;
    };
    let ids: Vec<String> = bare_ids(body, mentions).map(ToOwned::to_owned).collect();
    if ids.is_empty() {
        return false;
    }
    let mut names = Names::new();
    let mut unnamed = false;
    for id in ids {
        let name = match UserId::parse(id.as_str()) {
            Ok(user_id) => name_in(members, &user_id).await,
            Err(_) => None,
        };
        match name {
            Some(name) => {
                names.insert(id, name);
            }
            None => unnamed = true,
        }
    }
    put_names(body, mentions, &names);
    unnamed
}

/// The text each of `links` has in `new_body`, the draft of an edit: the name this client
/// showed where the link's own text is a bare user id that is not in the draft.
pub async fn shown_links(
    room: &Room,
    new_body: &str,
    links: Vec<(OwnedUserId, String)>,
) -> Vec<(OwnedUserId, String)> {
    let mut members = KnownMembers::new(room.clone());
    let mut shown = Vec::with_capacity(links.len());
    for (user_id, text) in links {
        let named = if text == user_id.as_str() && !new_body.contains(&text) {
            name_in(&mut members, &user_id).await
        } else {
            None
        };
        shown.push((user_id, named.unwrap_or(text)));
    }
    shown
}

/// Names the mentions of one timeline's items as they pass, and remembers which still show a
/// bare id until the room's members are fetched.
#[derive(Debug)]
pub struct MentionNamer {
    members: KnownMembers,
    /// One entry for each item of the timeline: the item, if it still shows a bare id. `None`
    /// once every member is known, when nothing is left to wait for.
    waiting: Option<Vec<Option<TimelineItem>>>,
    fetch_asked: bool,
}

impl MentionNamer {
    pub fn new(room: Room) -> Self {
        let waiting = (!room.are_members_synced()).then(Vec::new);
        Self {
            members: KnownMembers::new(room),
            waiting,
            fetch_asked: false,
        }
    }

    /// Names the mentions in `diffs`. `true` when the members should be fetched now, which is
    /// asked at most once: finish with [`Self::members_fetched`].
    pub async fn name(&mut self, diffs: &mut [ListDiff<TimelineItem>]) -> bool {
        for diff in diffs {
            let mut unnamed = Vec::new();
            for item in diff.values_mut() {
                let bare = name_item(&mut self.members, item).await;
                unnamed.push(bare);
            }
            let Some(waiting) = &mut self.waiting else {
                continue;
            };
            let mut bare = unnamed.into_iter();
            let kept = diff.map_ref(|item| bare.next().unwrap_or(false).then(|| item.clone()));
            if let Err(error) = apply_diffs(waiting, vec![kept]) {
                tracing::debug!(%error, "mention names lost track of the timeline");
                self.waiting = None;
            }
        }
        let ask = !self.fetch_asked
            && self
                .waiting
                .as_ref()
                .is_some_and(|waiting| waiting.iter().any(Option::is_some));
        self.fetch_asked |= ask;
        ask
    }

    /// The members are fetched, or could not be: the messages that can be named now.
    pub async fn members_fetched(&mut self) -> Vec<ListDiff<TimelineItem>> {
        let mut named = Vec::new();
        for (index, item) in self.waiting.take().into_iter().flatten().enumerate() {
            let Some(before) = item else {
                continue;
            };
            let mut value = before.clone();
            name_item(&mut self.members, &mut value).await;
            if value != before {
                named.push(ListDiff::Set { index, value });
            }
        }
        named
    }
}

/// Fetches the full member list of `room`. A failure leaves the ids showing.
pub async fn fetch_members(room: Room) {
    if let Err(error) = room.sync_members().await {
        tracing::warn!(%error, "members not loaded; some mentions show user ids");
    }
}

#[cfg(test)]
#[allow(clippy::string_slice, clippy::unwrap_used)]
mod tests {
    use super::*;

    const LACE: &str = "@lace:example.org";
    const ALI: &str = "@ali:example.org";

    fn mention(id: &str, body: &str, text: &str) -> Mention {
        let start = body.find(text).unwrap();
        Mention {
            target: MentionTarget::User(id.to_owned()),
            start,
            end: start.saturating_add(text.len()),
        }
    }

    #[test]
    fn bare_ids_become_names_and_every_mention_moves_with_them() {
        let mut body = format!("à {LACE} {ALI} Bob, hi");
        let mut mentions = vec![
            mention(LACE, &body, LACE),
            mention(ALI, &body, ALI),
            mention("@bob:example.org", &body, "Bob"),
        ];
        let names = Names::from([
            (LACE.to_owned(), "Läce".to_owned()),
            ("@bob:example.org".to_owned(), "Robert".to_owned()),
        ]);
        put_names(&mut body, &mut mentions, &names);
        // Ali is not known, and the sender wrote a name for Bob: both stay as written.
        assert_eq!(body, format!("à Läce {ALI} Bob, hi"));
        let texts: Vec<&str> = mentions.iter().map(|m| &body[m.start..m.end]).collect();
        assert_eq!(texts, ["Läce", ALI, "Bob"]);
    }

    #[test]
    fn only_a_mention_whose_text_is_its_own_id_is_bare() {
        let body = format!("{LACE} {ALI}");
        let mentions = [mention(LACE, &body, LACE), mention(LACE, &body, ALI)];
        assert_eq!(bare_ids(&body, &mentions).collect::<Vec<_>>(), [LACE]);
    }
}
