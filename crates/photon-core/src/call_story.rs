//! How each call in the timeline ended, told on the line that says it started (spec 021 T011).
//!
//! A caller's notification does not change when the call is missed or answered, so that is read
//! off what followed it in the room: who declined, and whose devices joined. Only a chat
//! between two people rings, so only there can a call be missed; in a larger room the line
//! says no more than that the call started.

use std::collections::HashMap;

use photon_api::ringing::CallKind;
use photon_api::timeline::{CallBack, RowKind, TimelineRow};
use photon_client::{CallIntent, EventItem, ItemBody, ItemContent, RoomChange, TimelineItem};

/// The state a device joins and leaves a call with, under each name it has had.
const MEMBER_TYPES: [&str; 4] = [
    "org.matrix.msc3401.call.member",
    "m.call.member",
    "org.matrix.msc4143.rtc.member",
    "m.rtc.member",
];

/// Say on the call lines of `rows`, made from `items`, how each call ended. `direct` is
/// whether the room is a chat between two people.
pub fn tell(rows: &mut [TimelineRow], items: &[TimelineItem], direct: bool) {
    let mut lines: Vec<&mut TimelineRow> = rows
        .iter_mut()
        .filter(|row| row.kind == RowKind::Call)
        .collect();
    if lines.is_empty() {
        return;
    }
    let places: HashMap<&str, usize> = items
        .iter()
        .enumerate()
        .map(|(at, item)| (item.id.as_str(), at))
        .collect();
    // Backwards, so that each call reaches to the one after it.
    let mut end = items.len();
    let mut last = true;
    for line in lines.iter_mut().rev() {
        let Some(start) = places.get(&*line.id).copied() else {
            continue;
        };
        if let Some(ending) = ending(items.get(start..end).unwrap_or_default(), direct, last) {
            line.body = ending.words(&line.sender).into();
            // Only the newest call offers it, and only in a chat between two people, where a
            // call rings the other one.
            if last && direct {
                line.acts.call_back = Some(ending.call_back());
            }
        }
        end = start;
        last = false;
    }
}

/// How a call that did not take place ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// This account declined it.
    Declined(CallIntent),
    /// This account neither answered nor declined.
    Missed(CallIntent),
    /// This account called, and the other person declined.
    TheyDeclined(CallIntent),
    /// This account called, and nobody came.
    NoAnswer(CallIntent),
}

impl Ending {
    const fn call_back(self) -> CallBack {
        let (Self::Declined(intent)
        | Self::Missed(intent)
        | Self::TheyDeclined(intent)
        | Self::NoAnswer(intent)) = self;
        CallBack {
            kind: call_kind(intent),
            again: matches!(self, Self::TheyDeclined(_) | Self::NoAnswer(_)),
        }
    }

    fn words(self, caller: &str) -> String {
        match self {
            Self::Declined(intent) => format!("You declined {caller}'s {}", kind(intent)),
            Self::Missed(intent) => format!("Missed {} from {caller}", kind(intent)),
            Self::TheyDeclined(intent) => format!("Your {} was declined", kind(intent)),
            Self::NoAnswer(intent) => format!("Your {} was not answered", kind(intent)),
        }
    }
}

/// What a call made for `intent` is; one that did not say is a video call, as when joining.
const fn call_kind(intent: CallIntent) -> CallKind {
    match intent {
        CallIntent::Audio => CallKind::Voice,
        CallIntent::Video | CallIntent::Unspecified => CallKind::Video,
    }
}

const fn kind(intent: CallIntent) -> &'static str {
    match intent {
        CallIntent::Video => "video call",
        CallIntent::Audio => "voice call",
        CallIntent::Unspecified => "call",
    }
}

/// The ending of the call that opens `items`, which reach to the next call; `None` when it
/// took place, goes on, or nothing tells. `last` is whether no call follows it.
fn ending(items: &[TimelineItem], direct: bool, last: bool) -> Option<Ending> {
    let events = || items.iter().filter_map(event_of);
    let first = events().next()?;
    let ItemContent::CallNotice { intent, .. } = first.content else {
        return None;
    };
    let mine = is_own(first);
    let mut live = false;
    let mut declined_by_me = false;
    let mut declined = false;
    for event in events() {
        if let ItemContent::CallNotice {
            live: now,
            declined_by_me: by_me,
            declined: by_any,
            ..
        } = event.content
        {
            live |= now;
            declined_by_me |= by_me;
            declined |= by_any;
        }
    }
    // Whoever is not the caller took the call if any device of theirs joined it.
    let answered = events()
        .any(|event| is_membership(event) && event.sender.user_id != first.sender.user_id);
    if answered || live {
        return None;
    }
    if !mine && declined_by_me {
        return Some(Ending::Declined(intent));
    }
    if !direct {
        return None;
    }
    if mine && declined {
        return Some(Ending::TheyDeclined(intent));
    }
    // The caller's own membership changes again as they leave. Without that, and with no later
    // call, the call may only just have started.
    let over = !last
        || events().any(|event| is_membership(event) && event.sender.user_id == first.sender.user_id);
    over.then_some(if mine {
        Ending::NoAnswer(intent)
    } else {
        Ending::Missed(intent)
    })
}

fn event_of(item: &TimelineItem) -> Option<&EventItem> {
    match &item.body {
        ItemBody::Event(event) => Some(event),
        _ => None,
    }
}

/// The real timeline sets a send state only on this account's own events.
const fn is_own(event: &EventItem) -> bool {
    event.send_state.is_some()
}

fn is_membership(event: &EventItem) -> bool {
    let (ItemContent::Room {
        change: RoomChange::Other { event_type },
    }
    | ItemContent::Unsupported { event_type }) = &event.content
    else {
        return false;
    };
    MEMBER_TYPES.contains(&event_type.as_str())
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::indexing_slicing)]
mod tests {
    use photon_client::{Decryption, EventRef, SendState, Sender};

    use super::*;
    use crate::present;

    const ME: &str = "@me:example.org";
    const ANA: &str = "@ana:example.org";
    const BOB: &str = "@bob:example.org";

    fn item(id: &str, from: &str, content: ItemContent) -> TimelineItem {
        TimelineItem {
            id: id.to_owned(),
            body: ItemBody::Event(Box::new(EventItem {
                event_ref: EventRef::Remote {
                    event_id: format!("${id}"),
                },
                sender: Sender {
                    user_id: from.to_owned(),
                    display_name: Some(from.get(1..4).unwrap_or_default().to_owned()),
                    avatar: None,
                },
                // An hour apart by id, so that no two notices read as one call.
                timestamp_ms: id.parse::<u64>().unwrap_or_default() * 3_600_000,
                content,
                decryption: Decryption::Plain,
                send_state: (from == ME).then_some(SendState::Sent),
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

    fn call(id: &str, from: &str) -> TimelineItem {
        item(id, from, ItemContent::call_notice(CallIntent::Audio))
    }

    /// `from` joins, renews or leaves: which of them does not show.
    fn member(id: &str, from: &str) -> TimelineItem {
        let change = RoomChange::Other {
            event_type: "org.matrix.msc3401.call.member".to_owned(),
        };
        item(id, from, ItemContent::Room { change })
    }

    fn notice(live: bool, declined: bool, declined_by_me: bool) -> ItemContent {
        ItemContent::CallNotice {
            intent: CallIntent::Audio,
            live,
            declined,
            declined_by_me,
        }
    }

    fn told(items: &[TimelineItem], direct: bool) -> Vec<String> {
        let mut rows = present::rows(items);
        tell(&mut rows, items, direct);
        rows.iter().map(|row| row.body.to_string()).collect()
    }

    #[test]
    fn a_call_the_caller_left_without_me_was_missed() {
        let items = [member("1", ANA), call("2", ANA), member("3", ANA)];
        assert_eq!(told(&items, true), ["Missed voice call from ana"]);
    }

    #[test]
    fn a_call_i_joined_or_that_goes_on_was_not_missed() {
        let joined = [call("1", ANA), member("2", ME), member("3", ANA)];
        assert_eq!(told(&joined, true), ["ana started a voice call"]);
        let live = [item("1", ANA, notice(true, false, false)), member("2", ANA)];
        assert_eq!(told(&live, true), ["ana started a voice call"]);
        // Nothing has followed yet.
        assert_eq!(told(&[call("1", ANA)], true), ["ana started a voice call"]);
    }

    #[test]
    fn joining_a_later_call_leaves_the_earlier_one_missed() {
        let items = [call("1", ANA), call("2", ANA), member("3", ME)];
        assert_eq!(
            told(&items, true),
            ["Missed voice call from ana", "ana started a voice call"]
        );
    }

    #[test]
    fn a_decline_is_told_from_either_side() {
        let by_me = [item("1", ANA, notice(false, true, true)), member("2", ANA)];
        assert_eq!(told(&by_me, true), ["You declined ana's voice call"]);
        assert_eq!(told(&by_me, false), ["You declined ana's voice call"]);
        let by_them = [item("1", ME, notice(false, true, false)), member("2", ME)];
        assert_eq!(told(&by_them, true), ["Your voice call was declined"]);
    }

    #[test]
    fn my_call_nobody_took_was_not_answered() {
        let alone = [call("1", ME), member("2", ME)];
        assert_eq!(told(&alone, true), ["Your voice call was not answered"]);
        let taken = [call("1", ME), member("2", ANA), member("3", ME)];
        assert_eq!(told(&taken, true), [present::rows(&taken)[0].body.to_string()]);
    }

    /// What each line of `items` offers to do about its call.
    fn offered(items: &[TimelineItem], direct: bool) -> Vec<Option<CallBack>> {
        let mut rows = present::rows(items);
        tell(&mut rows, items, direct);
        rows.iter().map(|row| row.acts.call_back).collect()
    }

    const fn voice(again: bool) -> CallBack {
        CallBack {
            kind: CallKind::Voice,
            again,
        }
    }

    #[test]
    fn the_last_call_offers_to_call_back_or_again_when_nobody_took_it() {
        let missed = [call("1", ANA), member("2", ANA)];
        assert_eq!(offered(&missed, true), [Some(voice(false))]);
        let declined = [item("1", ANA, notice(false, true, true)), member("2", ANA)];
        assert_eq!(offered(&declined, true), [Some(voice(false))]);
        assert_eq!(offered(&declined, false), [None], "a group does not ring");
        let unanswered = [call("1", ME), member("2", ME)];
        assert_eq!(offered(&unanswered, true), [Some(voice(true))]);
        let turned_down = [item("1", ME, notice(false, true, false)), member("2", ME)];
        assert_eq!(offered(&turned_down, true), [Some(voice(true))]);
    }

    #[test]
    fn a_call_that_took_place_goes_on_or_has_one_after_it_offers_nothing() {
        let joined = [call("1", ANA), member("2", ME), member("3", ANA)];
        assert_eq!(offered(&joined, true), [None]);
        let earlier = [call("1", ANA), call("2", ANA), member("3", ME)];
        assert_eq!(offered(&earlier, true), [None, None]);
        assert_eq!(offered(&[call("1", ANA)], true), [None]);
    }

    #[test]
    fn a_call_that_named_no_kind_is_called_back_with_video() {
        let kinds = [CallIntent::Audio, CallIntent::Unspecified, CallIntent::Video].map(|intent| {
            offered(
                &[
                    item("1", ANA, ItemContent::call_notice(intent)),
                    member("2", ANA),
                ],
                true,
            )
            .into_iter()
            .flatten()
            .map(|call| call.kind)
            .collect::<Vec<_>>()
        });
        assert_eq!(
            kinds,
            [[CallKind::Voice], [CallKind::Video], [CallKind::Video]]
        );
    }

    #[test]
    fn a_group_call_is_never_missed() {
        let items = [call("1", ANA), member("2", BOB), member("3", ANA)];
        assert_eq!(told(&items, false), ["ana started a voice call"]);
        let alone = [call("1", ANA), member("2", ANA)];
        assert_eq!(told(&alone, false), ["ana started a voice call"]);
    }
}
