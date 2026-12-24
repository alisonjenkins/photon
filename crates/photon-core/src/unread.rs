//! Where the "New messages" line goes in the open room, Slack style.
//!
//! When a room opens, the SDK's read marker (the `m.fully_read` point, which this client moves
//! forward with every read receipt) says where the user stopped reading. That point is kept
//! for as long as the room stays open, so the line does not jump away the moment the room is
//! marked read. The first message from someone else after it gets the line, and the timeline
//! counts how many came in since.
//!
//! While the user cannot see the app they read nothing, so when it loses focus with no line
//! showing, the line moves to the newest message: what arrives meanwhile shows up as new when
//! they come back.

use std::collections::HashSet;

use photon_client::{EventItem, EventRef, ItemBody, TimelineItem};
use photon_api::EventId;
use photon_api::timeline::{RowKind, TimelineRow};

/// Where the user had read up to when the open room's line was placed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Anchor {
    /// The room's timeline has not loaded yet.
    #[default]
    Pending,
    /// Everything after this event is new.
    After(String),
    /// The user marked the room unread from this event on: it is new too, whoever sent it.
    From(String),
    /// The point lies above what is loaded: every loaded message from someone else is new.
    Top,
    /// No read point is known and nothing is unread: no line, until a read marker shows up.
    Unknown,
}

fn remote_id(event: &EventItem) -> Option<&str> {
    match &event.event_ref {
        EventRef::Remote { event_id } => Some(event_id),
        EventRef::LocalEcho { .. } => None,
    }
}

/// Sent by this account: its own messages are never new to it.
const fn is_own(event: &EventItem) -> bool {
    event.send_state.is_some()
}

/// The anchor for a room that just loaded `items`, which had `unread_messages` unread.
#[must_use]
pub fn anchor_at_open(items: &[TimelineItem], unread_messages: u64) -> Anchor {
    if let Some(at) = items
        .iter()
        .position(|item| matches!(item.body, ItemBody::ReadMarker))
    {
        return items
            .iter()
            .take(at)
            .rev()
            .find_map(|item| match &item.body {
                ItemBody::Event(event) => remote_id(event),
                _ => None,
            })
            .map_or(Anchor::Top, |id| Anchor::After(id.to_owned()));
    }
    if unread_messages > 0 {
        Anchor::Top
    } else {
        Anchor::Unknown
    }
}

/// The anchor once `items` changed: a pending one is placed, an unknown one takes a read
/// marker that has shown up since, and a placed one is kept.
#[must_use]
pub fn settle(anchor: &Anchor, items: &[TimelineItem], unread_at_open: u64) -> Anchor {
    match anchor {
        Anchor::Pending => anchor_at_open(items, unread_at_open),
        Anchor::Unknown => match anchor_at_open(items, 0) {
            Anchor::After(id) => Anchor::After(id),
            _ => Anchor::Unknown,
        },
        kept => kept.clone(),
    }
}

/// The anchor once the user stops seeing the app: kept while the line shows, otherwise the
/// newest event, so nothing loaded now is new.
#[must_use]
pub fn on_blur(anchor: &Anchor, items: &[TimelineItem]) -> Anchor {
    if new_item_ids(items, anchor).is_empty() {
        after_latest(items)
    } else {
        anchor.clone()
    }
}

/// The newest event the homeserver has, as an anchor: nothing loaded is new after it.
fn after_latest(items: &[TimelineItem]) -> Anchor {
    items
        .iter()
        .rev()
        .find_map(|item| match &item.body {
            ItemBody::Event(event) => remote_id(event),
            _ => None,
        })
        .map_or(Anchor::Unknown, |id| Anchor::After(id.to_owned()))
}

/// The ids of the items after `anchor` that someone else sent, and of the one the user marked
/// the room unread from: the new ones.
fn new_item_ids<'a>(items: &'a [TimelineItem], anchor: &Anchor) -> HashSet<&'a str> {
    let position = |id: &str| {
        items.iter().position(
            |item| matches!(&item.body, ItemBody::Event(event) if remote_id(event) == Some(id)),
        )
    };
    let mut from = None;
    let start = match anchor {
        Anchor::Pending | Anchor::Unknown => return HashSet::new(),
        Anchor::Top => 0,
        Anchor::From(id) => {
            from = position(id);
            // Further back than what is loaded: all of that is new.
            from.unwrap_or(0)
        }
        Anchor::After(id) => {
            let Some(at) = position(id) else {
                // The anchor is no longer loaded (the timeline was reset): no line.
                return HashSet::new();
            };
            at.saturating_add(1)
        }
    };
    items
        .iter()
        .enumerate()
        .skip(start)
        .filter(|(at, item)| {
            matches!(&item.body, ItemBody::Event(event) if from == Some(*at) || !is_own(event))
        })
        .map(|(_, item)| item.id.as_str())
        .collect()
}

/// The row of `rows` (made from `items`) the line goes above, and how many messages are new
/// from it on.
#[must_use]
pub fn line(
    rows: &[TimelineRow],
    items: &[TimelineItem],
    anchor: &Anchor,
) -> (Option<EventId>, usize) {
    let new = new_item_ids(items, anchor);
    let new_rows = rows.iter().filter(|row| new.contains(&*row.id));
    let first = new_rows.clone().next().and_then(|row| row.event_id.clone());
    let count = new_rows.filter(|row| row.kind == RowKind::Message).count();
    (first, count)
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::expect_used)]
mod tests {
    use photon_client::{
        Decryption, EventItem, EventRef, ItemBody, ItemContent, SendState, Sender, TimelineItem,
    };

    use super::{Anchor, anchor_at_open, line, on_blur, settle};
    use crate::present;

    fn said(id: &str, mine: bool) -> TimelineItem {
        TimelineItem {
            id: id.to_owned(),
            body: ItemBody::Event(Box::new(EventItem {
                event_ref: EventRef::Remote {
                    event_id: format!("${id}"),
                },
                sender: Sender {
                    avatar: None,
                    user_id: if mine { "@me:x" } else { "@bob:x" }.to_owned(),
                    display_name: None,
                },
                timestamp_ms: 1_700_000_000_000,
                content: ItemContent::Text {
                    body: id.to_owned(),
                },
                decryption: Decryption::Plain,
                send_state: mine.then_some(SendState::Sent),
                thread_root: None,
                thread_replies: 0,
                in_reply_to: None,
                reactions: Vec::new(),
                edited: false,
                highlighted: false,
                formatted: None,
                readers: Vec::new(),
                mentions: Vec::new(),
            })),
        }
    }

    fn marker() -> TimelineItem {
        TimelineItem {
            id: "marker".to_owned(),
            body: ItemBody::ReadMarker,
        }
    }

    /// The body of the lined row, and the count.
    fn lined(items: &[TimelineItem], anchor: &Anchor) -> (Option<String>, usize) {
        let (first, count) = line(&present::rows(items), items, anchor);
        (
            first.map(|id| id.as_str().trim_start_matches('$').to_owned()),
            count,
        )
    }

    #[test]
    fn the_read_marker_sets_the_anchor_on_the_event_before_it() {
        let items = [said("a", false), marker(), said("b", false)];
        assert_eq!(anchor_at_open(&items, 0), Anchor::After("$a".to_owned()));
    }

    #[test]
    fn a_read_marker_above_every_event_makes_everything_new() {
        let items = [marker(), said("a", false)];
        assert_eq!(anchor_at_open(&items, 0), Anchor::Top);
    }

    #[test]
    fn no_read_marker_means_everything_loaded_is_new_only_when_the_room_was_unread() {
        let items = [said("a", false)];
        assert_eq!(anchor_at_open(&items, 3), Anchor::Top);
        assert_eq!(anchor_at_open(&items, 0), Anchor::Unknown);
    }

    #[test]
    fn the_line_goes_on_the_first_message_from_someone_else_after_the_anchor() {
        let items = [
            said("a", false),
            said("b", true),
            said("c", false),
            said("d", false),
        ];
        let anchor = Anchor::After("$a".to_owned());
        assert_eq!(lined(&items, &anchor), (Some("c".to_owned()), 2));
    }

    #[test]
    fn a_room_marked_unread_from_a_message_has_the_line_above_it_whoever_sent_it() {
        let items = [said("a", false), said("b", true), said("c", true), said("d", false)];
        let marked = |id: &str| lined(&items, &Anchor::From(id.to_owned()));
        assert_eq!(marked("$b"), (Some("b".to_owned()), 2));
        assert_eq!(marked("$a"), (Some("a".to_owned()), 2));
        assert_eq!(marked("$older"), (Some("a".to_owned()), 2), "it is not loaded yet");
    }

    #[test]
    fn no_line_when_nothing_came_after_the_anchor() {
        let items = [said("a", false), said("b", true)];
        assert_eq!(lined(&items, &Anchor::After("$a".to_owned())), (None, 0));
        assert_eq!(lined(&items, &Anchor::Unknown), (None, 0));
        assert_eq!(lined(&items, &Anchor::Pending), (None, 0));
    }

    #[test]
    fn a_top_anchor_lines_the_first_message_from_someone_else() {
        let items = [said("a", true), said("b", false)];
        assert_eq!(lined(&items, &Anchor::Top), (Some("b".to_owned()), 1));
    }

    #[test]
    fn an_anchor_no_longer_loaded_shows_no_line() {
        let items = [said("b", false)];
        assert_eq!(lined(&items, &Anchor::After("$gone".to_owned())), (None, 0));
    }

    #[test]
    fn an_unknown_anchor_takes_a_read_marker_that_shows_up_later() {
        let items = [said("a", false), marker(), said("b", false)];
        assert_eq!(
            settle(&Anchor::Unknown, &items, 0),
            Anchor::After("$a".to_owned())
        );
        let placed = Anchor::After("$b".to_owned());
        assert_eq!(settle(&placed, &items, 9), placed);
    }

    #[test]
    fn blur_moves_only_a_line_that_is_not_showing() {
        let items = [said("a", false), said("b", false)];
        assert_eq!(
            on_blur(&Anchor::Unknown, &items),
            Anchor::After("$b".to_owned())
        );
        let showing = Anchor::After("$a".to_owned());
        assert_eq!(on_blur(&showing, &items), showing);
    }
}
